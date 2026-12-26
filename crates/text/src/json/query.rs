//! jq filters, run by jaq on a thread of its own.
//!
//! jq is a full programming language: `def f: 1 + f; f` overflows the stack, `[range(1e12)]` eats
//! all memory, and jaq has no hook to interrupt either. So the parsed program is rewritten before
//! compilation: every definition body and fold step first calls `xnz_tick`, and `+`, `*` and string
//! interpolation go through size-checked versions. A violation raises `halt`, which `try` cannot catch.

use super::{indent_of, parse_one, value};
use crate::util::MAX_OUTPUT;
use jaq_core::load::lex::{Lexer, StrPart};
use jaq_core::load::parse::{BinaryOp, Def, Parser, Pattern, Term};
use jaq_core::load::{Arena, File, Loader};
use jaq_core::native::{Fun, bome, run as native, v};
use jaq_core::{Compiler, Ctx, Exn, Vars, data, ops};
use jaq_json::{Num, Val};
use std::cell::Cell;
use std::io;
use std::time::{Duration, Instant};
use xnz_core::{Category, Error, ErrorCode, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

const TIME: Duration = Duration::from_millis(if cfg!(test) { 600 } else { 3000 });
const STACK: usize = 512 << 20;
const MAX_FILTER: usize = 10_000;
const MAX_STEPS: u64 = 20_000_000;
const MAX_NESTING: usize = 2_000;
const MAX_TEXT: usize = 32 << 20;
const MAX_ITEMS: usize = 4_000_000;
const MAX_BITS: u64 = 1 << 20;

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("dev.json_query", Category::Dev).accepting(&[FileKind::Text]).params(vec![
            Param::text("filter", "."),
            Param::bool("raw", false),
            Param::bool("compact", false),
            Param::select("indent", super::INDENTS, "2").advanced(),
            Param::bool("slurp", false).advanced(),
        ]),
        run,
    );
}

