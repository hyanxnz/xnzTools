//! XML reading with positions, for formatting and conversion. Everything keeps its original spelling.

use crate::json::INDENTS;
use crate::util::invalid_at;
use std::borrow::Cow;
use xnz_core::{Category, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

const MAX_DEPTH: usize = 256;

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("dev.xml", Category::Dev).accepting(&[FileKind::Text]).params(vec![
            Param::select("mode", &["format", "minify"], "format"),
            Param::select("indent", INDENTS, "2").when("mode", &["format"]),
            Param::bool("remove_comments", false).advanced(),
        ]),
        run,
    );
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    if input.trim().is_empty() {
        return Ok(TextOut::default());
    }
    let mut nodes = match parse(input) {
        Ok(n) => n,
        Err(e) => return Ok(invalid_at(input, e.at, e.message)),
    };
    if p.bool("remove_comments") {
        remove_comments(&mut nodes);
    }
    let indent = (p.str("mode") == "format").then(|| crate::json::indent_of(p));
    let text = write_document(&nodes, indent);
    Ok(TextOut::new(text).lang("xml").fact("elements", count(&nodes)))
}

#[derive(Debug)]
pub struct XmlError {
    pub at: usize,
    pub message: String,
}

#[derive(Debug)]
pub struct Element<'a> {
    pub name: &'a str,
    /// Name and raw value, quotes included.
    pub attrs: Vec<(&'a str, &'a str)>,
    pub children: Vec<Node<'a>>,
}

#[derive(Debug)]
pub enum Node<'a> {
    Element(Element<'a>),
    Text(&'a str),
    /// With its `<![CDATA[` wrapper.
    CData(&'a str),
    Comment(&'a str),
    /// Declaration, processing instruction or doctype.
    Markup(&'a str),
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == ':'
}

fn is_name_char(c: char) -> bool {
    is_name_start(c) || c.is_numeric() || matches!(c, '-' | '.' | '\u{b7}') || ('\u{300}'..='\u{36f}').contains(&c)
}

pub fn is_name(s: &str) -> bool {
    s.chars().next().is_some_and(is_name_start) && s.chars().all(is_name_char)
}

struct Reader<'a> {
    text: &'a str,
    i: usize,
}

type Step<T> = std::result::Result<T, XmlError>;

fn fail<T>(at: usize, message: impl Into<String>) -> Step<T> {
    Err(XmlError { at, message: message.into() })
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.i..]
    }
    fn space(&mut self) -> bool {
        let r = self.rest();
        let n = r.len() - r.trim_start().len();
        self.i += n;
        n > 0
    }
    fn name(&mut self) -> &'a str {
        let r = self.rest();
        let end = r.find(|c| !is_name_char(c)).unwrap_or(r.len());
        let name = &r[..end];
        if is_name(name) {
            self.i += end;
            name
        } else {
            ""
        }
    }
    /// Consumes through `end`, returning everything from the current position.
    fn until(&mut self, end: &str, what: &str) -> Step<&'a str> {
        let r = self.rest();
        match r.find(end) {
            Some(n) => {
                self.i += n + end.len();
                Ok(&r[..n + end.len()])
            }
            None => fail(self.i, format!("This {what} is never closed")),
        }
    }
    fn doctype(&mut self) -> Step<&'a str> {
        let start = self.i;
        let mut depth = 0usize;
        for (n, c) in self.rest().char_indices() {
            match c {
                '[' => depth += 1,
                ']' => depth = depth.saturating_sub(1),
                '>' if depth == 0 => {
                    self.i += n + 1;
                    return Ok(&self.text[start..self.i]);
                }
                _ => {}
            }
        }
        fail(start, "This DOCTYPE is never closed")
    }

    fn check_text(&self, text: &str, at: usize) -> Step<()> {
        for (n, _) in text.match_indices('&') {
            let after = &text[n + 1..];
            let ok = after.find(';').is_some_and(|end| {
                let r = &after[..end];
                match r.strip_prefix('#') {
                    Some(num) => char_ref(num).is_some(),
                    None => is_name(r),
                }
            });
            if !ok {
                return fail(at + n, "A lone `&` must be written as `&amp;`");
            }
        }
        Ok(())
    }

    fn attrs(&mut self, tag: &str, tag_at: usize) -> Step<Vec<(&'a str, &'a str)>> {
        let mut attrs: Vec<(&str, &str)> = vec![];
        loop {
            let spaced = self.space();
            let rest = self.rest();
            if rest.is_empty() || rest.starts_with('<') {
                return fail(tag_at, format!("The tag <{tag}> is missing its `>`"));
            }
            if rest.starts_with('>') || rest.starts_with("/>") {
                return Ok(attrs);
            }
            let at = self.i;
            let name = self.name();
            if name.is_empty() {
                let c = rest.chars().next().unwrap_or(' ');
                return fail(at, format!("Unexpected `{c}` inside the tag <{tag}>"));
            }
            if !spaced {
                return fail(at, "Attributes must be separated by a space");
            }
            self.space();
            if !self.rest().starts_with('=') {
                return fail(self.i, format!("The attribute `{name}` has no value"));
            }
            self.i += 1;
            self.space();
            let quote = self.rest().chars().next().filter(|c| matches!(c, '"' | '\''));
            let Some(quote) = quote else {
                return fail(self.i, format!("The value of `{name}` needs quotes"));
            };
            let value = self.rest();
            let Some(end) = value[1..].find(quote) else {
                return fail(self.i, format!("The value of `{name}` is missing its closing quote"));
            };
            let raw = &value[..end + 2];
            if let Some(n) = raw.find('<') {
                return fail(self.i + n, "`<` inside an attribute must be written as `&lt;`");
            }
            self.check_text(raw, self.i)?;
            if attrs.iter().any(|(n, _)| *n == name) {
                return fail(at, format!("The attribute `{name}` is repeated"));
            }
            self.i += raw.len();
            attrs.push((name, raw));
        }
    }
}

