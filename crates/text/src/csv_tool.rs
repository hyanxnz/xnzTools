use serde::{Deserialize, Serialize};
use xnz_core::{CallCtx, Category, Error, FileKind, Registry, Result, ToolSpec};

const DELIMITERS: [u8; 4] = *b",;\t|";
const DEFAULT_ROWS: usize = 5_000;
const MAX_ROWS: usize = 100_000;
const MAX_COLUMNS: usize = 2_000;

pub fn register(r: &mut Registry) {
    r.ui(ToolSpec::custom("dev.csv", Category::Dev).accepting(&[FileKind::Text]));
    r.call("text.csv", |ctx, args| Ok(serde_json::to_value(read(ctx, serde_json::from_value(args)?)?)?));
}

/// The delimiter that splits the first rows most evenly.
pub fn sniff(text: &str) -> u8 {
    let mut end = text.len().min(64 << 10);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let sample = &text[..end];
    let score = |d: &u8| {
        let mut reader = csv::ReaderBuilder::new().delimiter(*d).flexible(true).has_headers(false).from_reader(sample.as_bytes());
        let widths: Vec<usize> = reader.records().take(30).map_while(std::result::Result::ok).map(|r| r.len()).collect();
        let first = widths.first().copied().unwrap_or(1);
        if first < 2 {
            return 0;
        }
        let same = widths.iter().filter(|w| **w == first).count();
        // Evenness first, then the number of columns.
        same * 1000 / widths.len().max(1) * 1000 + first.min(999)
    };
    DELIMITERS.into_iter().rev().max_by_key(score).unwrap_or(b',')
}

#[derive(Deserialize)]
struct Args {
    text: String,
    delimiter: Option<String>,
    has_header: Option<bool>,
    max_rows: Option<usize>,
}

#[derive(Serialize)]
struct Table {
    delimiter: String,
    has_header: bool,
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
    total_rows: usize,
    column_types: Vec<&'static str>,
    /// 1-based data rows whose number of cells differs from the header.
    uneven_rows: Vec<usize>,
}

fn read(ctx: &CallCtx, a: Args) -> Result<Table> {
    let text = a.text.trim_start_matches('\u{feff}');
    let delimiter = match a.delimiter.as_deref().filter(|d| !d.is_empty()) {
        Some("\\t") => b'\t',
        Some(d) if d.len() == 1 && !matches!(d, "\"" | "\n" | "\r") => d.as_bytes()[0],
        Some(d) => return Err(Error::param("delimiter", format!("`{d}` is not a single character"))),
        None => sniff(text),
    };
    let limit = a.max_rows.unwrap_or(DEFAULT_ROWS).min(MAX_ROWS);
    let mut reader =
        csv::ReaderBuilder::new().delimiter(delimiter).flexible(true).has_headers(false).from_reader(text.as_bytes());
    let mut records = reader.records();
    let first: Vec<String> = match records.next() {
        Some(r) => r.map_err(Error::corrupt)?.iter().map(str::to_owned).collect(),
        None => vec![],
    };
    if first.len() > MAX_COLUMNS {
        return Err(crate::util::too_large("the table"));
    }
    let second: Option<Vec<String>> = match records.next() {
        Some(r) => Some(r.map_err(Error::corrupt)?.iter().map(str::to_owned).collect()),
        None => None,
    };
    let has_header = a.has_header.unwrap_or_else(|| looks_like_header(&first, second.as_deref()));
    let numbered = |n: usize| (1..=n).map(|i| format!("column_{i}")).collect::<Vec<_>>();
    let headers = if has_header { first.clone() } else { numbered(first.len()) };
    let mut kinds = vec![Kind::Empty; headers.len()];
    let mut t = Table {
        delimiter: (delimiter as char).to_string(),
        has_header,
        headers,
        rows: vec![],
        total_rows: 0,
        column_types: vec![],
        uneven_rows: vec![],
    };
    let mut add = |row: Vec<String>, t: &mut Table| {
        t.total_rows += 1;
        if row.len() != t.headers.len() && t.uneven_rows.len() < 100 {
            t.uneven_rows.push(t.total_rows);
        }
        for (k, cell) in kinds.iter_mut().zip(&row) {
            *k = k.merge(Kind::of(cell.trim()));
        }
        if t.rows.len() < limit {
            t.rows.push(row);
        }
    };
    if !has_header && !first.is_empty() {
        add(first, &mut t);
    }
    if let Some(row) = second {
        add(row, &mut t);
    }
    for (i, record) in records.enumerate() {
        if i % 4096 == 0 {
            ctx.cancel.check()?;
        }
        add(record.map_err(Error::corrupt)?.iter().map(str::to_owned).collect(), &mut t);
    }
    // Rows wider than the header still need a column to be shown in.
    let widest = t.rows.iter().map(Vec::len).max().unwrap_or(0).min(MAX_COLUMNS);
    for i in t.headers.len()..widest {
        t.headers.push(format!("column_{}", i + 1));
    }
    kinds.resize(t.headers.len(), Kind::Text);
    t.column_types = kinds.iter().map(|k| k.name()).collect();
    Ok(t)
}