struct Job {
    filter: String,
    inputs: Vec<String>,
    raw: bool,
    indent: Option<String>,
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    let parsed = value::parse(input);
    if let Err(out) = parse_one(input) {
        return Ok(out);
    }
    let filter = p.opt_str("filter").unwrap_or(".").to_owned();
    if filter.len() > MAX_FILTER {
        return Err(Error::param("filter", format!("longer than {MAX_FILTER} characters")));
    }
    let mut inputs: Vec<String> = parsed.roots.iter().map(value::Json::compact).collect();
    if p.bool("slurp") {
        inputs = vec![format!("[{}]", inputs.join(","))];
    }
    let indent = (!p.bool("compact")).then(|| indent_of(p).to_owned());
    let job = Job { filter, inputs, raw: p.bool("raw"), indent };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new().name("jq".into()).stack_size(STACK).spawn(move || {
        let _ = tx.send(execute(&job));
    })?;
    // Ticks stop runaway filters; the wait only covers a single slow native operation.
    match rx.recv_timeout(TIME * 2) {
        Ok(r) => r.map(|(text, n)| TextOut::new(text).lang("json").fact("results", n)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(Stop::Time.error()),
        Err(_) => Err(Error::param("filter", "the filter could not be evaluated")),
    }
}

#[derive(Clone, Copy)]
enum Stop {
    Time = 1001,
    Depth,
    Memory,
}

impl Stop {
    fn error(self) -> Error {
        match self {
            Self::Time => Error::new(ErrorCode::Timeout, "the filter takes too long"),
            Self::Depth => Error::param("filter", "the filter recurses too deeply"),
            Self::Memory => Error::new(ErrorCode::TooLarge, "the filter needs too much memory"),
        }
    }
}

type Data = data::JustLut<Val>;

thread_local! {
    static DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
    static STACK_BASE: Cell<usize> = const { Cell::new(0) };
    static STEPS: Cell<u64> = const { Cell::new(0) };
}

fn stack_position() -> usize {
    let here = 0u8;
    std::hint::black_box(&raw const here) as usize
}

fn halt<'a>(s: Stop) -> Exn<'a, Val> {
    Exn::halt(s as i32)
}

fn tick<'a>(input: &Val) -> std::result::Result<Val, Exn<'a, Val>> {
    if STACK_BASE.get().abs_diff(stack_position()) > STACK / 4 * 3 {
        return Err(halt(Stop::Depth));
    }
    let n = STEPS.get() + 1;
    STEPS.set(n);
    if n.is_multiple_of(256) {
        if n > MAX_STEPS || DEADLINE.get().is_some_and(|d| Instant::now() > d) {
            return Err(halt(Stop::Time));
        }
        if nesting(input) > MAX_NESTING {
            return Err(halt(Stop::Depth));
        }
    }
    Ok(Val::Null)
}

/// Depth along the first nested value of each level: enough to notice a value wrapped again and again.
fn nesting(v: &Val) -> usize {
    let mut v = v.clone();
    let mut depth = 0;
    while depth <= MAX_NESTING {
        let nested = |x: &&Val| matches!(x, Val::Arr(_) | Val::Obj(_));
        let next = match &v {
            Val::Arr(a) => a.iter().take(8).find(nested).cloned(),
            Val::Obj(o) => o.values().take(8).find(nested).cloned(),
            _ => None,
        };
        let Some(next) = next else { break };
        v = next;
        depth += 1;
    }
    depth
}

fn bits(v: &Val) -> u64 {
    match v {
        Val::Num(Num::BigInt(b)) => b.bits(),
        _ => 64,
    }
}

fn fits(l: &Val, r: &Val, multiply: bool) -> bool {
    let text = |v: &Val| match v {
        Val::TStr(s) | Val::BStr(s) => Some(s.len()),
        _ => None,
    };
    match (l, r) {
        (Val::Num(_), Val::Num(_)) => bits(l) + bits(r) < MAX_BITS,
        (Val::Num(n), s) | (s, Val::Num(n)) if multiply => {
            let Some(len) = text(s) else { return true };
            let times = match n {
                Num::Int(i) => usize::try_from(*i).unwrap_or(0),
                Num::Float(f) => *f as usize,
                Num::BigInt(_) | Num::Dec(_) => usize::MAX,
            };
            len.saturating_mul(times) <= MAX_TEXT
        }
        (Val::Arr(a), Val::Arr(b)) => a.len() + b.len() <= MAX_ITEMS,
        (Val::Obj(a), Val::Obj(b)) => a.len() + b.len() <= MAX_ITEMS,
        _ => text(l).unwrap_or(0) + text(r).unwrap_or(0) <= MAX_TEXT,
    }
}

fn guard_funs() -> impl Iterator<Item = Fun<Data>> {
    [
        native::<Data>(("xnz_tick", v(0), |cv| Box::new(std::iter::once(tick(&cv.1))))),
        native::<Data>(("xnz_add", v(2), |mut cv| {
            let (r, l) = (cv.0.pop_var(), cv.0.pop_var());
            if !fits(&l, &r, false) {
                return Box::new(std::iter::once(Err(halt(Stop::Memory))));
            }
            bome(l + r)
        })),
        native::<Data>(("xnz_mul", v(2), |mut cv| {
            let (r, l) = (cv.0.pop_var(), cv.0.pop_var());
            if !fits(&l, &r, true) {
                return Box::new(std::iter::once(Err(halt(Stop::Memory))));
            }
            bome(l * r)
        })),
        // Nested arrays share memory, so a small value can print as gigabytes.
        native::<Data>(("xnz_printable", v(0), |cv| {
            let small = !matches!(cv.1, Val::Arr(_) | Val::Obj(_)) || print(&cv.1, None, false, MAX_TEXT, &mut vec![]).is_ok();
            Box::new(std::iter::once(if small { Ok(cv.1) } else { Err(halt(Stop::Memory)) }))
        })),
    ]
    .into_iter()
}

type T<'s> = Term<&'s str>;

fn call<'s>(name: &'s str, args: Vec<T<'s>>) -> T<'s> {
    Term::Call(name, args)
}

/// `xnz_tick as $xnz | body`: a binding, so that `body` still works in path expressions.
fn ticked(body: T<'_>) -> T<'_> {
    bind(call("xnz_tick", vec![]), "$xnz", body)
}

fn bind<'s>(value: T<'s>, var: &'s str, body: T<'s>) -> T<'s> {
    Term::BinOp(Box::new(value), BinaryOp::Pipe(Some(Pattern::Var(var))), Box::new(body))
}

fn guard_def(d: Def<&str>) -> Def<&str> {
    Def { body: ticked(guard(d.body)), ..d }
}