/// Parses a whole document and checks that it is well formed.
pub fn parse(text: &str) -> Step<Vec<Node<'_>>> {
    let mut r = Reader { text, i: if text.starts_with('\u{feff}') { 3 } else { 0 } };
    let mut open: Vec<(Element, usize)> = vec![];
    let mut top: Vec<Node> = vec![];
    let mut has_root = false;
    while !r.rest().is_empty() {
        let at = r.i;
        let rest = r.rest();
        let mut closed: Option<Node> = None;
        if !rest.starts_with('<') {
            let end = rest.find('<').unwrap_or(rest.len());
            let t = &rest[..end];
            r.i += end;
            if open.is_empty() && !t.trim().is_empty() {
                let lead = t.len() - t.trim_start().len();
                return fail(at + lead, "Text is not allowed outside of the root element");
            }
            if let Some(n) = t.find("]]>") {
                return fail(at + n, "`]]>` is not allowed in text");
            }
            r.check_text(t, at)?;
            if !open.is_empty() {
                closed = Some(Node::Text(t));
            }
        } else if rest.starts_with("<!--") {
            r.i += 4;
            let body = r.until("-->", "comment").map_err(|e| XmlError { at, ..e })?;
            if let Some(n) = body[..body.len() - 3].find("--") {
                return fail(at + 4 + n, "`--` is not allowed inside a comment");
            }
            closed = Some(Node::Comment(&text[at..r.i]));
        } else if rest.starts_with("<![CDATA[") {
            if open.is_empty() {
                return fail(at, "Text is not allowed outside of the root element");
            }
            closed = Some(Node::CData(r.until("]]>", "CDATA section")?));
        } else if rest.starts_with("<?") {
            let pi = r.until("?>", "instruction")?;
            if pi.starts_with("<?xml") && pi[5..].starts_with([' ', '\t', '\r', '\n']) && !(top.is_empty() && open.is_empty()) {
                return fail(at, "The XML declaration must be the first thing in the document");
            }
            closed = Some(Node::Markup(pi));
        } else if rest.starts_with("<!") {
            if !rest.get(..9).is_some_and(|d| d.eq_ignore_ascii_case("<!DOCTYPE")) || has_root {
                return fail(at, "Unexpected `<!`");
            }
            closed = Some(Node::Markup(r.doctype()?));
        } else if rest.starts_with("</") {
            r.i += 2;
            let name = r.name();
            r.space();
            if !r.rest().starts_with('>') {
                return fail(at, "This closing tag is missing its `>`");
            }
            r.i += 1;
            match open.pop() {
                None => return fail(at, format!("</{name}> closes a tag that was never opened")),
                Some((e, opened)) if e.name != name => {
                    let (line, _) = crate::util::line_col(text, opened);
                    return fail(at, format!("Expected </{}> to close the tag opened on line {line}, found </{name}>", e.name));
                }
                Some((e, _)) => closed = Some(Node::Element(e)),
            }
        } else {
            r.i += 1;
            let name = r.name();
            if name.is_empty() {
                return fail(at, "A lone `<` must be written as `&lt;`");
            }
            if open.is_empty() && has_root {
                return fail(at, "Only one root element is allowed");
            }
            if open.len() >= MAX_DEPTH {
                return fail(at, format!("Nested more than {MAX_DEPTH} levels deep"));
            }
            has_root = true;
            let attrs = r.attrs(name, at)?;
            let e = Element { name, attrs, children: vec![] };
            if r.rest().starts_with("/>") {
                r.i += 2;
                closed = Some(Node::Element(e));
            } else {
                r.i += 1;
                open.push((e, at));
            }
        }
        if let Some(n) = closed {
            match open.last_mut() {
                Some((e, _)) => e.children.push(n),
                None => top.push(n),
            }
        }
    }
    if let Some((e, at)) = open.pop() {
        return fail(at, format!("The tag <{}> is never closed", e.name));
    }
    if !has_root {
        return fail(text.len(), "There is no root element");
    }
    Ok(top)
}

