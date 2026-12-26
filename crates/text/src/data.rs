//! Conversion between JSON, YAML, TOML, CSV and XML through the lossless JSON model.

use crate::json::value::{Json, Str, is_strict_number, write_string};
use crate::json::{INDENTS, indent_of, parse_one};
use crate::util::{invalid_at, too_large};
use crate::xml;
use std::collections::HashMap;
use xnz_core::{Category, Diagnostic, Error, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

const FROM: &[&str] = &["auto", "json", "yaml", "toml", "csv", "xml"];
const TO: &[&str] = &["json", "yaml", "toml", "csv", "xml"];
const MAX_COLUMNS: usize = 2_000;
const MAX_CELLS: usize = 20_000_000;
/// Longer lists inside a CSV cell are written as JSON instead of one column per item.
const MAX_SPREAD: usize = 32;
const MAX_DEPTH: usize = 256;

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("dev.data", Category::Dev).accepting(&[FileKind::Text]).params(vec![
            Param::select("from", FROM, "auto"),
            Param::select("to", TO, "json"),
            Param::select("indent", INDENTS, "2").when("to", &["json", "xml"]),
            Param::bool("infer_types", true).advanced(),
            Param::select("delimiter", &["auto", "comma", "semicolon", "tab", "pipe"], "auto").advanced(),
            Param::text("root_name", "root").when("to", &["xml"]).advanced(),
        ]),
        run,
    );
}

/// What the target format could not express, by `fact` key.
#[derive(Default)]
struct Losses(Vec<(&'static str, usize)>);

impl Losses {
    fn add(&mut self, key: &'static str) {
        match self.0.iter_mut().find(|(k, _)| *k == key) {
            Some((_, n)) => *n += 1,
            None => self.0.push((key, 1)),
        }
    }
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    if input.trim().is_empty() {
        return Ok(TextOut::default());
    }
    let mut losses = Losses::default();
    let from = match p.str("from") {
        "auto" => detect(input),
        f => FROM.iter().find(|k| **k == f).copied().unwrap_or("json"),
    };
    let infer = p.bool("infer_types");
    let parsed = match from {
        "yaml" => from_yaml(input, &mut losses),
        "toml" => from_toml(input, &mut losses),
        "csv" => from_csv(input, delimiter(p), infer),
        "xml" => from_xml(input, infer, &mut losses),
        _ => parse_one(input),
    };
    let value = match parsed {
        Ok(v) => v,
        Err(out) => return Ok(out.fact("detected", name_of(from))),
    };
    let text = match p.str("to") {
        "yaml" => to_yaml(&value),
        "toml" => to_toml(&value, &mut losses)?,
        "csv" => to_csv(&value, delimiter(p).unwrap_or(b','), &mut losses)?,
        "xml" => to_xml(&value, p.opt_str("root_name").unwrap_or("root"), indent_of(p), &mut losses),
        _ => value.pretty(indent_of(p)) + "\n",
    };
    crate::util::check_output(text.len())?;
    let lang = TO.iter().find(|t| **t == p.str("to")).copied().unwrap_or("json");
    let mut out = TextOut::new(text).lang(lang);
    if p.str("from") == "auto" {
        out = out.fact("detected", name_of(from));
    }
    if let Json::Arr(a) = &value {
        out = out.fact("records", a.len());
    }
    Ok(losses.0.into_iter().fold(out, |o, (k, n)| o.fact(k, n)))
}

fn name_of(format: &str) -> &'static str {
    match format {
        "yaml" => "YAML",
        "toml" => "TOML",
        "csv" => "CSV",
        "xml" => "XML",
        _ => "JSON",
    }
}

fn delimiter(p: &Params) -> Option<u8> {
    match p.str("delimiter") {
        "comma" => Some(b','),
        "semicolon" => Some(b';'),
        "tab" => Some(b'\t'),
        "pipe" => Some(b'|'),
        _ => None,
    }
}

pub fn detect(input: &str) -> &'static str {
    let t = input.trim_start_matches('\u{feff}').trim_start();
    if t.starts_with('<') {
        return "xml";
    }
    let first_line = t.lines().next().unwrap_or("").trim();
    let looks_like_toml_header = first_line.starts_with('[') && first_line.ends_with(']') && t.contains('=');
    if t.starts_with(['{', '[', '"']) && !looks_like_toml_header {
        return "json";
    }
    if t.contains('=') && toml::from_str::<toml::Table>(input).is_ok() {
        return "toml";
    }
    let yaml_line = |l: &str| l.starts_with("- ") || l == "-" || l == "---" || l.ends_with(':') || l.contains(": ");
    let lines: Vec<&str> =
        t.lines().map(str::trim_end).filter(|l| !l.trim().is_empty() && !l.starts_with('#')).take(20).collect();
    if lines.first().is_some_and(|l| yaml_line(l)) {
        return "yaml";
    }
    let d = crate::csv_tool::sniff(input);
    if first_line.contains(d as char) && lines.len() > 1 { "csv" } else { "yaml" }
}

