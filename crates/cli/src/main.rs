//! `xnz`: the same tools as the app, for terminals and scripts.
//!
//! Results go to standard output, everything about the run to standard error.
//! Exit codes: 0 all done, 1 something failed, 2 wrong usage, 130 cancelled.

mod catalog;
mod progress;

use clap::{Args, Parser, Subcommand, ValueEnum};
use progress::Progress;
use serde_json::{Map, Value, json};
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use xnz_core::*;
use xnz_engine::i18n::Lang;
use xnz_engine::store::{Store, read_workflow};
use xnz_engine::{presets, registry};

#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

const MAX_FILES: usize = 100_000;

#[derive(Parser)]
#[command(name = "xnz", version, about = "Offline toolbox for files, media, PDF, text and code", arg_required_else_help = true)]
struct Cli {
    /// Language of the messages: pt or en. Follows Windows when left out.
    #[arg(long, global = true, value_name = "LANG")]
    lang: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// List the tools, or only those of one category.
    List {
        category: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Find tools by name or by what they do.
    Search {
        #[arg(required = true)]
        words: Vec<String>,
    },
    /// Show what a tool accepts and its options.
    Info {
        tool: String,
        #[arg(long)]
        json: bool,
    },
    /// Run a tool on files. Folders are searched for files the tool accepts.
    Run {
        tool: String,
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[command(flatten)]
        params: ParamArgs,
        #[command(flatten)]
        out: OutArgs,
    },
    /// Run a text tool and print the result.
    Text {
        tool: String,
        /// The text itself. Without it, standard input is read.
        input: Option<String>,
        /// Read the text from a file.
        #[arg(short, long, conflicts_with = "input")]
        file: Option<PathBuf>,
        #[command(flatten)]
        params: ParamArgs,
        /// Print text, facts and problems as JSON.
        #[arg(long)]
        json: bool,
    },
    /// List or run workflows made in the app.
    #[command(subcommand)]
    Workflow(WorkflowCmd),
    /// Print the documentation of every tool.
    #[command(hide = true)]
    Catalog {
        #[arg(long)]
        markdown: bool,
    },
}

#[derive(Subcommand)]
enum WorkflowCmd {
    /// List saved workflows and built-in templates.
    List,
    /// Run a workflow: its name, its id, or an exported .json file.
    Run {
        workflow: String,
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[command(flatten)]
        out: OutArgs,
    },
}

#[derive(Args)]
struct ParamArgs {
    /// An option of the tool, as shown by `xnz info`. Passwords may be given as env:VARIABLE.
    #[arg(short, long = "param", value_name = "NAME=VALUE")]
    param: Vec<String>,
}

#[derive(Args, Default)]
struct OutArgs {
    /// Where to save. Without it, next to each original.
    #[arg(short, long, value_name = "FOLDER")]
    output: Option<PathBuf>,
    /// Name of the results: {name} is the original name, {n} or {n:3} a counter.
    #[arg(long, value_name = "PATTERN")]
    name: Option<String>,
    /// What to do when a file with that name exists.
    #[arg(long, value_enum)]
    conflict: Option<OnConflict>,
    /// Put the result in the original's place; the original goes to the recycle bin.
    #[arg(long, conflicts_with = "output")]
    replace: bool,
    /// Print the summary as JSON.
    #[arg(long)]
    json: bool,
    /// Print only errors.
    #[arg(short, long)]
    quiet: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum OnConflict {
    Rename,
    /// The existing file goes to the recycle bin.
    Overwrite,
    Skip,
}

impl OutArgs {
    fn apply(&self, o: &mut OutputOptions) -> Result<()> {
        if let Some(d) = &self.output {
            o.dir = Some(std::path::absolute(d)?);
            o.subfolder = None;
        }
        if let Some(n) = &self.name {
            o.pattern = n.clone();
        }
        match self.conflict {
            Some(OnConflict::Rename) => o.conflict = Conflict::Rename,
            Some(OnConflict::Overwrite) => o.conflict = Conflict::Overwrite,
            Some(OnConflict::Skip) => o.conflict = Conflict::Skip,
            None => {}
        }
        o.replace_original |= self.replace;
        Ok(())
    }
}

/// A failed command: the message was not printed yet.
struct Fail(u8, String);
impl From<Error> for Fail {
    fn from(e: Error) -> Self {
        Self(1, e.detail)
    }
}
type Done = Result<ExitCode, Fail>;

struct App {
    lang: Lang,
    registry: Registry,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let tag = cli.lang.or_else(sys_locale::get_locale).unwrap_or_default();
    let app = App { lang: Lang::from_tag(&tag), registry: registry() };
    match app.dispatch(cli.cmd) {
        Ok(code) => code,
        Err(Fail(code, message)) => {
            eprintln!("xnz: {message}");
            ExitCode::from(code)
        }
    }
}

impl App {
    fn t(&self, key: &str) -> &'static str {
        self.lang.get(key).unwrap_or_default()
    }