fn char_ref(num: &str) -> Option<char> {
    let n = match num.strip_prefix(['x', 'X']) {
        Some(h) => u32::from_str_radix(h, 16).ok()?,
        None => num.parse().ok()?,
    };
    char::from_u32(n).filter(|c| *c != '\0')
}

/// Decodes character references and the five predefined entities; others stay as written.
pub fn decode(raw: &str) -> Cow<'_, str> {
    if !raw.contains('&') {
        return Cow::Borrowed(raw);
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let known = rest.find(';').and_then(|end| {
            let c = match &rest[1..end] {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                r => char_ref(r.strip_prefix('#')?)?,
            };
            Some((c, end + 1))
        });
        let (c, len) = known.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[len..];
    }
    out.push_str(rest);
    Cow::Owned(out)
}

pub fn escape(s: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\n' | '\t' if attribute => out.push_str(&format!("&#{};", c as u32)),
            '\r' => out.push_str("&#13;"),
            // Other control characters cannot appear in XML 1.0, not even escaped.
            c if c.is_control() && !matches!(c, '\n' | '\t') => out.push('\u{fffd}'),
            c => out.push(c),
        }
    }
    out
}

fn count(nodes: &[Node]) -> usize {
    nodes.iter().map(|n| if let Node::Element(e) = n { 1 + count(&e.children) } else { 0 }).sum()
}

fn remove_comments(nodes: &mut Vec<Node>) {
    nodes.retain(|n| !matches!(n, Node::Comment(_)));
    for n in nodes {
        if let Node::Element(e) = n {
            remove_comments(&mut e.children);
        }
    }
}

fn write_document(nodes: &[Node], indent: Option<&str>) -> String {
    let mut out = String::new();
    for n in nodes {
        if !out.is_empty() && indent.is_some() {
            out.push('\n');
        }
        write_node(n, indent, 0, &mut out);
    }
    if indent.is_some() {
        out.push('\n');
    }
    out
}

/// `indent` is `None` when layout must not change: minifying, or inside mixed content.
fn write_node(n: &Node, indent: Option<&str>, depth: usize, out: &mut String) {
    let e = match n {
        Node::Text(s) | Node::CData(s) | Node::Comment(s) | Node::Markup(s) => return out.push_str(s),
        Node::Element(e) => e,
    };
    if e.children.is_empty() {
        return write_verbatim(n, out);
    }
    write_open(e, out);
    let preserve = e.attrs.iter().any(|(k, v)| *k == "xml:space" && v.contains("preserve"));
    let has_text = e.children.iter().any(|c| match c {
        Node::Text(t) => !t.trim().is_empty(),
        Node::CData(_) => true,
        _ => false,
    });
    let has_blocks = e.children.iter().any(|c| !matches!(c, Node::Text(_)));
    out.push('>');
    if preserve || has_text || !has_blocks {
        e.children.iter().for_each(|c| write_verbatim(c, out));
    } else {
        for c in e.children.iter().filter(|c| !matches!(c, Node::Text(_))) {
            if let Some(i) = indent {
                out.push('\n');
                (0..=depth).for_each(|_| out.push_str(i));
            }
            write_node(c, indent, depth + 1, out);
        }
        if let Some(i) = indent {
            out.push('\n');
            (0..depth).for_each(|_| out.push_str(i));
        }
    }
    out.push_str("</");
    out.push_str(e.name);
    out.push('>');
}