type Parsed<'a> = std::result::Result<Json<'a>, TextOut>;

fn from_yaml(input: &str, losses: &mut Losses) -> Parsed<'static> {
    use serde::Deserialize;
    let mut docs = vec![];
    for doc in serde_norway::Deserializer::from_str(input) {
        let v = serde_norway::Value::deserialize(doc).map_err(|e| {
            let (line, column) = e.location().map_or((1, 1), |l| (l.line().max(1), l.column().max(1)));
            let message = e.to_string();
            let message = message.split(" at line ").next().unwrap_or(&message).to_owned();
            TextOut { diagnostics: vec![Diagnostic { line, column, message }], ..Default::default() }
        })?;
        docs.push(yaml_value(v, losses));
    }
    Ok(if docs.len() == 1 { docs.remove(0) } else { Json::Arr(docs) })
}

fn yaml_value(v: serde_norway::Value, losses: &mut Losses) -> Json<'static> {
    use serde_norway::Value as Y;
    match v {
        Y::Null => Json::Null,
        Y::Bool(b) => Json::Bool(b),
        Y::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() => float(f, losses),
            _ => Json::num(n),
        },
        Y::String(s) => Json::str(s),
        Y::Sequence(s) => Json::Arr(s.into_iter().map(|x| yaml_value(x, losses)).collect()),
        Y::Mapping(m) => {
            let mut out = Vec::with_capacity(m.len());
            for (k, x) in m {
                let key = match yaml_value(k, losses) {
                    Json::Str(s) => s,
                    other => {
                        losses.add("lossy_keys");
                        Str::Text(if other == Json::Null { "null".into() } else { other.plain_text() })
                    }
                };
                out.push((key, yaml_value(x, losses)));
            }
            Json::Obj(out)
        }
        Y::Tagged(t) => {
            losses.add("lossy_tags");
            yaml_value(t.value, losses)
        }
    }
}

fn float(f: f64, losses: &mut Losses) -> Json<'static> {
    if !f.is_finite() {
        losses.add("lossy_nan");
        return Json::Null;
    }
    // `{:?}` keeps the `.0` that tells 1.0 from 1.
    Json::num(format!("{f:?}"))
}

fn from_toml(input: &str, losses: &mut Losses) -> Parsed<'static> {
    match toml::from_str::<toml::Table>(input) {
        Ok(t) => Ok(toml_value(toml::Value::Table(t), losses)),
        Err(e) => Err(invalid_at(input, e.span().map_or(0, |s| s.start), e.message().trim())),
    }
}