    fn dispatch(self, cmd: Cmd) -> Done {
        match cmd {
            Cmd::List { category, json } => self.list(category.as_deref(), json),
            Cmd::Search { words } => self.search(&words.join(" ")),
            Cmd::Info { tool, json } => self.info(&tool, json),
            Cmd::Run { tool, files, params, out } => self.run(&tool, &files, &params, &out),
            Cmd::Text { tool, input, file, params, json } => self.text(&tool, input, file, &params, json),
            Cmd::Workflow(WorkflowCmd::List) => self.workflows(),
            Cmd::Workflow(WorkflowCmd::Run { workflow, files, out }) => self.run_workflow(&workflow, &files, &out),
            Cmd::Catalog { markdown } => {
                print(&if markdown { catalog::markdown(&self.registry, self.lang) } else { pretty(&json!(self.specs())) });
                Ok(ExitCode::SUCCESS)
            }
        }
    }

    fn specs(&self) -> Vec<&ToolSpec> {
        self.registry.tools().iter().map(|t| &t.spec).collect()
    }

    fn line(&self, s: &ToolSpec) -> String {
        format!("{:<24} {}\n", s.id, self.t(&format!("{}.name", s.id)))
    }

    fn list(&self, category: Option<&str>, as_json: bool) -> Done {
        let wanted = category.map(fold);
        let mut out = String::new();
        let mut all = vec![];
        for c in Category::ALL {
            let id = json!(c).as_str().unwrap_or_default().to_string();
            let title = self.t(&format!("category.{id}"));
            if wanted.as_ref().is_some_and(|w| *w != id && !fold(title).starts_with(w.as_str())) {
                continue;
            }
            let tools: Vec<_> = self.specs().into_iter().filter(|s| s.category == c).collect();
            out += &format!("\n{title}\n");
            for s in &tools {
                out += &format!("  {}", self.line(s));
            }
            all.extend(tools);
        }
        if all.is_empty() {
            let ids: Vec<_> = Category::ALL.iter().map(|c| json!(c).as_str().unwrap_or_default().to_string()).collect();
            return Err(Fail(2, ids.join(", ")));
        }
        let out = if as_json { pretty(&json!(all)) } else { out };
        print(out.trim_start_matches('\n'));
        Ok(ExitCode::SUCCESS)
    }

    fn matches(&self, query: &str) -> Vec<&ToolSpec> {
        let words: Vec<String> = fold(query).split_whitespace().map(str::to_string).collect();
        let mut found: Vec<(usize, &ToolSpec)> = self
            .specs()
            .into_iter()
            .filter_map(|s| {
                let name = fold(&format!("{} {}", s.id, self.t(&format!("{}.name", s.id))));
                let rest = fold(&format!("{} {}", self.t(&format!("{}.keywords", s.id)), self.t(&format!("{}.desc", s.id))));
                let mut score = 0;
                for w in &words {
                    score += if name.contains(w.as_str()) {
                        3
                    } else if rest.contains(w.as_str()) {
                        1
                    } else {
                        return None;
                    };
                }
                Some((score, s))
            })
            .collect();
        found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        found.into_iter().map(|(_, s)| s).collect()
    }

