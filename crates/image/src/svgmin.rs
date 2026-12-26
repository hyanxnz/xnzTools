//! Makes SVG files smaller without changing the drawing: drops editor leftovers and shortens numbers. Every
//! result is rendered and compared with the original before it is delivered.

use crate::svg::{looks_same, parse, proof, read_text};
use roxmltree::{Document, Node, NodeType, ParsingOptions};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;
use svgtypes::{NumberListParser, PathParser, PathSegment, TransformListParser, TransformListToken as T};
use xnz_core::*;

const SVG: &str = "http://www.w3.org/2000/svg";
const XLINK: &str = "http://www.w3.org/1999/xlink";
const XML: &str = "http://www.w3.org/XML/1998/namespace";
const NODES: u32 = 2_000_000;

/// Private data of drawing programs. Prefixes, because they carry version numbers.
const EDITORS: &[&str] = &[
    "http://www.inkscape.org/",
    "http://inkscape.sourceforge.net/",
    "http://sodipodi.sourceforge.net/",
    "http://www.bohemiancoding.com/sketch",
    "http://ns.adobe.com/",
    "http://www.w3.org/1999/02/22-rdf-syntax-ns",
    "http://creativecommons.org/ns",
    "http://web.resource.org/cc/",
    "http://purl.org/dc/",
    "http://www.figma.com/",
    "https://www.figma.com/",
    "http://vectornator.io",
    "http://www.serif.com/",
    "https://boxy-svg.com",
    "http://krita.org/",
    "http://www.corel.com/",
    "http://schemas.microsoft.com/visio",
    "http://www.openswatchbook.org/",
];

const LENGTHS: &[&str] = &[
    "x",
    "y",
    "width",
    "height",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "x1",
    "y1",
    "x2",
    "y2",
    "fx",
    "fy",
    "dx",
    "dy",
    "stroke-width",
    "stroke-miterlimit",
    "stroke-dashoffset",
    "font-size",
    "letter-spacing",
    "opacity",
    "fill-opacity",
    "stroke-opacity",
    "stop-opacity",
    "flood-opacity",
    "offset",
    "stdDeviation",
    "refX",
    "refY",
    "markerWidth",
    "markerHeight",
];

const COLORS: &[&str] = &["fill", "stroke", "stop-color", "flood-color", "lighting-color", "color"];

pub fn register(r: &mut Registry) {
    r.each(
        ToolSpec::each("svg.optimize", Category::Design, &[FileKind::Svg], Produces::Kind(FileKind::Svg))
            .suffix("-optimized")
            .live_preview()
            .params(vec![Param::int("precision", 0, 8, 3).advanced()]),
        optimize_tool,
    );
}

fn optimize_tool(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let text = read_text(input)?;
    let dir = input.parent();
    let before = proof(&parse(&text, dir)?)?;
    ctx.step(1, 4)?;
    let precision = p.int("precision") as u8;
    let mut best: Option<String> = None;
    // From the requested rounding to none at all, until the drawing comes out the same.
    for (i, digits) in [Some(precision), Some(precision.max(3) + 3), None].into_iter().enumerate() {
        let small = minify(&text, digits)?;
        ctx.step(i + 2, 5)?;
        let same = parse(&small, dir).and_then(|t| proof(&t)).is_ok_and(|after| looks_same(&before, &after));
        if same {
            best = Some(small);
            break;
        }
    }
    let out = ctx.output("svg");
    match best.filter(|b| b.len() < text.len()) {
        Some(b) => {
            std::fs::write(&out, b)?;
            Ok(Outcome::file(out))
        }
        None => {
            std::fs::write(&out, text)?;
            Ok(Outcome::file(out).with_note(Note::new("already_optimal")))
        }
    }
}