fn toml_value(v: toml::Value, losses: &mut Losses) -> Json<'static> {
    use toml::Value as T;
    match v {
        T::String(s) => Json::str(s),
        T::Integer(i) => Json::num(i),
        T::Float(f) => float(f, losses),
        T::Boolean(b) => Json::Bool(b),
        T::Datetime(d) => {
            losses.add("lossy_dates");
            Json::str(d.to_string())
        }
        T::Array(a) => Json::Arr(a.into_iter().map(|x| toml_value(x, losses)).collect()),
        T::Table(t) => Json::Obj(t.into_iter().map(|(k, x)| (k.into(), toml_value(x, losses))).collect()),
    }
}

/// Numbers and booleans become typed unless that would lose something, as in `007` or `+55`.
fn infer_scalar(s: &str, infer: bool) -> Json<'static> {
    match s {
        "true" | "TRUE" | "True" if infer => Json::Bool(true),
        "false" | "FALSE" | "False" if infer => Json::Bool(false),
        n if infer && is_strict_number(n) => Json::num(n),
        s => Json::str(s),
    }
}

fn from_csv(input: &str, delimiter: Option<u8>, infer: bool) -> Parsed<'static> {
    let input = input.trim_start_matches('\u{feff}');
    let d = delimiter.unwrap_or_else(|| crate::csv_tool::sniff(input));
    let mut reader = csv::ReaderBuilder::new().delimiter(d).flexible(true).has_headers(true).from_reader(input.as_bytes());
    let bad = |e: csv::Error| {
        let line = e.position().map_or(1, |p| p.line() as usize);
        TextOut { diagnostics: vec![Diagnostic { line, column: 1, message: e.to_string() }], ..Default::default() }
    };
    let mut headers: Vec<String> = vec![];
    for h in reader.headers().map_err(bad)? {
        let base = if h.trim().is_empty() { format!("column_{}", headers.len() + 1) } else { h.trim().to_owned() };
        let mut name = base.clone();
        let mut n = 2;
        while headers.contains(&name) {
            name = format!("{base}_{n}");
            n += 1;
        }
        headers.push(name);
    }
    if headers.len() > MAX_COLUMNS {
        return Err(invalid_at(input, 0, format!("More than {MAX_COLUMNS} columns; check the delimiter")));
    }
    let mut rows = vec![];
    for record in reader.records() {
        let record = record.map_err(bad)?;
        let mut row = Vec::with_capacity(headers.len());
        for (i, cell) in record.iter().enumerate() {
            let key = headers.get(i).cloned().unwrap_or_else(|| format!("column_{}", i + 1));
            row.push((Str::Text(key), infer_scalar(cell, infer)));
        }
        rows.push(Json::Obj(row));
    }
    Ok(Json::Arr(rows))
}

fn from_xml(input: &str, infer: bool, losses: &mut Losses) -> Parsed<'static> {
    let nodes = xml::parse(input).map_err(|e| invalid_at(input, e.at, e.message))?;
    for n in &nodes {
        if matches!(n, xml::Node::Comment(_)) {
            losses.add("lossy_comments");
        }
    }
    let root = nodes.iter().find_map(|n| if let xml::Node::Element(e) = n { Some(e) } else { None });
    let Some(root) = root else { return Err(TextOut::default()) };
    Ok(Json::Obj(vec![(Str::Text(root.name.into()), element_value(root, infer, losses))]))
}