    fn search(&self, query: &str) -> Done {
        let found = self.matches(query);
        print(&found.iter().map(|s| self.line(s)).collect::<String>());
        Ok(ExitCode::from(u8::from(found.is_empty())))
    }

    fn find(&self, id: &str) -> Result<&ToolDef, Fail> {
        self.registry.find(id).ok_or_else(|| {
            let mut message = self.t("cli.no_tool").replace("{name}", id);
            let near: Vec<_> = self.matches(&id.replace(['.', '_', '-'], " ")).iter().take(3).map(|s| s.id).collect();
            if !near.is_empty() {
                message += &format!(" {}", self.t("cli.similar").replace("{names}", &near.join(", ")));
            }
            Fail(2, message)
        })
    }

    fn info(&self, id: &str, as_json: bool) -> Done {
        let def = self.find(id)?;
        print(&if as_json { pretty(&json!(def.spec)) } else { catalog::card(def, self.lang) });
        Ok(ExitCode::SUCCESS)
    }

    fn params(&self, spec: &ToolSpec, args: &ParamArgs) -> Result<Map<String, Value>, Fail> {
        let mut map = Map::new();
        for given in &args.param {
            let (k, v) = given.split_once('=').ok_or_else(|| Fail(2, self.t("cli.bad_param").replace("{given}", given)))?;
            let secret = spec.params.iter().any(|p| p.key == k && matches!(p.kind, ParamKind::Password));
            let v = match v.strip_prefix("env:") {
                Some(name) if secret => std::env::var(name).map_err(|_| Fail(2, self.t("cli.no_env").replace("{name}", name)))?,
                _ => v.to_string(),
            };
            map.insert(k.into(), v.into());
        }
        // Checked here so that a typo is reported once instead of once per file.
        Params::resolve(&spec.params, &map).map_err(|e| Fail(2, self.explain(&e)))?;
        Ok(map)
    }

    fn explain(&self, e: &Error) -> String {
        let code = json!(e.code);
        let what = self.t(&format!("error.{}", code.as_str().unwrap_or_default())).trim_end_matches('.');
        match &e.param {
            Some(p) => format!("{what}: {p}: {}", e.detail),
            None => format!("{what} ({})", e.detail),
        }
    }

    fn engine(self, quiet: bool) -> (Arc<Engine>, Arc<Progress>, Lang) {
        let progress = Arc::new(Progress::new(!quiet && std::io::stderr().is_terminal()));
        (Engine::new(self.registry, Env::detect(), progress.clone()), progress, self.lang)
    }

    fn run(self, id: &str, files: &[PathBuf], params: &ParamArgs, out: &OutArgs) -> Done {
        let def = self.find(id)?;
        if !matches!(def.runner, Runner::Each(_) | Runner::Collect(_)) {
            let text = matches!(def.runner, Runner::Text(_));
            return Err(Fail(2, if text { format!("xnz text {id}") } else { self.t("cli.app_only").into() }));
        }
        let params = self.params(&def.spec, params)?;
        let inputs = self.inputs(files, &def.spec.accepts)?;
        let mut output = OutputOptions::default();
        out.apply(&mut output)?;
        let req = JobRequest { tool: id.into(), inputs, params, output };
        self.job(out, |e| e.submit(req.clone()), &req.inputs)
    }

    fn inputs(&self, files: &[PathBuf], accepts: &[FileKind]) -> Result<Vec<InputItem>, Fail> {
        let items = expand_inputs(&expand_globs(files), accepts, MAX_FILES);
        if items.is_empty() { Err(Fail(1, self.t("cli.nothing").into())) } else { Ok(items) }
    }

