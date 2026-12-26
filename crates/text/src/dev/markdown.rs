use comrak::{Options, markdown_to_html};
use serde::Deserialize;
use serde_json::json;
use xnz_core::{Category, FileKind, Registry, Result, ToolSpec};

const MAX_INPUT: usize = 8 << 20;

pub fn register(r: &mut Registry) {
    r.ui(ToolSpec::custom("dev.markdown", Category::Dev).accepting(&[FileKind::Text]));
    r.call("text.markdown", |_, args| {
        let a: Args = serde_json::from_value(args)?;
        Ok(json!({ "html": render(&a.text, a.gfm)? }))
    });
    r.call("text.markdown_export", |_, args| {
        let a: Args = serde_json::from_value(args)?;
        Ok(json!({ "html": document(&a.text, a.title.as_deref(), a.gfm)? }))
    });
}

fn yes() -> bool {
    true
}

#[derive(Deserialize)]
struct Args {
    text: String,
    /// Tables, task lists, strikethrough, bare links, footnotes and alerts.
    #[serde(default = "yes")]
    gfm: bool,
    title: Option<String>,
}

/// HTML inside the Markdown is shown as text, and links that could run code lose their target.
pub fn render(text: &str, gfm: bool) -> Result<String> {
    if text.len() > MAX_INPUT {
        return Err(crate::util::too_large("the document"));
    }
    let mut o = Options::default();
    o.extension.strikethrough = gfm;
    o.extension.table = gfm;
    o.extension.autolink = gfm;
    o.extension.tasklist = gfm;
    o.extension.footnotes = gfm;
    o.extension.alerts = gfm;
    o.extension.front_matter_delimiter = Some("---".into());
    o.extension.header_id_prefix = Some(String::new());
    o.render.r#unsafe = false;
    o.render.escape = true;
    Ok(markdown_to_html(text, &o))
}

fn document(text: &str, title: Option<&str>, gfm: bool) -> Result<String> {
    let body = render(text, gfm)?;
    let heading = || text.lines().find_map(|l| l.strip_prefix("# ")).map(|h| h.trim().trim_end_matches('#').trim());
    let title = title.map(str::trim).filter(|t| !t.is_empty()).or_else(heading).unwrap_or("Document");
    let title = html_escape::encode_text(title);
    let css = include_str!("markdown.css");
    Ok(format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{title}</title>\n<style>\n{css}</style>\n</head>\n<body>\n{body}</body>\n</html>\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{call, try_call};
    use std::time::Instant;

    fn html(text: &str) -> String {
        call("text.markdown", json!({ "text": text }))["html"].as_str().unwrap().to_owned()
    }

    #[test]
    fn renders_github_features() {
        let h = html("# Olá\n\n| a | b |\n|---|--:|\n| 1 | 2 |\n\n- [x] ok\n\n~~x~~ https://xnz.dev\n\n> [!NOTE]\n> hi");
        for part in [
            "<h1",
            "Olá",
            "<table>",
            "align=\"right\"",
            "type=\"checkbox\" checked",
            "<del>x</del>",
            "href=\"https://xnz.dev\"",
            "markdown-alert-note",
        ] {
            assert!(h.contains(part), "{part} in {h}");
        }
        let plain = call("text.markdown", json!({"text": "~~x~~", "gfm": false}));
        assert_eq!(plain["html"], "<p>~~x~~</p>\n");
    }

    #[test]
    fn nothing_can_run_code() {
        let h = html(
            "<script>alert(1)</script>\n\n<img src=x onerror=alert(1)>\n\n[a](javascript:alert(1)) [b](JaVaScRiPt:x) [c](data:text/html,x) <javascript:alert(1)>\n\n[d](java&#115;cript:x) ![e](vbscript:x) [f](https://ok.com \"\\\" onclick=x\")",
        );
        let lower = h.to_lowercase();
        assert!(!lower.contains("<script") && !lower.contains("<img src=x"), "{h}");
        for bad in ["href=\"javascript", "href=\"data:", "src=\"vbscript"] {
            assert!(!lower.contains(bad), "{bad}: {h}");
        }
        assert!(h.contains("https://ok.com") && h.contains("&quot; onclick"), "{h}");
    }

    #[test]
    fn exports_a_complete_page() {
        let page = |title: serde_json::Value| {
            call("text.markdown_export", json!({"text": "# Título <b>\n\ntexto", "title": title}))["html"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        assert!(page(json!("A & B")).contains("<title>A &amp; B</title>"));
        let p = page(json!(null));
        assert!(p.starts_with("<!DOCTYPE html>") && p.contains("<title>Título &lt;b&gt;</title>") && p.contains("<p>texto</p>"));
        assert!(p.contains("prefers-color-scheme") && p.trim_end().ends_with("</html>"));
    }

    #[test]
    fn hostile_nesting_is_quick() {
        let start = Instant::now();
        for s in [
            ">".repeat(50_000),
            "[".repeat(50_000),
            "*a ".repeat(20_000),
            "- ".repeat(5_000),
            "`".repeat(50_000),
            "![".repeat(20_000),
        ] {
            html(&s);
        }
        assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
        assert!(try_call("text.markdown", json!({"text": "a".repeat(MAX_INPUT + 1)})).is_err());
    }
}