/// Attributes as `@name`, text beside them as `#text`, repeated children as a list.
fn element_value(e: &xml::Element, infer: bool, losses: &mut Losses) -> Json<'static> {
    let mut fields: Vec<(Str<'static>, Json<'static>)> = vec![];
    for (k, v) in &e.attrs {
        let v = xml::decode(v.get(1..v.len() - 1).unwrap_or_default());
        fields.push((Str::Text(format!("@{k}")), infer_scalar(&v, infer)));
    }
    let mut text = String::new();
    let mut index: HashMap<&str, usize> = HashMap::new();
    let mut listed: Vec<usize> = vec![];
    for c in &e.children {
        match c {
            xml::Node::Element(c) => {
                let v = element_value(c, infer, losses);
                match index.get(c.name) {
                    None => {
                        index.insert(c.name, fields.len());
                        fields.push((Str::Text(c.name.into()), v));
                    }
                    Some(i) => {
                        let slot = &mut fields[*i].1;
                        match slot {
                            Json::Arr(a) if listed.contains(i) => a.push(v),
                            _ => {
                                *slot = Json::Arr(vec![std::mem::replace(slot, Json::Null), v]);
                                listed.push(*i);
                            }
                        }
                    }
                }
            }
            xml::Node::Text(t) => text.push_str(&xml::decode(t)),
            xml::Node::CData(t) => text.push_str(t.strip_prefix("<![CDATA[").and_then(|t| t.strip_suffix("]]>")).unwrap_or(t)),
            xml::Node::Comment(_) => losses.add("lossy_comments"),
            xml::Node::Markup(_) => losses.add("lossy_instructions"),
        }
    }
    if fields.is_empty() {
        return if text.is_empty() { Json::Null } else { infer_scalar(&text, infer) };
    }
    if !text.trim().is_empty() {
        if e.children.iter().any(|c| matches!(c, xml::Node::Element(_))) {
            losses.add("lossy_mixed");
        }
        fields.push((Str::Text("#text".into()), infer_scalar(text.trim(), infer)));
    }
    Json::Obj(fields)
}