    fn job(self, out: &OutArgs, submit: impl FnOnce(&Arc<Engine>) -> Result<JobId>, inputs: &[InputItem]) -> Done {
        let texts = Self { lang: self.lang, registry: Registry::default() };
        let (engine, progress, _) = self.engine(out.quiet);
        let id = submit(&engine).map_err(|e| Fail(2, texts.explain(&e)))?;
        let stop = engine.clone();
        // The first Ctrl+C cancels cleanly, so no half-written file stays behind; the second one kills.
        let mut asked = false;
        let _ = ctrlc::set_handler(move || {
            if asked {
                std::process::exit(130);
            }
            asked = true;
            stop.cancel(id);
        });
        let sum = progress.wait();
        if out.json {
            print(&pretty(&json!(sum)));
        } else if !out.quiet {
            for r in &sum.reports {
                print(&pretty(r));
            }
            for f in &sum.outputs {
                print(&f.path.to_string_lossy());
            }
        }
        for (i, e) in &sum.errors {
            let file = e.file.as_ref().or(inputs.get(*i).map(|x| &x.path));
            let name = file.map(|p| p.display().to_string()).unwrap_or_default();
            eprintln!("{name}: {}", texts.explain(e));
        }
        if !out.quiet {
            let mut line = texts
                .t("cli.done")
                .replace("{done}", &sum.done.to_string())
                .replace("{failed}", &sum.failed.to_string())
                .replace("{skipped}", &sum.skipped.to_string());
            if sum.bytes_out > 0 {
                line += &format!("  {} -> {}", size(sum.bytes_in), size(sum.bytes_out));
            }
            eprintln!("{line}  {:.1} s", sum.ms as f64 / 1000.0);
        }
        Ok(ExitCode::from(match (&sum.cancelled, sum.failed) {
            (true, _) => {
                eprintln!("{}", texts.t("cli.cancelled"));
                130
            }
            (_, 0) => 0,
            _ => 1,
        }))
    }

    fn text(self, id: &str, input: Option<String>, file: Option<PathBuf>, params: &ParamArgs, as_json: bool) -> Done {
        let def = self.find(id)?;
        if !matches!(def.runner, Runner::Text(_)) {
            let files = matches!(def.runner, Runner::Each(_) | Runner::Collect(_));
            return Err(Fail(2, if files { format!("xnz run {id}") } else { self.t("cli.app_only").into() }));
        }
        let params = self.params(&def.spec, params)?;
        let input = match (input, file) {
            (Some(t), _) => t,
            (None, Some(f)) => read_text(&std::fs::read(f).map_err(Error::from)?),
            (None, None) if !def.spec.takes_input => String::new(),
            (None, None) => {
                let mut stdin = std::io::stdin().lock();
                if stdin.is_terminal() {
                    eprintln!("{}", self.t("cli.ask_text"));
                }
                let mut bytes = vec![];
                stdin.read_to_end(&mut bytes).map_err(Error::from)?;
                let mut text = read_text(&bytes);
                // Shells add a line break that is not part of the text.
                for end in ['\n', '\r'] {
                    if text.ends_with(end) {
                        text.pop();
                    }
                }
                text
            }
        };
        let out = self.registry.run_text(id, &input, &params).map_err(|e| Fail(1, self.explain(&e)))?;
        if as_json {
            print(&pretty(&json!(out)));
        } else {
            print(&out.text);
            for d in &out.diagnostics {
                eprintln!("{}:{}: {}", d.line, d.column, d.message);
            }
        }
        Ok(ExitCode::from(u8::from(!out.diagnostics.is_empty())))
    }

    fn known_workflows(&self) -> (Vec<Workflow>, Vec<Workflow>) {
        let mut templates = presets::templates();
        for w in &mut templates {
            w.name = self.t(&w.name).to_string();
        }
        (Store::open(&Env::detect().data_dir).workflows(), templates)
    }