/// `digits` is the number of decimals to keep; `None` leaves every number as written.
pub fn minify(text: &str, digits: Option<u8>) -> Result<String> {
    let options = ParsingOptions { allow_dtd: true, nodes_limit: NODES, ..Default::default() };
    let doc = Document::parse_with_options(text, options).map_err(Error::corrupt)?;
    let root = doc.root_element();
    let digits = digits.map(|d| d + extra_digits(&root));
    let prefixes = attribute_prefixes(&doc);
    let mut out = String::with_capacity(text.len());

    // An explicit stack instead of recursion: nesting depth comes from the file.
    enum Step<'a, 'i> {
        Open(Node<'a, 'i>, &'a str, bool),
        Close(&'a str),
    }
    let mut todo = vec![Step::Open(root, "", false)];
    while let Some(step) = todo.pop() {
        let (node, outer_ns, keep_space) = match step {
            Step::Close(name) => {
                let _ = write!(out, "</{name}>");
                continue;
            }
            Step::Open(n, ns, s) => (n, ns, s),
        };
        match node.node_type() {
            NodeType::Text => {
                write_text(&mut out, &node, keep_space);
                continue;
            }
            NodeType::Element if !dropped(&node) => {}
            _ => continue,
        }
        let name = node.tag_name().name();
        let ns = node.tag_name().namespace().unwrap_or("");
        let _ = write!(out, "<{name}");
        if ns != outer_ns {
            let _ = write!(out, r#" xmlns="{}""#, attr_escape(ns));
        }
        if node == root {
            for (uri, prefix) in &prefixes {
                let _ = write!(out, r#" xmlns:{prefix}="{}""#, attr_escape(uri));
            }
        }
        for a in node.attributes() {
            write_attribute(&mut out, ns == SVG, a.namespace(), a.name(), a.value(), &prefixes, digits);
        }
        let keep_space = match node.attribute((XML, "space")) {
            Some(v) => v == "preserve",
            None => {
                keep_space || ns != SVG || matches!(name, "text" | "tspan" | "textPath" | "title" | "desc" | "style" | "script")
            }
        };
        let children: Vec<_> = node.children().filter(|c| c.is_text() || (c.is_element() && !dropped(c))).collect();
        let blank = |c: &Node| !keep_space && c.is_text() && c.text().unwrap_or("").trim().is_empty();
        if children.iter().all(blank) {
            out.push_str("/>");
            continue;
        }
        out.push('>');
        todo.push(Step::Close(name));
        todo.extend(children.into_iter().rev().filter(|c| !blank(c)).map(|c| Step::Open(c, ns, keep_space)));
    }
    Ok(out)
}

fn is_editor(ns: Option<&str>) -> bool {
    ns.is_some_and(|n| EDITORS.iter().any(|e| n.starts_with(e)))
}

fn dropped(n: &Node) -> bool {
    let tag = n.tag_name();
    is_editor(tag.namespace())
        || (tag.namespace() == Some(SVG)
            && (tag.name() == "metadata"
                || (tag.name() == "defs" && !n.children().any(|c| c.is_element()) && n.attributes().len() == 0)))
}

/// Tiny coordinate systems need more decimals for the same visual accuracy.
fn extra_digits(root: &Node) -> u8 {
    let side = root.attribute("viewBox").and_then(|v| {
        let n: Vec<f64> = NumberListParser::from(v).flatten().collect();
        Some(n.get(2)?.max(*n.get(3)?))
    });
    match side {
        Some(s) if s <= 1.5 => 3,
        Some(s) if s <= 10.0 => 2,
        Some(s) if s <= 32.0 => 1,
        _ => 0,
    }
}

/// Namespaces needed by attributes, which cannot use the default one, with a prefix for each.
fn attribute_prefixes(doc: &Document) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for n in doc.descendants().filter(|n| n.is_element() && !dropped(n)) {
        for uri in n.attributes().filter_map(|a| a.namespace()) {
            if uri == XML || is_editor(Some(uri)) || out.contains_key(uri) {
                continue;
            }
            let wanted = if uri == XLINK { Some("xlink") } else { n.lookup_prefix(uri) };
            let free = wanted.filter(|p| !out.values().any(|v| v == p)).map(str::to_string);
            let prefix = free.unwrap_or_else(|| format!("ns{}", out.len()));
            out.insert(uri.into(), prefix);
        }
    }
    out
}

fn write_attribute(
    out: &mut String,
    svg: bool,
    ns: Option<&str>,
    name: &str,
    value: &str,
    prefixes: &BTreeMap<String, String>,
    digits: Option<u8>,
) {
    let full = match ns {
        Some(XML) => format!("xml:{name}"),
        Some(uri) => match prefixes.get(uri) {
            Some(p) => format!("{p}:{name}"),
            None => return,
        },
        None => name.to_string(),
    };
    if svg && ns.is_none() && matches!(name, "version" | "baseProfile" | "enable-background") {
        return;
    }
    let value = if svg && ns.is_none() { shorten(name, value, digits) } else { value.to_string() };
    let _ = write!(out, r#" {full}="{}""#, attr_escape(&value));
}

fn shorten(name: &str, value: &str, digits: Option<u8>) -> String {
    if name == "style" {
        return style(value);
    }
    if COLORS.contains(&name) {
        return color(value.trim());
    }
    let Some(d) = digits else { return value.to_string() };
    let short = match name {
        "d" => path(value, d),
        "points" => numbers(value, d),
        "transform" | "gradientTransform" | "patternTransform" => transform(value, d),
        n if LENGTHS.contains(&n) => length(value, d),
        _ => None,
    };
    short.filter(|s| s.len() < value.len()).unwrap_or_else(|| value.to_string())
}

fn attr_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\t' => out.push_str("&#9;"),
            '\r' => out.push_str("&#13;"),
            c => out.push(c),
        }
    }
    out
}

fn write_text(out: &mut String, node: &Node, keep_space: bool) {
    let text = node.text().unwrap_or("");
    let style = node.parent().is_some_and(|p| p.tag_name().name() == "style");
    let text = if style {
        css(text)
    } else if keep_space {
        text.to_string()
    } else {
        text.trim().to_string()
    };
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            // `]]>` is the only place where this one matters.
            '>' if out.ends_with("]]") => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
}

/// Drops comments and indentation. Leaves alone anything with quotes, where spaces may be content.
fn css(s: &str) -> String {
    if s.contains(['"', '\'']) {
        return s.trim().into();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find("/*") {
        out.push_str(&rest[..at]);
        rest = rest[at + 2..].find("*/").map_or("", |end| &rest[at + 2 + end + 2..]);
    }
    out.push_str(rest);
    out.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// Splits declarations outside quotes and parentheses, drops editor-only ones and the padding.
fn style(s: &str) -> String {
    let (mut parts, mut start, mut depth, mut quote) = (vec![], 0, 0i32, None);
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth -= 1,
            (None, ';') if depth <= 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    let clean = parts.into_iter().filter_map(|p| {
        let (key, value) = p.split_once(':')?;
        let (key, value) = (key.trim(), value.trim());
        if key.starts_with("-inkscape") || value.is_empty() {
            return None;
        }
        Some(format!("{key}:{}", if COLORS.contains(&key) { color(value) } else { value.into() }))
    });
    clean.collect::<Vec<_>>().join(";")
}

fn color(s: &str) -> String {
    let b = s.as_bytes();
    let pairs = b.len() == 7
        && b[0] == b'#'
        && b[1..].iter().all(u8::is_ascii_hexdigit)
        && b[1..].chunks(2).all(|c| c[0].eq_ignore_ascii_case(&c[1]));
    if pairs { ["#", &s[1..2], &s[3..4], &s[5..6]].concat() } else { s.into() }
}

fn round(v: f64, digits: u8) -> f64 {
    let k = 10f64.powi(i32::from(digits));
    let r = (v * k).round() / k;
    if r.is_finite() { r } else { v }
}

fn number(v: f64) -> String {
    // Adding zero turns -0 into 0.
    let s = format!("{}", v + 0.0);
    match s.strip_prefix("-0.") {
        Some(rest) => format!("-.{rest}"),
        None => s.strip_prefix("0.").map_or(s.clone(), |rest| format!(".{rest}")),
    }
}

/// Appends a number with the least separation that still parses as two.
fn push(out: &mut String, v: f64) {
    let s = number(v);
    let after_number = out.ends_with(|c: char| c.is_ascii_digit() || c == '.');
    if after_number && !s.starts_with('-') {
        out.push(' ');
    }
    out.push_str(&s);
}

fn numbers(s: &str, digits: u8) -> Option<String> {
    let mut out = String::new();
    for v in NumberListParser::from(s) {
        push(&mut out, round(v.ok()?, digits));
    }
    (!out.is_empty()).then_some(out)
}

fn length(s: &str, digits: u8) -> Option<String> {
    let s = s.trim();
    let split = s.find(|c: char| c.is_ascii_alphabetic() && c != 'e' && c != 'E' || c == '%').unwrap_or(s.len());
    let (v, unit) = (s[..split].parse::<f64>().ok()?, &s[split..]);
    let short = round(v, digits.max(3));
    // Rounding something tiny to nothing would switch it off.
    if short == 0.0 && v != 0.0 {
        return None;
    }
    unit.chars().all(|c| c.is_ascii_alphabetic() || c == '%').then(|| number(short) + unit)
}

fn transform(s: &str, digits: u8) -> Option<String> {
    let fine = digits + 3;
    let mut out = String::new();
    let mut call = |name: &str, args: &[(f64, u8)]| {
        let _ = write!(out, "{name}(");
        args.iter().for_each(|(v, d)| push(&mut out, round(*v, *d)));
        out.push(')');
    };
    for t in TransformListParser::from(s) {
        match t.ok()? {
            T::Matrix { a, b, c, d, e, f } => {
                call("matrix", &[(a, fine), (b, fine), (c, fine), (d, fine), (e, digits), (f, digits)]);
            }
            T::Translate { tx, ty: 0.0 } => call("translate", &[(tx, digits)]),
            T::Translate { tx, ty } => call("translate", &[(tx, digits), (ty, digits)]),
            T::Scale { sx, sy } if sx == sy => call("scale", &[(sx, fine)]),
            T::Scale { sx, sy } => call("scale", &[(sx, fine), (sy, fine)]),
            T::Rotate { angle } => call("rotate", &[(angle, fine)]),
            T::SkewX { angle } => call("skewX", &[(angle, fine)]),
            T::SkewY { angle } => call("skewY", &[(angle, fine)]),
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Coordinates a segment has; horizontal and vertical lines lack one.
type Point = (Option<f64>, Option<f64>);

/// Rewrites path data with rounded numbers, choosing absolute or relative form per segment, whichever is
/// shorter. Relative steps are measured from the rounded pen position, so rounding errors never add up.
fn path(s: &str, digits: u8) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let (mut pen, mut start) = ((0.0f64, 0.0f64), (0.0, 0.0));
    let (mut drawn, mut drawn_start) = ((0.0f64, 0.0f64), (0.0, 0.0));
    let mut last = ' ';
    for seg in PathParser::from(s) {
        let seg = seg.ok()?;
        let base = if seg.is_abs() { (0.0, 0.0) } else { pen };
        // Letter, fixed leading arguments (arc radii and flags), then points as absolute (x, y).
        let mut lead: Vec<f64> = vec![];
        let (letter, points): (char, Vec<Point>) = match seg {
            PathSegment::ClosePath { .. } => {
                if last != 'z' {
                    out.push('z');
                }
                (pen, drawn, last) = (start, drawn_start, 'z');
                continue;
            }
            PathSegment::MoveTo { x, y, .. } => ('m', vec![(Some(x), Some(y))]),
            PathSegment::LineTo { x, y, .. } => ('l', vec![(Some(x), Some(y))]),
            PathSegment::HorizontalLineTo { x, .. } => ('h', vec![(Some(x), None)]),
            PathSegment::VerticalLineTo { y, .. } => ('v', vec![(None, Some(y))]),
            PathSegment::CurveTo { x1, y1, x2, y2, x, y, .. } => {
                ('c', vec![(Some(x1), Some(y1)), (Some(x2), Some(y2)), (Some(x), Some(y))])
            }
            PathSegment::SmoothCurveTo { x2, y2, x, y, .. } => ('s', vec![(Some(x2), Some(y2)), (Some(x), Some(y))]),
            PathSegment::Quadratic { x1, y1, x, y, .. } => ('q', vec![(Some(x1), Some(y1)), (Some(x), Some(y))]),
            PathSegment::SmoothQuadratic { x, y, .. } => ('t', vec![(Some(x), Some(y))]),
            PathSegment::EllipticalArc { rx, ry, x_axis_rotation, large_arc, sweep, x, y, .. } => {
                let flag = |b| if b { 1.0 } else { 0.0 };
                lead = vec![round(rx, digits), round(ry, digits), round(x_axis_rotation, digits), flag(large_arc), flag(sweep)];
                ('a', vec![(Some(x), Some(y))])
            }
        };
        let form = |relative: bool| -> (String, (f64, f64)) {
            let from = if relative { drawn } else { (0.0, 0.0) };
            let letter = if relative { letter } else { letter.to_ascii_uppercase() };
            let mut text = String::new();
            // A repeated letter may be left out, except after a move, where it would mean "line".
            if letter != last || letter.eq_ignore_ascii_case(&'m') {
                text.push(letter);
            } else {
                text.push(' ');
            }
            lead.iter().for_each(|v| push(&mut text, *v));
            let mut end = drawn;
            for (x, y) in &points {
                if let Some(x) = x {
                    let v = round(x + base.0 - from.0, digits);
                    push(&mut text, v);
                    end.0 = round(from.0 + v, digits);
                }
                if let Some(y) = y {
                    let v = round(y + base.1 - from.1, digits);
                    push(&mut text, v);
                    end.1 = round(from.1 + v, digits);
                }
            }
            if let Some(rest) = text.strip_prefix(" -") {
                text = format!("-{rest}");
            }
            (text, end)
        };
        let (abs, rel) = (form(false), form(true));
        let (relative, (text, end)) = if rel.0.len() < abs.0.len() { (true, rel) } else { (false, abs) };
        out.push_str(&text);
        last = if relative { letter } else { letter.to_ascii_uppercase() };
        let &(x, y) = points.last()?;
        pen = (x.map_or(pen.0, |v| v + base.0), y.map_or(pen.1, |v| v + base.1));
        drawn = end;
        if letter == 'm' {
            (start, drawn_start) = (pen, drawn);
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_keep_their_geometry() {
        let ends = |d: &str| {
            let mut pen = (0.0, 0.0);
            let mut out = vec![];
            for s in PathParser::from(d) {
                let s = s.unwrap();
                let b = if s.is_abs() { (0.0, 0.0) } else { pen };
                match s {
                    PathSegment::HorizontalLineTo { x, .. } => pen.0 = b.0 + x,
                    PathSegment::VerticalLineTo { y, .. } => pen.1 = b.1 + y,
                    PathSegment::ClosePath { .. } => {}
                    PathSegment::MoveTo { x, y, .. }
                    | PathSegment::LineTo { x, y, .. }
                    | PathSegment::CurveTo { x, y, .. }
                    | PathSegment::SmoothCurveTo { x, y, .. }
                    | PathSegment::Quadratic { x, y, .. }
                    | PathSegment::SmoothQuadratic { x, y, .. }
                    | PathSegment::EllipticalArc { x, y, .. } => pen = (b.0 + x, b.1 + y),
                }
                out.push(pen);
            }
            out
        };
        // Three hundred thirds: naive rounding of each step would end 0.1 off.
        let long = format!("M10.00001 10.00001{}", "l0.33333 -0.33333".repeat(300));
        for d in [
            long.as_str(),
            "m1.5-2.25 3 4h-1.0004v0.50049c1 2 3 4 5 6s1 1 2 2q1 1 2 0t3 3a25.12345 25 30 0110 10.5M0 0L1e1 -1E-1 5 5",
            "M0,0 L10,0 L10,10 Z M20,20 l1,1",
        ] {
            let short = path(d, 3).unwrap();
            assert!(short.len() < d.len(), "{short}");
            let (a, b) = (ends(d), ends(&short));
            assert_eq!(a.len(), b.len(), "{d} -> {short}");
            for (p, q) in a.iter().zip(&b) {
                assert!((p.0 - q.0).abs() < 0.0011 && (p.1 - q.1).abs() < 0.0011, "{p:?} {q:?} in {short}");
            }
        }
        assert_eq!(path("M0 0 oops", 3), None);
    }

    #[test]
    fn shortens_values() {
        assert_eq!(number(-0.5), "-.5");
        assert_eq!(number(-0.0), "0");
        assert_eq!(color("#FFaaBB"), "#FaB");
        assert_eq!(color("#ffaabc"), "#ffaabc");
        assert_eq!(length("10.00000px", 3).as_deref(), Some("10px"));
        assert_eq!(length("0.00001", 3), None);
        assert_eq!(transform("translate(10.00000, 0) rotate( 45.0 )", 3).as_deref(), Some("translate(10)rotate(45)"));
        assert_eq!(
            style(" fill : #ff0000 ; -inkscape-font-specification:'A;B' ; background: url(a;b) "),
            "fill:#f00;background:url(a;b)"
        );
    }
}