fn to_yaml(v: &Json) -> String {
    let mut out = String::new();
    yaml(v, 0, false, &mut out);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Writes `v` as the rest of the current line and the lines below it.
fn yaml(v: &Json, depth: usize, in_list: bool, out: &mut String) {
    let pad = |out: &mut String| (0..depth).for_each(|_| out.push_str("  "));
    match v {
        Json::Arr(a) if !a.is_empty() => {
            for (i, x) in a.iter().enumerate() {
                if i > 0 || !in_list {
                    pad(out);
                }
                out.push_str("- ");
                yaml(x, depth + 1, true, out);
                end_line(out);
            }
        }
        Json::Obj(o) if !o.is_empty() => {
            for (i, (k, x)) in o.iter().enumerate() {
                if i > 0 || !in_list {
                    pad(out);
                }
                yaml_text(&k.text(), 0, false, out);
                out.push(':');
                match x {
                    Json::Obj(c) if !c.is_empty() => {
                        out.push('\n');
                        yaml(x, depth + 1, false, out);
                    }
                    Json::Arr(c) if !c.is_empty() => {
                        out.push('\n');
                        yaml(x, depth + 1, false, out);
                    }
                    _ => {
                        out.push(' ');
                        yaml(x, depth + 1, false, out);
                    }
                }
                end_line(out);
            }
        }
        Json::Str(s) => yaml_text(&s.text(), depth, true, out),
        _ => out.push_str(&v.compact()),
    }
}

fn end_line(out: &mut String) {
    if !out.ends_with('\n') {
        out.push('\n');
    }
}

fn yaml_text(s: &str, depth: usize, block: bool, out: &mut String) {
    let plain_char = |c: char| c.is_alphanumeric() || " _-./@+()%$,;=~^".contains(c);
    let reserved = ["true", "false", "yes", "no", "on", "off", "null", "y", "n", "nan", "inf"];
    let plain = s.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_' || c == '/' || c == '$')
        && !s.ends_with(' ')
        && s.chars().all(plain_char)
        && !reserved.contains(&s.to_ascii_lowercase().as_str());
    if plain {
        return out.push_str(s);
    }
    let printable = |c: char| !c.is_control() && !matches!(c, '\u{feff}' | '\u{85}' | '\u{2028}' | '\u{2029}');
    if block && depth > 0 && s.trim_end_matches('\n').contains('\n') && !s.starts_with([' ', '\n']) {
        let lines_ok =
            s.split('\n').all(|l| l.chars().all(|c| printable(c) || c == '\t') && !(l.trim().is_empty() && !l.is_empty()));
        if lines_ok {
            out.push_str(match s.len() - s.trim_end_matches('\n').len() {
                0 => "|-",
                1 => "|",
                _ => "|+",
            });
            for l in s.strip_suffix('\n').unwrap_or(s).split('\n') {
                out.push('\n');
                if !l.is_empty() {
                    (0..depth).for_each(|_| out.push_str("  "));
                    out.push_str(l);
                }
            }
            out.push('\n');
            return;
        }
    }
    if s.chars().all(printable) {
        write_string(s, out);
    } else {
        // Double-quoted YAML shares JSON's escapes.
        let mut quoted = String::new();
        write_string(s, &mut quoted);
        for c in quoted.chars() {
            if printable(c) { out.push(c) } else { out.push_str(&format!("\\u{:04x}", c as u32)) }
        }
    }
}

fn to_toml(v: &Json, losses: &mut Losses) -> Result<String> {
    let table = match toml_from(v, losses) {
        Some(toml::Value::Table(t)) => t,
        other => {
            // TOML documents are tables, so anything else needs a name.
            losses.add("lossy_wrapped");
            let mut t = toml::Table::new();
            t.insert("items".into(), other.unwrap_or(toml::Value::Array(vec![])));
            t
        }
    };
    toml::to_string_pretty(&table).map_err(Error::internal)
}

fn toml_from(v: &Json, losses: &mut Losses) -> Option<toml::Value> {
    use toml::Value as T;
    Some(match v {
        Json::Null => {
            losses.add("lossy_nulls");
            return None;
        }
        Json::Bool(b) => T::Boolean(*b),
        Json::Num(n) if n.contains(['.', 'e', 'E']) => T::Float(n.parse().unwrap_or(0.0)),
        Json::Num(n) => match n.parse() {
            Ok(i) => T::Integer(i),
            Err(_) => {
                losses.add("lossy_big_numbers");
                T::String(n.to_string())
            }
        },
        Json::Str(s) => T::String(s.text().into_owned()),
        Json::Arr(a) => T::Array(a.iter().filter_map(|x| toml_from(x, losses)).collect()),
        Json::Obj(o) => T::Table(o.iter().filter_map(|(k, x)| Some((k.text().into_owned(), toml_from(x, losses)?))).collect()),
    })
}

fn to_csv(v: &Json, delimiter: u8, losses: &mut Losses) -> Result<String> {
    let is_table = |v: &Json| matches!(v, Json::Arr(a) if !a.is_empty() && a.iter().all(|x| matches!(x, Json::Obj(_))));
    let rows: Vec<&Json> = match v {
        Json::Arr(a) => a.iter().collect(),
        // `{"users": [...]}` is a table with a wrapper around it.
        Json::Obj(o) if o.len() == 1 && is_table(&o[0].1) => match &o[0].1 {
            Json::Arr(a) => a.iter().collect(),
            _ => vec![],
        },
        other => vec![other],
    };
    let mut headers: Vec<String> = vec![];
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut table: Vec<Vec<(usize, String)>> = Vec::with_capacity(rows.len());
    for row in rows {
        let mut cells = vec![];
        flatten(row, "", &mut cells, losses);
        let mut out = Vec::with_capacity(cells.len());
        for (k, cell) in cells {
            let i = *index.entry(k).or_insert_with_key(|k| {
                headers.push(k.clone());
                headers.len() - 1
            });
            out.push((i, cell));
        }
        if headers.len() > MAX_COLUMNS {
            return Err(too_large("the table"));
        }
        table.push(out);
    }
    if headers.len().saturating_mul(table.len()) > MAX_CELLS {
        return Err(too_large("the table"));
    }
    let mut w = csv::WriterBuilder::new().delimiter(delimiter).from_writer(vec![]);
    w.write_record(&headers).map_err(Error::internal)?;
    for row in table {
        let mut line = vec![String::new(); headers.len()];
        for (i, cell) in row {
            line[i] = cell;
        }
        w.write_record(&line).map_err(Error::internal)?;
    }
    String::from_utf8(w.into_inner().map_err(Error::internal)?).map_err(Error::internal)
}

fn flatten(v: &Json, path: &str, out: &mut Vec<(String, String)>, losses: &mut Losses) {
    let join = |k: &str| if path.is_empty() { k.to_owned() } else { format!("{path}.{k}") };
    match v {
        Json::Obj(o) if !o.is_empty() => o.iter().for_each(|(k, x)| flatten(x, &join(&k.text()), out, losses)),
        Json::Arr(a) if !a.is_empty() && a.len() <= MAX_SPREAD => {
            a.iter().enumerate().for_each(|(i, x)| flatten(x, &join(&i.to_string()), out, losses));
        }
        _ => {
            match v {
                Json::Null => losses.add("lossy_empty"),
                Json::Arr(_) | Json::Obj(_) => losses.add("lossy_json_cells"),
                _ => {}
            }
            out.push((if path.is_empty() { "value".into() } else { path.into() }, v.plain_text()));
        }
    }
}

fn to_xml(v: &Json, root: &str, indent: &str, losses: &mut Losses) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    match v {
        Json::Obj(o) if o.len() == 1 && !matches!(o[0].1, Json::Arr(_)) && xml::is_name(&o[0].0.text()) => {
            xml_element(&o[0].0.text(), &o[0].1, indent, 0, &mut out, losses);
        }
        _ => xml_element(&xml_name(root, losses), v, indent, 0, &mut out, losses),
    }
    out
}