fn looks_like_header(first: &[String], second: Option<&[String]>) -> bool {
    let kinds = |r: &[String]| r.iter().map(|c| Kind::of(c.trim())).collect::<Vec<_>>();
    let head = kinds(first);
    if head.iter().any(|k| matches!(k, Kind::Integer | Kind::Number | Kind::Date | Kind::Boolean)) {
        return false;
    }
    let unique = first.iter().collect::<std::collections::HashSet<_>>().len() == first.len();
    // Texts over texts say nothing; a first row of names is by far the usual case.
    unique && second.is_some()
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Empty,
    Integer,
    Number,
    Boolean,
    Date,
    Text,
}

impl Kind {
    fn of(s: &str) -> Self {
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        let unsigned = s.strip_prefix(['-', '+']).unwrap_or(s);
        match () {
            () if s.is_empty() => Self::Empty,
            // Codes such as 007 are not quantities.
            () if digits(unsigned) && (unsigned == "0" || !unsigned.starts_with('0')) && unsigned.len() < 19 => Self::Integer,
            () if is_decimal(unsigned) => Self::Number,
            () if ["true", "false", "sim", "não", "yes", "no"].iter().any(|b| s.eq_ignore_ascii_case(b)) => Self::Boolean,
            () if is_date(s) => Self::Date,
            () => Self::Text,
        }
    }
    fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Empty, k) | (k, Self::Empty) => k,
            (a, b) if a == b => a,
            (Self::Integer | Self::Number, Self::Integer | Self::Number) => Self::Number,
            _ => Self::Text,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Integer => "integer",
            Self::Number => "number",
            Self::Boolean => "boolean",
            Self::Date => "date",
            Self::Text => "text",
        }
    }
}

/// `1.5`, `1,5`, `1,234.56` and `1.234,56`.
fn is_decimal(s: &str) -> bool {
    let Some(i) = s.rfind(['.', ',']) else { return false };
    let (int, frac) = (&s[..i], &s[i + 1..]);
    let group = if s.as_bytes()[i] == b'.' { ',' } else { '.' };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mut groups = int.split(group);
    let head = groups.next().unwrap_or("");
    digits(frac) && digits(head) && groups.all(|g| g.len() == 3 && digits(g))
}

fn is_date(s: &str) -> bool {
    let day = s.split([' ', 'T']).next().unwrap_or(s);
    let parts: Vec<&str> = day.split(['-', '/']).collect();
    let [a, b, c] = parts[..] else { return false };
    let n = |s: &str| s.parse::<u32>().ok().filter(|_| s.bytes().all(|b| b.is_ascii_digit()));
    let (Some(x), Some(y), Some(z)) = (n(a), n(b), n(c)) else { return false };
    let day_month = |d: u32, m: u32| (1..=31).contains(&d) && (1..=12).contains(&m);
    match (a.len(), c.len()) {
        (4, 1 | 2) => day_month(z, y),
        (1 | 2, 4) => day_month(x, y) || day_month(y, x),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::{call, try_call};
    use serde_json::json;

    #[test]
    fn reads_quotes_newlines_and_types() {
        let src = "\u{feff}nome;valor;data;ok;cod\r\n\"Silva; \"\"Zé\"\"\";1.234,56;2024-01-31;true;007\r\n\"duas\nlinhas\";2;31/12/2024;false;12\r\n";
        let t = call("text.csv", json!({"text": src}));
        assert_eq!(t["delimiter"], ";");
        assert_eq!(t["headers"], json!(["nome", "valor", "data", "ok", "cod"]));
        assert_eq!(t["rows"][0][0], "Silva; \"Zé\"");
        assert_eq!(t["rows"][1][0], "duas\nlinhas");
        assert_eq!(t["column_types"], json!(["text", "number", "date", "boolean", "text"]));
        assert_eq!(t["total_rows"], 2);
    }

    #[test]
    fn headerless_uneven_and_bounded() {
        let t = call("text.csv", json!({"text": "1,2\n3,4,5\n6\n", "max_rows": 2}));
        assert_eq!(t["has_header"], false);
        assert_eq!(t["headers"], json!(["column_1", "column_2", "column_3"]));
        assert_eq!((t["total_rows"].clone(), t["rows"].as_array().unwrap().len()), (json!(3), 2));
        assert_eq!(t["uneven_rows"], json!([2, 3]));
    }

    #[test]
    fn odd_input() {
        assert_eq!(call("text.csv", json!({"text": ""}))["total_rows"], 0);
        assert_eq!(call("text.csv", json!({"text": "\"never closed, a\nb"}))["total_rows"], 1);
        assert!(try_call("text.csv", json!({"text": "a", "delimiter": "é"})).is_err());
        assert!(try_call("text.csv", json!({})).is_err());
    }

    #[test]
    fn sniffs_delimiters() {
        for (src, d) in [("a,b\n1,2", b','), ("a;b\n1,5;2,5", b';'), ("a\tb,c\n1\t2", b'\t'), ("a|b\nc|d", b'|'), ("abc", b',')] {
            assert_eq!(super::sniff(src), d, "{src}");
        }
    }
}