    fn workflows(&self) -> Done {
        let (saved, templates) = self.known_workflows();
        let mut out = String::new();
        for (w, tag) in saved.iter().map(|w| (w, "")).chain(templates.iter().map(|w| (w, self.t("cli.template")))) {
            let steps: Vec<_> = w.active_steps().map(|(_, s)| s.tool.as_str()).collect();
            let tag = if tag.is_empty() { String::new() } else { format!(" ({tag})") };
            out += &format!("{}{tag}\n  {}: {}\n", w.name, w.id, steps.join(" > "));
        }
        print(&out);
        Ok(ExitCode::SUCCESS)
    }

    fn run_workflow(self, name: &str, files: &[PathBuf], out: &OutArgs) -> Done {
        let path = Path::new(name);
        let mut wf = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) && path.is_file() {
            read_workflow(path, &self.registry).map_err(|e| Fail(2, self.explain(&e)))?
        } else {
            let (saved, templates) = self.known_workflows();
            let wanted = fold(name);
            saved
                .into_iter()
                .chain(templates)
                .find(|w| w.id == name || fold(&w.name) == wanted)
                .ok_or_else(|| Fail(2, self.t("cli.no_workflow").replace("{name}", name)))?
        };
        out.apply(&mut wf.output)?;
        let accepts = match wf.active_steps().next() {
            Some((_, s)) => self.find(&s.tool)?.spec.accepts.clone(),
            None => vec![],
        };
        let inputs = self.inputs(files, &accepts)?;
        self.job(out, |e| e.submit_workflow(wf, inputs.clone()), &inputs)
    }
}

/// Windows shells hand `*.png` over untouched, so the last part of a path may be a pattern.
fn expand_globs(files: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = vec![];
    for f in files {
        let pattern = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if f.exists() || !pattern.contains(['*', '?']) {
            out.push(f.clone());
            continue;
        }
        let dir = f.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| wild(&pattern.to_lowercase(), &e.file_name().to_string_lossy().to_lowercase()))
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        found.sort();
        out.extend(found);
    }
    out
}

/// `*` is any run of characters, `?` exactly one.
fn wild(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut i, mut j, mut star) = (0, 0, None);
    while j < n.len() {
        if p.get(i) == Some(&'*') {
            star = Some((i, j));
            i += 1;
        } else if p.get(i).is_some_and(|c| *c == '?' || *c == n[j]) {
            i += 1;
            j += 1;
        } else if let Some((si, sj)) = star {
            i = si + 1;
            j = sj + 1;
            star = Some((si, sj + 1));
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// UTF-8 or UTF-16, which is what Windows PowerShell pipes and saves.
fn read_text(bytes: &[u8]) -> String {
    let wide =
        |f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes[2..].as_chunks().0.iter().map(|c| f(*c)).collect::<Vec<_>>());
    match bytes {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Lowercase without the accents Portuguese uses.
fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' => 'a',
            'é' | 'ê' => 'e',
            'í' => 'i',
            'ó' | 'ô' | 'õ' => 'o',
            'ú' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

fn size(n: u64) -> String {
    let n = n as f64;
    match n {
        n if n >= 1e9 => format!("{:.2} GB", n / 1e9),
        n if n >= 1e6 => format!("{:.2} MB", n / 1e6),
        n if n >= 1e3 => format!("{:.0} kB", n / 1e3),
        n => format!("{n} B"),
    }
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

/// Writes a line, ignoring a reader that went away (`xnz list | head`).
fn print(s: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(s.as_bytes());
    if !s.ends_with('\n') {
        let _ = out.write_all(b"\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_match_like_the_shell() {
        for (p, n, want) in [
            ("*.png", "a.png", true),
            ("*.png", "a.png.txt", false),
            ("foto ?.jpg", "foto 1.jpg", true),
            ("foto ?.jpg", "foto 12.jpg", false),
            ("a*b*c", "axxbyyc", true),
            ("*", "", true),
        ] {
            assert_eq!(wild(p, n), want, "{p} {n}");
        }
    }

    #[test]
    fn reads_what_powershell_writes() {
        assert_eq!(read_text(b"\xff\xfeo\0l\0\xe1\0"), "olá");
        assert_eq!(read_text(b"\xef\xbb\xbfol\xc3\xa1"), "olá");
    }
}