fn xml_name(raw: &str, losses: &mut Losses) -> String {
    if xml::is_name(raw) && !raw.contains(':') || raw.split(':').count() == 2 && raw.split(':').all(xml::is_name) {
        return raw.into();
    }
    losses.add("lossy_names");
    let clean: String = raw.chars().map(|c| if xml::is_name(&format!("a{c}")) && c != ':' { c } else { '_' }).collect();
    if xml::is_name(&clean) { clean } else { format!("_{clean}") }
}

fn xml_element(name: &str, v: &Json, indent: &str, depth: usize, out: &mut String, losses: &mut Losses) {
    let pad = |out: &mut String, d: usize| (0..d).for_each(|_| out.push_str(indent));
    pad(out, depth);
    out.push('<');
    out.push_str(name);
    let close = |out: &mut String| {
        out.push_str("</");
        out.push_str(name);
        out.push_str(">\n");
    };
    let mut text = None;
    let mut children: Vec<(String, &Json)> = vec![];
    match v {
        Json::Obj(o) => {
            for (k, x) in o {
                let k = k.text();
                match k.strip_prefix('@') {
                    Some(attr) if x.is_scalar() && xml::is_name(attr) => {
                        out.push_str(&format!(" {attr}=\"{}\"", xml::escape(&x.plain_text(), true)));
                    }
                    _ if k == "#text" && x.is_scalar() => text = Some(x.plain_text()),
                    _ => match x {
                        Json::Arr(items) if !items.is_empty() => {
                            let name = xml_name(&k, losses);
                            children.extend(items.iter().map(|i| (name.clone(), i)));
                        }
                        _ => children.push((xml_name(&k, losses), x)),
                    },
                }
            }
        }
        Json::Arr(a) => children.extend(a.iter().map(|x| ("item".to_owned(), x))),
        Json::Null => {}
        _ => text = Some(v.plain_text()),
    }
    if children.is_empty() && text.as_deref().unwrap_or("").is_empty() {
        return out.push_str("/>\n");
    }
    out.push('>');
    if let Some(t) = &text {
        out.push_str(&xml::escape(t, false));
    }
    if !children.is_empty() {
        out.push('\n');
        for (n, x) in children {
            if depth < MAX_DEPTH {
                xml_element(&n, x, indent, depth + 1, out, losses);
            }
        }
        pad(out, depth);
    }
    close(out);
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run};
    use serde_json::{Value, json};
    use xnz_core::TextOut;

    fn conv(src: &str, from: &str, to: &str) -> TextOut {
        run("dev.data", src, json!({"from": from, "to": to}))
    }

    const TRICKY: &str = r##"{
  "plain": "abc def",
  "tricky": ["true", "no", "1.0", "", " x ", "a: b", "- a", "#c", "x #y", "é😀", "multi\nline\n", "a\n\n b\n\n", "tab\there", "null", "~", "0x1F", "2024-01-01", "\u0001", "'q'", "{a}", "*x", "end:", "a\r\nb", "line\n  \nblank"],
  "nested": {"list": [[1, 2], [], {}, {"a": {"b": null}}, [{"x": 1, "y": [true]}]], "empty": {}},
  "": 1,
  "k: 1": -1.5e10,
  "big": 12345678901234567890
}"##;

    #[test]
    fn yaml_round_trips_every_awkward_text() {
        let y = conv(TRICKY, "json", "yaml").text;
        let theirs: Value = serde_norway::from_str(&y).unwrap_or_else(|e| panic!("{e}\n{y}"));
        let ours: Value = serde_json::from_str(TRICKY).unwrap();
        assert_eq!(theirs, ours, "{y}");
        let back: Value = serde_json::from_str(&conv(&y, "yaml", "json").text).unwrap();
        assert_eq!(back, ours);
    }

    #[test]
    fn yaml_is_readable() {
        let y = conv(r#"{"a":[{"b":1,"c":"x"},{"b":2}],"d":{"e":["f"]}}"#, "auto", "yaml").text;
        assert_eq!(y, "a:\n  - b: 1\n    c: x\n  - b: 2\nd:\n  e:\n    - f\n");
    }

    #[test]
    fn toml_reports_what_it_drops() {
        let out = conv(r#"{"a":1,"t":{"x":[1.10,2.5]},"n":null,"big":99999999999999999999,"z":"q"}"#, "json", "toml");
        let t: toml::Table = toml::from_str(&out.text).unwrap();
        assert_eq!(t["t"]["x"][0].as_float(), Some(1.1));
        assert_eq!(t["big"].as_str(), Some("99999999999999999999"));
        assert_eq!((fact(&out, "lossy_nulls"), fact(&out, "lossy_big_numbers")), ("1", "1"));
        let list = conv("[1,2]", "json", "toml");
        assert_eq!(fact(&list, "lossy_wrapped"), "1");
        let back = conv("[server]\nport = 80\nat = 2024-01-02T03:04:05Z\n", "auto", "json");
        assert_eq!(fact(&back, "detected"), "TOML");
        assert_eq!(
            serde_json::from_str::<Value>(&back.text).unwrap(),
            json!({"server": {"port": 80, "at": "2024-01-02T03:04:05Z"}})
        );
    }

    #[test]
    fn csv_both_ways() {
        let src = "id;nome;zip;obs\n1;\"Ana; Maria\";01234;\n2;José;5;\"a\"\"b\"\n";
        let out = conv(src, "auto", "json");
        assert_eq!((fact(&out, "detected"), fact(&out, "records")), ("CSV", "2"));
        let v: Value = serde_json::from_str(&out.text).unwrap();
        assert_eq!(v[0], json!({"id": 1, "nome": "Ana; Maria", "zip": "01234", "obs": ""}));
        let nested = r#"{"users":[{"id":1,"addr":{"city":"São Paulo","geo":[1,2]}},{"id":2,"tags":[],"x":null}]}"#;
        let out = conv(nested, "json", "csv");
        assert_eq!(out.text, "id,addr.city,addr.geo.0,addr.geo.1,tags,x\n1,São Paulo,1,2,,\n2,,,,[],\n");
        assert_eq!((fact(&out, "lossy_json_cells"), fact(&out, "lossy_empty")), ("1", "1"));
        let dup = conv("a,a,\n1,2,3,4\n", "csv", "json");
        assert_eq!(serde_json::from_str::<Value>(&dup.text).unwrap(), json!([{"a": 1, "a_2": 2, "column_3": 3, "column_4": 4}]));
    }

    #[test]
    fn xml_both_ways() {
        let src = "<order id=\"7\"><!-- c --><item>a</item><item>b</item><total cur=\"BRL\">1.10</total><note/></order>";
        let out = conv(src, "auto", "json");
        assert_eq!(fact(&out, "lossy_comments"), "1");
        assert!(out.text.contains("\"#text\": 1.10"), "{}", out.text);
        let v: Value = serde_json::from_str(&out.text).unwrap();
        assert_eq!(v["order"]["item"], json!(["a", "b"]));
        let back = conv(&out.text, "json", "xml");
        assert_eq!(
            back.text,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<order id=\"7\">\n  <item>a</item>\n  <item>b</item>\n  <total cur=\"BRL\">1.10</total>\n  <note/>\n</order>\n"
        );
        let odd = conv(r#"{"a b":"<&>","1x":[1,2]}"#, "json", "xml");
        assert!(odd.text.contains("<a_b>&lt;&amp;&gt;</a_b>") && odd.text.contains("<_1x>1</_1x>"), "{}", odd.text);
        assert!(crate::xml::parse(&odd.text).is_ok());
        assert_eq!(fact(&odd, "lossy_names"), "2");
    }

    #[test]
    fn detects_formats() {
        for (src, want) in [
            ("{\"a\":1}", "json"),
            ("[1]", "json"),
            ("[a]\nb = 1", "toml"),
            ("a = 1", "toml"),
            ("a: 1\nb: 2", "yaml"),
            ("- a\n- b", "yaml"),
            ("a,b\n1,2", "csv"),
            ("nome\tidade\nAna\t3", "csv"),
            ("  <a/>", "xml"),
        ] {
            assert_eq!(super::detect(src), want, "{src}");
        }
    }

    #[test]
    fn mistakes_are_diagnostics() {
        for (src, from) in [("{\"a\":", "json"), ("a: [1", "yaml"), ("a = ", "toml"), ("<a>", "xml"), ("a: b: c", "yaml")] {
            let out = conv(src, from, "json");
            assert!(out.text.is_empty() && out.diagnostics.len() == 1, "{src}: {out:?}");
        }
        let bomb = "a: &a [x,x,x,x,x,x,x,x,x]\nb: &b [*a,*a,*a,*a,*a,*a,*a,*a,*a]\nc: &c [*b,*b,*b,*b,*b,*b,*b,*b,*b]\nd: &d [*c,*c,*c,*c,*c,*c,*c,*c,*c]\ne: &e [*d,*d,*d,*d,*d,*d,*d,*d,*d]\nf: &f [*e,*e,*e,*e,*e,*e,*e,*e,*e]\ng: &g [*f,*f,*f,*f,*f,*f,*f,*f,*f]\nh: &h [*g,*g,*g,*g,*g,*g,*g,*g,*g]\ni: [*h,*h,*h,*h,*h,*h,*h,*h,*h]\n";
        assert_eq!(conv(bomb, "yaml", "json").diagnostics.len(), 1);
        assert_eq!(conv(&"[".repeat(5000), "yaml", "json").diagnostics.len(), 1);
    }

    #[test]
    fn multiple_yaml_documents_become_a_list() {
        assert_eq!(conv("a: 1\n---\nb: 2\n", "yaml", "json").text.replace(char::is_whitespace, ""), r#"[{"a":1},{"b":2}]"#);
    }
}
