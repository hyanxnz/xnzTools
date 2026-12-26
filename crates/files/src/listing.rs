//! Writes the contents of a folder as a text tree, a CSV table or a Markdown list.

use crate::fsx::{self, Entry, Kind, name_of};
use crate::walk::list;
use std::fmt::Write as _;
use std::path::Path;
use xnz_core::names::stem_of;
use xnz_core::{
    Category, Cost, Ctx, Error, ErrorCode, FileKind, Note, Outcome, Param, Params, Produces, Registry, Result, ToolSpec,
};

const MAX_LINES: usize = 500_000;
/// Deeper than any real folder structure; protects the stack.
const MAX_DEPTH: usize = 200;

pub fn register(r: &mut Registry) {
    let params = vec![
        Param::select("format", &["txt", "csv", "md"], "txt"),
        Param::bool("files", true),
        Param::bool("sizes", true),
        Param::int("depth", 0, 100, 0),
        Param::bool("hidden", false).advanced(),
        Param::select("csv_separator", &["comma", "semicolon"], "comma").when("format", &["csv"]).advanced(),
    ];
    let spec = ToolSpec::each("files.listing", Category::Files, &[FileKind::Folder], Produces::Kind(FileKind::Text));
    r.each(spec.suffix("-list").cost(Cost::Io).params(params), run);
}

struct Writer<'a> {
    ctx: &'a Ctx<'a>,
    p: &'a Params,
    root: &'a Path,
    out: String,
    lines: usize,
    unreadable: usize,
    sep: char,
}

fn run(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let sep = if p.str("csv_separator") == "semicolon" { ';' } else { ',' };
    let mut w = Writer { ctx, p, root: input, out: String::new(), lines: 0, unreadable: 0, sep };
    let format = p.str("format");
    match format {
        // The mark tells Excel that accents are UTF-8.
        "csv" => w.out.push_str(&format!("\u{feff}{}\r\n", ["path", "name", "type", "size", "modified"].join(&sep.to_string()))),
        "md" => writeln!(w.out, "# {}\n", markdown(&title(input))).map_err(Error::internal)?,
        _ => writeln!(w.out, "{}", title(input)).map_err(Error::internal)?,
    }
    list(input).map_err(|e| fsx::at(input, e))?;
    w.folder(input, "", 0)?;
    // Folders can have dots in their names, which the default name would take for an extension.
    let name = if ctx.name() == stem_of(input) { title(input) } else { ctx.name().to_string() };
    let out = ctx.output_named(&format!("{name}.{format}"));
    std::fs::write(&out, w.out)?;
    let done = Outcome::file(out);
    Ok(if w.unreadable > 0 { done.with_note(Note::new("folders_unreadable").arg("count", w.unreadable)) } else { done })
}

fn title(p: &Path) -> String {
    Some(name_of(p)).filter(|n| !n.is_empty()).unwrap_or_else(|| p.to_string_lossy().into_owned())
}

impl Writer<'_> {
    fn folder(&mut self, dir: &Path, indent: &str, depth: usize) -> Result<()> {
        self.ctx.check()?;
        let limit = self.p.int("depth") as usize;
        if (limit > 0 && depth >= limit) || depth >= MAX_DEPTH {
            return Ok(());
        }
        let Ok((mut entries, errors)) = list(dir) else {
            self.unreadable += 1;
            return Ok(());
        };
        self.unreadable += errors.len();
        let (files, hidden) = (self.p.bool("files"), self.p.bool("hidden"));
        entries.retain(|e| (files || e.kind == Kind::Dir) && (hidden || !e.hidden()));
        let key = |e: &Entry| (e.kind != Kind::Dir, e.name());
        entries.sort_by(|a, b| {
            let (a, b) = (key(a), key(b));
            a.0.cmp(&b.0).then_with(|| natord::compare_ignore_case(&a.1, &b.1))
        });
        let last = entries.len();
        for (i, e) in entries.iter().enumerate() {
            self.lines += 1;
            if self.lines > MAX_LINES {
                return Err(Error::new(ErrorCode::TooLarge, format!("more than {MAX_LINES} entries")));
            }
            let end = i + 1 == last;
            self.line(e, indent, end, depth);
            if e.kind == Kind::Dir {
                let deeper = format!("{indent}{}", if end { "    " } else { "│   " });
                self.folder(&e.path, &deeper, depth + 1)?;
            }
        }
        Ok(())
    }

    fn line(&mut self, e: &Entry, indent: &str, end: bool, depth: usize) {
        let name = e.name();
        let sizes = self.p.bool("sizes") && e.kind == Kind::File;
        let size = if sizes { format!(" ({})", human(e.size)) } else { String::new() };
        let slash = if e.kind == Kind::Dir { "/" } else { "" };
        let line = match self.p.str("format") {
            "csv" => {
                let rel = e.path.strip_prefix(self.root).unwrap_or(&e.path).to_string_lossy().into_owned();
                let kind = match e.kind {
                    Kind::Dir => "folder",
                    Kind::File => "file",
                    Kind::Link => "link",
                };
                let when = e.modified.and_then(fsx::local).map(|z| z.strftime("%Y-%m-%d %H:%M:%S").to_string());
                let bytes = if sizes { e.size.to_string() } else { String::new() };
                let cells = [csv(&rel, self.sep), csv(&name, self.sep), kind.into(), bytes, when.unwrap_or_default()];
                format!("{}\r\n", cells.join(&self.sep.to_string()))
            }
            "md" if e.kind == Kind::Dir => format!("{}- **{}/**\n", "  ".repeat(depth), markdown(&name)),
            "md" => format!("{}- {}{size}\n", "  ".repeat(depth), markdown(&name)),
            _ => format!("{indent}{}{name}{slash}{size}\n", if end { "└── " } else { "├── " }),
        };
        self.out.push_str(&line);
    }
}

fn csv(s: &str, sep: char) -> String {
    if s.contains([sep, '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.into() }
}

fn markdown(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if r"\`*_[]<>#|".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `1.5 MB`. Decimal units, like the rest of the app.
pub fn human(bytes: u64) -> String {
    let mut n = bytes as f64;
    for unit in ["B", "KB", "MB", "GB", "TB"] {
        if n < 999.5 || unit == "TB" {
            return if unit == "B" || n >= 100.0 { format!("{n:.0} {unit}") } else { format!("{n:.1} {unit}") };
        }
        n /= 1000.0;
    }
    unreachable!("the last unit always returns")
}
