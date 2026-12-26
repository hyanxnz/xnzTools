use crate::csv_tool::sniff;
use crate::util::{check_output, diagnostic, unescape_typed};
use xnz_core::{Category, Error, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

const MAX_ROWS: usize = 100_000;

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("text.merge", Category::Text)
            .accepting(&[FileKind::Text])
            .params(vec![Param::multiline("data", ""), Param::text("separator", "\\n").advanced()]),
        run,
    );
}

enum Part<'a> {
    Text(&'a str),
    Column(usize),
    Number,
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    let data = p.str("data").trim_start_matches('\u{feff}');
    if input.is_empty() || data.trim().is_empty() {
        return Ok(TextOut::default());
    }
    let mut reader = csv::ReaderBuilder::new().delimiter(sniff(data)).flexible(true).from_reader(data.as_bytes());
    let bad = |e: csv::Error| Error::param("data", e.to_string());
    let headers: Vec<String> = reader.headers().map_err(bad)?.iter().map(|h| h.trim().to_lowercase()).collect();
    let mut out = TextOut::default();
    let mut parts = vec![];
    let mut at = 0;
    while let Some(open) = input[at..].find("{{").map(|i| at + i) {
        let Some(close) = input[open..].find("}}").map(|i| open + i) else {
            out.diagnostics.push(diagnostic(input, open, "This `{{` is never closed"));
            break;
        };
        let name = input[open + 2..close].trim();
        let part = match headers.iter().position(|h| *h == name.to_lowercase()) {
            Some(i) => Part::Column(i),
            None if name == "#" => Part::Number,
            None => {
                if out.diagnostics.len() < 50 {
                    let known = headers.join(", ");
                    out.diagnostics.push(diagnostic(
                        input,
                        open,
                        format!("There is no column `{name}`; the columns are: {known}"),
                    ));
                }
                Part::Text(&input[open..close + 2])
            }
        };
        parts.extend([Part::Text(&input[at..open]), part]);
        at = close + 2;
    }
    parts.push(Part::Text(&input[at..]));
    let separator = unescape_typed(p.str("separator"));
    let mut rows = 0;
    for record in reader.records().take(MAX_ROWS) {
        let record = record.map_err(bad)?;
        if rows > 0 {
            out.text.push_str(&separator);
        }
        rows += 1;
        for part in &parts {
            match part {
                Part::Text(t) => out.text.push_str(t),
                Part::Column(i) => out.text.push_str(record.get(*i).unwrap_or_default().trim()),
                Part::Number => out.text.push_str(&rows.to_string()),
            }
        }
        check_output(out.text.len())?;
    }
    Ok(out.fact("records", rows))
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run};
    use serde_json::json;

    #[test]
    fn fills_the_template() {
        let data = "Nome;Valor\nZé;\"1;5\"\nAna;2\n";
        let out = run("text.merge", "{{#}}. Olá {{ nome }}, R$ {{VALOR}} {x}", json!({ "data": data }));
        assert_eq!((out.text.as_str(), fact(&out, "records")), ("1. Olá Zé, R$ 1;5 {x}\n2. Olá Ana, R$ 2 {x}", "2"));
        assert_eq!(run("text.merge", "{{a}}", json!({"data": "a\n1\n2", "separator": "\\n--\\n"})).text, "1\n--\n2");
    }

    #[test]
    fn names_missing_columns() {
        let out = run("text.merge", "é {{a}} {{b}} {{", json!({"data": "a\n1"}));
        assert_eq!(out.text, "é 1 {{b}} {{");
        assert_eq!((out.diagnostics[0].column, out.diagnostics[1].column), (9, 15));
        assert!(run("text.merge", "x", json!({})).text.is_empty());
    }
}