fn boxed(mut t: Box<T<'_>>) -> Box<T<'_>> {
    *t = guard(std::mem::replace(&mut *t, Term::Id));
    t
}

fn guard(t: T<'_>) -> T<'_> {
    let checked = |op: &ops::Math| match op {
        ops::Math::Add => Some("xnz_add"),
        ops::Math::Mul => Some("xnz_mul"),
        _ => None,
    };
    match t {
        Term::Str(fmt, parts) => {
            let part = |p| match p {
                StrPart::Term(t) => {
                    let printable = call("xnz_printable", vec![]);
                    StrPart::Term(Term::BinOp(Box::new(guard(t)), BinaryOp::Pipe(None), Box::new(printable)))
                }
                p => p,
            };
            Term::Str(fmt, parts.into_iter().map(part).collect())
        }
        Term::Arr(t) => Term::Arr(t.map(boxed)),
        Term::Obj(kvs) => Term::Obj(kvs.into_iter().map(|(k, v)| (guard(k), v.map(guard))).collect()),
        Term::Neg(t) => Term::Neg(boxed(t)),
        Term::BinOp(l, BinaryOp::Math(op), r) if checked(&op).is_some() => {
            let (l, r) = (guard(*l), guard(*r));
            let args = vec![Term::Var("$xnz_l"), Term::Var("$xnz_r")];
            bind(l, "$xnz_l", bind(r, "$xnz_r", call(checked(&op).unwrap_or_default(), args)))
        }
        Term::BinOp(l, BinaryOp::UpdateMath(op), r) if checked(&op).is_some() => {
            let add = call(checked(&op).unwrap_or_default(), vec![Term::Id, Term::Var("$xnz_r")]);
            bind(guard(*r), "$xnz_r", Term::BinOp(boxed(l), BinaryOp::Update, Box::new(add)))
        }
        Term::BinOp(l, op, r) => Term::BinOp(boxed(l), op, boxed(r)),
        Term::Label(x, t) => Term::Label(x, boxed(t)),
        Term::Fold(name, xs, pat, args) => {
            let mut args: Vec<_> = args.into_iter().map(guard).collect();
            if let Some(update) = args.get_mut(1) {
                *update = ticked(std::mem::take(update));
            }
            Term::Fold(name, boxed(xs), pat, args)
        }
        Term::TryCatch(t, c) => Term::TryCatch(boxed(t), c.map(boxed)),
        Term::IfThenElse(cases, or) => {
            Term::IfThenElse(cases.into_iter().map(|(c, t)| (guard(c), guard(t))).collect(), or.map(boxed))
        }
        Term::Def(defs, t) => Term::Def(defs.into_iter().map(guard_def).collect(), boxed(t)),
        Term::Call(f, args) => Term::Call(f, args.into_iter().map(guard).collect()),
        Term::Path(t, path) => {
            use jaq_core::path::{Part, Path};
            let part = |p| match p {
                Part::Index(i) => Part::Index(guard(i)),
                Part::Range(a, b) => Part::Range(a.map(guard), b.map(guard)),
            };
            Term::Path(boxed(t), Path(path.0.into_iter().map(|(p, opt)| (part(p), opt)).collect()))
        }
        t @ (Term::Id | Term::Recurse | Term::Num(_) | Term::Break(_) | Term::Var(_)) => t,
    }
}

const GUARDED_RANGE: &str = "def range($from; $to; $by): xnz_range($from; $to; $by) | (xnz_tick as $xnz | .);";

fn syntax_error(code: &str, part: &str, message: &str) -> Error {
    // `part` is a slice of `code`, unless the error is at the end.
    let at = (part.as_ptr() as usize).checked_sub(code.as_ptr() as usize).filter(|i| *i < code.len());
    let column = at.map_or(code.len(), |i| i.min(code.len()));
    let (line, column) = crate::util::line_col(code, column);
    let place = if line > 1 { format!("{line}:{column}") } else { column.to_string() };
    Error::param("filter", format!("{message} (at {place})"))
}

fn execute(job: &Job) -> Result<(String, usize)> {
    DEADLINE.set(Some(Instant::now() + TIME));
    STACK_BASE.set(stack_position());
    let code = job.filter.as_str();

    let tokens = Lexer::new(code).lex().map_err(|errs| match errs.first() {
        // `Expect::as_str` panics on delimiters it does not know, so only the position is used.
        Some((_, found)) => syntax_error(code, found, "Unexpected or unfinished text"),
        None => Error::param("filter", "invalid filter"),
    })?;
    let term = Parser::new(&tokens).parse(|p| p.term()).map_err(|errs| match errs.first() {
        Some((expected, found)) => {
            let found = found.map_or("", |t| t.0);
            syntax_error(code, found, &format!("Expected {}", expected.as_str()))
        }
        None => Error::param("filter", "invalid filter"),
    })?;

    let mut defs: Vec<Def<&str>> = jaq_core::load::parse(GUARDED_RANGE, |p| p.defs()).unwrap_or_default();
    for d in jaq_core::defs().chain(jaq_std::defs()).chain(jaq_json::defs()) {
        defs.push(guard_def(d));
    }
    defs.push(Def { name: "xnz_main", args: vec![], body: guard(term) });
    let funs =
        jaq_core::funs().chain(jaq_std::funs()).chain(jaq_json::funs()).chain(guard_funs()).filter_map(|(name, args, f)| {
            let name: &str = if name == "range" { "xnz_range" } else { name };
            // Reading the environment has no use here and could put secrets on screen.
            (name != "env").then_some((name, args, f))
        });
    let arena = Arena::default();
    let modules = Loader::new(defs)
        .load(&arena, File { code: "xnz_main", path: () })
        .map_err(|_| Error::param("filter", "invalid filter"))?;
    let filter = Compiler::<_, Data>::default().with_funs(funs).compile(modules).map_err(|errs| {
        match errs.iter().flat_map(|(_, e)| e).next() {
            Some((name, kind)) => syntax_error(code, name, &format!("Unknown {} `{name}`", kind.as_str())),
            None => Error::param("filter", "invalid filter"),
        }
    })?;

    let mut out = Vec::new();
    let mut count = 0;
    for input in &job.inputs {
        let input = jaq_json::read::parse_single(input.as_bytes()).map_err(Error::corrupt)?;
        let ctx = Ctx::<Data>::new(&filter.lut, Vars::new([]));
        for result in filter.id.run((ctx, input)) {
            let value = match result {
                Ok(v) => v,
                Err(e) => match e.get_err() {
                    Ok(e) => return Err(Error::param("filter", clip(&e))),
                    Err(e) => match e.get_halt() {
                        Ok(code) => match [Stop::Time, Stop::Depth, Stop::Memory].into_iter().find(|s| *s as i32 == code) {
                            Some(s) => return Err(s.error()),
                            None => return finish(out, count),
                        },
                        Err(_) => return Err(Error::param("filter", "`break` outside of its label")),
                    },
                },
            };
            if count > 0 {
                out.push(b'\n');
            }
            print(&value, job.indent.as_deref(), job.raw, MAX_OUTPUT, &mut out).map_err(|_| Stop::Memory.error())?;
            count += 1;
            if DEADLINE.get().is_some_and(|d| Instant::now() > d) {
                return Err(Stop::Time.error());
            }
        }
    }
    finish(out, count)
}

fn finish(out: Vec<u8>, count: usize) -> Result<(String, usize)> {
    Ok((String::from_utf8_lossy(&out).into_owned(), count))
}

/// Messages quote the value at fault, which can be the whole document.
fn clip(e: &jaq_json::Error) -> String {
    let mut out = Bounded { out: &mut vec![], limit: 400 };
    let whole = io::Write::write_fmt(&mut out, format_args!("{e}")).is_ok();
    let text = String::from_utf8_lossy(out.out).into_owned();
    if whole { text } else { text + "…" }
}

struct Bounded<'a> {
    out: &'a mut Vec<u8>,
    limit: usize,
}

impl io::Write for Bounded<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if self.out.len() + b.len() > self.limit {
            return Err(io::Error::other("too long"));
        }
        self.out.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn print(v: &Val, indent: Option<&str>, raw: bool, limit: usize, out: &mut Vec<u8>) -> io::Result<()> {
    let mut w = Bounded { out, limit };
    if let (true, Val::TStr(s)) = (raw, v) {
        return io::Write::write_all(&mut w, s);
    }
    let pp = jaq_json::write::Pp { indent: indent.map(str::to_owned), sep_space: indent.is_some(), ..Default::default() };
    jaq_json::write::write(&mut w, &pp, 0, v)
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run, try_run};
    use serde_json::json;
    use std::time::Instant;
    use xnz_core::ErrorCode;

    const SRC: &str = r#"{"users":[{"name":"Ana","age":31,"tags":["a","b"]},{"name":"Zé","age":25,"tags":[]}],"big":12345678901234567890123,"dec":1.10}"#;

    fn q(filter: &str) -> String {
        run("dev.json_query", SRC, json!({"filter": filter, "compact": true})).text
    }

    #[test]
    fn common_filters() {
        assert_eq!(q(".users[].name"), "\"Ana\"\n\"Zé\"");
        assert_eq!(q(".users | map(select(.age > 30) | .name)"), r#"["Ana"]"#);
        assert_eq!(q("[.users[].age] | add"), "56");
        assert_eq!(q(".big, .dec"), "12345678901234567890123\n1.10");
        assert_eq!(q(r#".users[0] | "\(.name) (\(.age)): \(.tags)""#), r#""Ana (31): [\"a\",\"b\"]""#);
        assert_eq!(q(".users[0].age += 1 | .users[0].age"), "32");
        assert_eq!(q("[limit(3; repeat(1))]"), "[1,1,1]");
        assert_eq!(q("[range(5)] | map(. * 2 + 1)"), "[1,3,5,7,9]");
        assert_eq!(q("[(1,2) + (10,20)]"), "[11,21,12,22]");
        assert_eq!(q("def f: if . > 3 then . else (. + 1 | f) end; 0 | f"), "4");
        assert_eq!(q(".users | group_by(.age) | length"), "2");
        assert_eq!(q("[paths(type == \"number\")] | length"), "4");
        assert_eq!(q("del(.users, .dec) | keys"), r#"["big"]"#);
        assert_eq!(q(r#"[.users[].name | test("^A")]"#), "[true,false]");
        assert_eq!(q(r#""x" * 3"#), "\"xxx\"");
        assert_eq!(q("to_entries | map(.key)"), r#"["users","big","dec"]"#);
    }

    #[test]
    fn output_options() {
        let raw = run("dev.json_query", SRC, json!({"filter": ".users[].name", "raw": true}));
        assert_eq!((raw.text.as_str(), fact(&raw, "results")), ("Ana\nZé", "2"));
        assert_eq!(run("dev.json_query", "[1]", json!({})).text, "[\n  1\n]");
        let lines = "{\"a\":1}\n{\"a\":2}";
        assert_eq!(run("dev.json_query", lines, json!({"filter": ".a"})).text, "1\n2");
        assert_eq!(run("dev.json_query", lines, json!({"filter": "map(.a)", "slurp": true, "compact": true})).text, "[1,2]");
    }

    #[test]
    fn mistakes_name_the_filter_and_the_place() {
        for (filter, needle) in [
            (".users[", "at 8"),
            (".a |", "at 5"),
            ("nope(1)", "`nope`"),
            (".users.name", "cannot"),
            ("env", "`env`"),
            ("$x", "`$x`"),
        ] {
            let e = try_run("dev.json_query", SRC, json!({"filter": filter})).unwrap_err();
            assert_eq!(e.param.as_deref(), Some("filter"), "{filter}");
            assert!(e.detail.contains(needle), "{filter}: {}", e.detail);
        }
        assert_eq!(run("dev.json_query", "{", json!({})).diagnostics.len(), 1);
    }

    #[test]
    fn runaway_filters_are_stopped() {
        let start = Instant::now();
        for filter in [
            "def f: 1 + f; f",
            "def f: f; f",
            "def f: try error(1) catch f; f",
            "[range(1e15)] | length",
            "[repeat(1)]",
            "reduce range(1000) as $i (\"ab\"; . + .)",
            "reduce range(1000) as $i (2; . * .)",
            "reduce range(100) as $i (1; [., .])",
            "reduce range(100) as $i (1; [., .]) | \"\\(.)\"",
            "reduce range(10000000) as $i (0; [.])",
            "\"abc\" * 1e12",
            "last(range(0; 1; 0))",
        ] {
            let e = try_run("dev.json_query", "null", json!({"filter": filter})).unwrap_err();
            let ok = matches!(e.code, ErrorCode::Timeout | ErrorCode::TooLarge | ErrorCode::InvalidParam);
            assert!(ok, "{filter}: {e}");
        }
        assert!(start.elapsed().as_secs() < 15, "{:?}", start.elapsed());
        assert_eq!(run("dev.json_query", "null", json!({"filter": "1, halt, 2"})).text, "1");
    }
}