fn write_open(e: &Element, out: &mut String) {
    out.push('<');
    out.push_str(e.name);
    for (k, v) in &e.attrs {
        for part in [" ", k, "=", v] {
            out.push_str(part);
        }
    }
}

fn write_verbatim(n: &Node, out: &mut String) {
    match n {
        Node::Text(s) | Node::CData(s) | Node::Comment(s) | Node::Markup(s) => out.push_str(s),
        Node::Element(e) => {
            write_open(e, out);
            if e.children.is_empty() {
                out.push_str("/>");
                return;
            }
            out.push('>');
            e.children.iter().for_each(|c| write_verbatim(c, out));
            for part in ["</", e.name, ">"] {
                out.push_str(part);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run};
    use serde_json::json;

    const SRC: &str = "<?xml version=\"1.0\"?><!-- c --><r a='1'  b=\"x &amp; y\"><i>a <b>bold</b> c</i><n/><e></e><d><![CDATA[1<2]]></d>\n\n<l><x>1</x></l></r>";

    #[test]
    fn formats_without_touching_mixed_content() {
        let out = run("dev.xml", SRC, json!({}));
        assert_eq!(
            out.text,
            "<?xml version=\"1.0\"?>\n<!-- c -->\n<r a='1' b=\"x &amp; y\">\n  <i>a <b>bold</b> c</i>\n  <n/>\n  <e/>\n  <d><![CDATA[1<2]]></d>\n  <l>\n    <x>1</x>\n  </l>\n</r>\n"
        );
        assert_eq!(fact(&out, "elements"), "8");
        assert_eq!(run("dev.xml", &out.text, json!({})).text, out.text);
    }

    #[test]
    fn minifies_back() {
        let pretty = run("dev.xml", SRC, json!({"indent": "tab"})).text;
        let min = run("dev.xml", &pretty, json!({"mode": "minify", "remove_comments": true})).text;
        assert_eq!(
            min,
            "<?xml version=\"1.0\"?><r a='1' b=\"x &amp; y\"><i>a <b>bold</b> c</i><n/><e/><d><![CDATA[1<2]]></d><l><x>1</x></l></r>"
        );
        let keep = "<p xml:space=\"preserve\">\n <b/> </p>";
        assert_eq!(run("dev.xml", keep, json!({"mode": "minify"})).text, keep);
    }

    #[test]
    fn mistakes_are_located() {
        for (src, line, column, needle) in [
            ("<a>\n<b></a>", 2, 4, "</b>"),
            ("<a>", 1, 1, "never closed"),
            ("<a>x & y</a>", 1, 6, "&amp;"),
            ("<a b=1/>", 1, 6, "quotes"),
            ("<a b='1' b='2'/>", 1, 10, "repeated"),
            ("<a/><b/>", 1, 5, "root"),
            ("<a/>\n text", 2, 2, "outside"),
            ("<a><!-- x</a>", 1, 4, "comment"),
            ("</a>", 1, 1, "never opened"),
            ("<a>1 < 2</a>", 1, 6, "&lt;"),
            ("<a b='x", 1, 6, "closing quote"),
            ("<a &#xZZ;/>", 1, 4, "inside the tag"),
            ("<a>&#0;</a>", 1, 4, "&amp;"),
            ("<!-- só -->", 1, 12, "root"),
        ] {
            let out = run("dev.xml", src, json!({}));
            let d = &out.diagnostics[0];
            assert_eq!((d.line, d.column), (line, column), "{src}: {}", d.message);
            assert!(d.message.contains(needle), "{src}: {}", d.message);
        }
        let deep = "<a>".repeat(50_000);
        assert_eq!(run("dev.xml", &deep, json!({})).diagnostics.len(), 1);
    }

    #[test]
    fn decodes_and_escapes() {
        assert_eq!(super::decode("a&lt;&#233;&#x1F600;&nbsp;& b"), "a<é😀&nbsp;& b");
        assert_eq!(super::escape("a<b>&\"\u{1}", true), "a&lt;b&gt;&amp;&quot;\u{fffd}");
    }
}
