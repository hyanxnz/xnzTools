use crate::rx::{Flags, compile, for_each_match, replace};
use crate::util::Utf16Cursor;
use serde::{Deserialize, Serialize};
use xnz_core::{Category, Error, FileKind, Registry, Result, ToolSpec};

const MAX_MATCHES: usize = 10_000;

pub fn register(r: &mut Registry) {
    r.ui(ToolSpec::custom("dev.regex", Category::Dev).accepting(&[FileKind::Text]));
    r.call("text.regex", |_, args| Ok(serde_json::to_value(run(&serde_json::from_value(args)?)?)?));
}

#[derive(Deserialize)]
struct Args {
    pattern: String,
    /// Any of `g i m s x`; `u`, `y`, `d` and `v` are accepted and ignored.
    #[serde(default)]
    flags: String,
    text: String,
    replacement: Option<String>,
}

#[derive(Serialize, Default)]
struct Report {
    error: Option<Problem>,
    /// Names of groups 1.., `null` when unnamed.
    group_names: Vec<Option<String>>,
    matches: Vec<Found>,
    /// More matches exist than were returned.
    truncated: bool,
    replaced: Option<String>,
}

#[derive(Serialize)]
struct Problem {
    message: String,
    /// UTF-16 offset in the pattern.
    position: Option<usize>,
}

/// Offsets are in UTF-16 units, ready for JavaScript's `slice`.
#[derive(Serialize)]
struct Found {
    start: usize,
    end: usize,
    line: usize,
    /// `null` for a group that took no part in the match.
    groups: Vec<Option<[usize; 2]>>,
}

fn run(a: &Args) -> Result<Report> {
    if a.pattern.is_empty() {
        return Ok(Report::default());
    }
    if let Some(f) = a.flags.chars().find(|c| !"gimsxuydv".contains(*c)) {
        return Err(Error::param("flags", format!("unknown flag `{f}`")));
    }
    let has = |f| a.flags.contains(f);
    let flags = Flags { ignore_case: has('i'), multi_line: has('m'), dot_all: has('s'), extended: has('x') };
    let re = match compile(&a.pattern, flags) {
        Ok(re) => re,
        Err(e) => {
            let position = e.at.map(|i| Utf16Cursor::new(&a.pattern).at(i));
            return Ok(Report { error: Some(Problem { message: e.message, position }), ..Default::default() });
        }
    };
    let mut report =
        Report { group_names: re.capture_names().skip(1).map(|n| n.map(str::to_owned)).collect(), ..Default::default() };
    let mut starts = Utf16Cursor::new(&a.text);
    let mut line = 1;
    let mut line_at = 0;
    let all = for_each_match(&re, &a.text, |caps| {
        if report.matches.len() == MAX_MATCHES {
            return false;
        }
        let Some(m) = caps.get(0) else { return true };
        line += a.text[line_at..m.start()].matches('\n').count();
        line_at = m.start();
        let start = starts.at(m.start());
        // Groups lie around the match start, so each one is counted from there.
        let near = |i: usize| {
            if i >= m.start() {
                start + a.text[m.start()..i].chars().map(char::len_utf16).sum::<usize>()
            } else {
                start - a.text[i..m.start()].chars().map(char::len_utf16).sum::<usize>()
            }
        };
        let groups = (1..caps.len()).map(|i| caps.get(i).map(|g| [near(g.start()), near(g.end())])).collect();
        report.matches.push(Found { start, end: near(m.end()), line, groups });
        has('g')
    })?;
    report.truncated = has('g') && !all;
    if let Some(template) = &a.replacement {
        report.replaced = Some(replace(&re, &a.text, &crate::util::unescape_typed(template), has('g'))?.0);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use crate::testing::{call, try_call};
    use serde_json::{Value, json};

    #[test]
    fn matches_groups_and_replacement() {
        let text = "😀 Zé: 10\nAna: 7";
        let r = call(
            "text.regex",
            json!({"pattern": r"(?<nome>\w+): (\d+)(x)?", "flags": "g", "text": text, "replacement": "$2=$<nome>\\n"}),
        );
        assert_eq!(r["group_names"], json!(["nome", null, null]));
        assert_eq!(r["matches"][0], json!({"start": 3, "end": 9, "line": 1, "groups": [[3, 5], [7, 9], null]}));
        assert_eq!((r["matches"][1]["start"].as_u64(), r["matches"][1]["line"].as_u64()), (Some(10), Some(2)));
        assert_eq!(r["replaced"], "😀 10=Zé\n\n7=Ana\n");
        let units: Vec<u16> = text.encode_utf16().collect();
        assert_eq!(String::from_utf16(&units[10..13]).unwrap(), "Ana");
    }

    #[test]
    fn flags_and_lookaround() {
        let count = |pattern: &str, flags: &str| {
            call("text.regex", json!({"pattern": pattern, "flags": flags, "text": "Ab\naB\nab"}))["matches"]
                .as_array()
                .unwrap()
                .len()
        };
        assert_eq!(
            (count("ab", "g"), count("ab", "gi"), count("ab", "i"), count("^a", "gm"), count("b.a", "gs")),
            (1, 3, 1, 2, 1)
        );
        assert_eq!(count("(?<=a)b", "g"), 1);
        assert_eq!(count(r"(?i)(\w)b", "g"), 3);
    }

    #[test]
    fn problems() {
        let r = call("text.regex", json!({"pattern": "é(", "flags": "g", "text": "x"}));
        assert_eq!(r["error"]["position"], 1);
        assert_eq!(call("text.regex", json!({"pattern": "", "text": "x"}))["error"], Value::Null);
        assert!(try_call("text.regex", json!({"pattern": "a", "flags": "q", "text": "x"})).is_err());
        let many = call("text.regex", json!({"pattern": "a", "flags": "g", "text": "a".repeat(10_001)}));
        assert_eq!((many["matches"].as_array().unwrap().len(), &many["truncated"]), (10_000, &json!(true)));
        assert_eq!(call("text.regex", json!({"pattern": "a", "flags": "g", "text": "aaa"}))["truncated"], false);
    }
}
