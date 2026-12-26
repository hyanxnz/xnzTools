//! JSON sample -> type declarations.

use super::parse_one;
use super::value::Json;
use heck::{ToLowerCamelCase, ToSnakeCase, ToUpperCamelCase};
use std::collections::HashSet;
use xnz_core::{Category, FileKind, Param, Params, Registry, Result, TextOut, ToolSpec};

const LANGS: &[&str] = &["typescript", "rust", "go", "csharp", "kotlin", "python", "json_schema"];

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("dev.json_types", Category::Dev)
            .accepting(&[FileKind::Text])
            .params(vec![Param::select("language", LANGS, "typescript"), Param::text("root_name", "Root")]),
        run,
    );
}

/// What the samples seen at one place have in common.
#[derive(Debug, Clone, PartialEq)]
enum Shape {
    /// Nothing seen yet (an empty array) or only nulls.
    Unknown,
    Bool,
    Int {
        big: bool,
    },
    Float,
    Text,
    List(Box<Slot>),
    Object(Vec<(String, Slot)>),
    /// Samples disagree.
    Mixed,
}

#[derive(Debug, Clone, PartialEq)]
struct Slot {
    shape: Shape,
    nullable: bool,
    optional: bool,
}

impl Slot {
    fn new(shape: Shape) -> Self {
        Self { shape, nullable: false, optional: false }
    }
    fn loose(&self) -> bool {
        self.nullable || self.optional
    }
}

fn infer(v: &Json) -> Slot {
    match v {
        Json::Null => Slot { shape: Shape::Unknown, nullable: true, optional: false },
        Json::Bool(_) => Slot::new(Shape::Bool),
        Json::Num(n) if n.contains(['.', 'e', 'E']) => Slot::new(Shape::Float),
        Json::Num(n) => Slot::new(Shape::Int { big: n.parse::<i32>().is_err() }),
        Json::Str(_) => Slot::new(Shape::Text),
        Json::Arr(items) => {
            let item = items.iter().map(infer).reduce(merge).unwrap_or_else(|| Slot::new(Shape::Unknown));
            Slot::new(Shape::List(Box::new(item)))
        }
        Json::Obj(fields) => {
            let mut out: Vec<(String, Slot)> = Vec::with_capacity(fields.len());
            for (k, x) in fields {
                let (k, slot) = (k.text().into_owned(), infer(x));
                match out.iter_mut().find(|(n, _)| *n == k) {
                    Some((_, s)) => *s = slot,
                    None => out.push((k, slot)),
                }
            }
            Slot::new(Shape::Object(out))
        }
    }
}

fn merge(a: Slot, b: Slot) -> Slot {
    let shape = match (a.shape, b.shape) {
        (Shape::Unknown, s) | (s, Shape::Unknown) => s,
        (Shape::Int { big: x }, Shape::Int { big: y }) => Shape::Int { big: x || y },
        (Shape::Int { .. } | Shape::Float, Shape::Int { .. } | Shape::Float) => Shape::Float,
        (Shape::List(x), Shape::List(y)) => Shape::List(Box::new(merge(*x, *y))),
        (Shape::Object(x), Shape::Object(y)) => Shape::Object(merge_fields(x, y)),
        (x, y) if x == y => x,
        _ => Shape::Mixed,
    };
    Slot { shape, nullable: a.nullable || b.nullable, optional: a.optional || b.optional }
}

fn merge_fields(mut a: Vec<(String, Slot)>, b: Vec<(String, Slot)>) -> Vec<(String, Slot)> {
    let in_b: HashSet<String> = b.iter().map(|(k, _)| k.clone()).collect();
    a.iter_mut().filter(|(k, _)| !in_b.contains(k)).for_each(|(_, s)| s.optional = true);
    let index: std::collections::HashMap<String, usize> = a.iter().enumerate().map(|(i, (k, _))| (k.clone(), i)).collect();
    for (k, s) in b {
        match index.get(&k) {
            Some(i) => {
                let old = std::mem::replace(&mut a[*i].1, Slot::new(Shape::Unknown));
                a[*i].1 = merge(old, s);
            }
            None => a.push((k, Slot { optional: true, ..s })),
        }
    }
    a
}

struct Field {
    /// Key in the JSON.
    json: String,
    /// Valid identifier in the target language.
    ident: String,
    ty: String,
    slot: Slot,
}

struct Class {
    name: String,
    fields: Vec<Field>,
    shape: Shape,
}

struct Gen<'a> {
    lang: &'a str,
    names: HashSet<String>,
    classes: Vec<Class>,
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    let root = match parse_one(input) {
        Ok(v) => infer(&v),
        Err(out) => return Ok(out),
    };
    let lang = p.str("language");
    let root_name = type_name(p.opt_str("root_name").unwrap_or("Root"), lang);
    if lang == "json_schema" {
        let mut schema = schema_of(&root);
        let head = [
            ("$schema".to_owned().into(), Json::str("https://json-schema.org/draft/2020-12/schema")),
            ("title".to_owned().into(), Json::str(root_name)),
        ];
        if let Json::Obj(fields) = &mut schema {
            fields.splice(0..0, head);
        }
        return Ok(TextOut::new(schema.pretty("  ")).lang("json"));
    }
    let mut g = Gen { lang, names: HashSet::new(), classes: vec![] };
    // A list of objects reads best as the item type plus an alias for the list.
    let (text, count) = match &root.shape {
        Shape::Object(_) => {
            g.ty(&root, &root_name);
            (g.render(None), g.classes.len())
        }
        _ => {
            g.names.insert(root_name.clone());
            let ty = g.ty(&root, &format!("{root_name}Item"));
            (g.render(Some((&root_name, &ty))), g.classes.len())
        }
    };
    let hint = LANGS.iter().find(|l| **l == lang).copied().unwrap_or_default();
    Ok(TextOut::new(text).lang(hint).fact("types", count))
}

const RESERVED: &[(&str, &str)] = &[
    (
        "rust",
        "as async await break const continue crate dyn else enum extern false fn for gen if impl in let loop match mod move mut pub ref return self static struct super trait true type union unsafe use where while abstract become box do final macro override priv try typeof unsized virtual yield",
    ),
    (
        "csharp",
        "abstract as base bool break byte case catch char checked class const continue decimal default delegate do double else enum event explicit extern false finally fixed float for foreach goto if implicit in int interface internal is lock long namespace new null object operator out override params private protected public readonly ref return sbyte sealed short sizeof stackalloc static string struct switch this throw true try typeof uint ulong unchecked unsafe ushort using virtual void volatile while",
    ),
    (
        "kotlin",
        "as break class continue do else false for fun if in interface is null object package return super this throw true try typealias typeof val var when while",
    ),
    (
        "python",
        "False None True and as assert async await break class continue def del elif else except finally for from global if import in is lambda nonlocal not or pass raise return try while with yield",
    ),
];

fn is_reserved(lang: &str, word: &str) -> bool {
    RESERVED.iter().any(|(l, words)| *l == lang && words.split(' ').any(|w| w == word))
}

/// ASCII words only: accents are transliterated so the result compiles everywhere.
fn ascii_words(s: &str) -> String {
    deunicode::deunicode(s).chars().map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' }).collect()
}

fn type_name(raw: &str, lang: &str) -> String {
    let n = ascii_words(raw).to_upper_camel_case();
    match n.chars().next() {
        None => "Type".into(),
        Some(c) if c.is_ascii_digit() => format!("Type{n}"),
        // Names the generated code itself refers to.
        _ if ["Vec", "Option", "String", "Self", "Any", "List", "Optional", "Double", "Int", "Long", "Boolean", "Object"]
            .contains(&n.as_str()) =>
        {
            format!("{n}Value")
        }
        _ if is_reserved(lang, &n) => format!("{n}Value"),
        _ => n,
    }
}

fn field_ident(key: &str, lang: &str) -> String {
    let words = ascii_words(key);
    let mut id = match lang {
        "rust" | "python" => words.to_snake_case(),
        "kotlin" => words.to_lower_camel_case(),
        _ => words.to_upper_camel_case(),
    };
    if id.is_empty() {
        id = if matches!(lang, "go" | "csharp") { "Field".into() } else { "field".into() };
    }
    if id.starts_with(|c: char| c.is_ascii_digit()) {
        id = if matches!(lang, "go" | "csharp") { format!("N{id}") } else { format!("n{id}") };
    }
    if is_reserved(lang, &id) || (lang == "rust" && id == "self") {
        id.push('_');
    }
    id
}

fn is_js_ident(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && c.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

/// "categories" -> "category", "boxes" -> "box": item types get a singular name.
fn singular(s: &str) -> String {
    let lower = s.to_lowercase();
    let cut = |n: usize, add: &str| s.get(..s.len() - n).map_or_else(|| s.to_owned(), |b| format!("{b}{add}"));
    match () {
        () if lower.len() < 4 => s.into(),
        () if lower.ends_with("ies") => cut(3, "y"),
        () if lower.ends_with("ções") || lower.ends_with("coes") => cut(if lower.ends_with("ções") { 5 } else { 3 }, "ao"),
        () if ["sses", "xes", "ches", "shes"].iter().any(|e| lower.ends_with(e)) => cut(2, ""),
        () if lower.ends_with('s') && !["ss", "us", "is"].iter().any(|e| lower.ends_with(e)) => cut(1, ""),
        () => s.into(),
    }
}

impl Gen<'_> {
    fn unique(&mut self, base: String) -> String {
        let mut name = base.clone();
        let mut n = 2;
        while !self.names.insert(name.clone()) {
            name = format!("{base}{n}");
            n += 1;
        }
        name
    }

    fn ty(&mut self, slot: &Slot, hint: &str) -> String {
        let base = match &slot.shape {
            Shape::Unknown | Shape::Mixed => {
                self.pick(["unknown", "serde_json::Value", "any", "object", "Any", "Any"]).to_owned()
            }
            Shape::Bool => self.pick(["boolean", "bool", "bool", "bool", "Boolean", "bool"]).to_owned(),
            Shape::Int { big: false } => self.pick(["number", "i64", "int64", "int", "Int", "int"]).to_owned(),
            Shape::Int { big: true } => self.pick(["number", "i64", "int64", "long", "Long", "int"]).to_owned(),
            Shape::Float => self.pick(["number", "f64", "float64", "double", "Double", "float"]).to_owned(),
            Shape::Text => self.pick(["string", "String", "string", "string", "String", "str"]).to_owned(),
            Shape::List(item) => {
                let inner = self.ty(item, &singular(hint));
                match self.lang {
                    "typescript" if inner.contains(' ') => format!("({inner})[]"),
                    "typescript" => format!("{inner}[]"),
                    "rust" => format!("Vec<{inner}>"),
                    "go" => format!("[]{inner}"),
                    "python" => format!("list[{inner}]"),
                    _ => format!("List<{inner}>"),
                }
            }
            Shape::Object(fields) => self.class(&slot.shape, fields, hint),
        };
        if slot.nullable { self.nullable(&base) } else { base }
    }

    fn pick(&self, names: [&'static str; 6]) -> &'static str {
        names[LANGS.iter().position(|l| *l == self.lang).unwrap_or(0).min(5)]
    }

    fn nullable(&self, ty: &str) -> String {
        let any = matches!(ty, "unknown" | "serde_json::Value" | "any" | "Any");
        match self.lang {
            _ if any && self.lang != "kotlin" => ty.into(),
            "typescript" => format!("{ty} | null"),
            "rust" => format!("Option<{ty}>"),
            "go" if ty.starts_with("[]") => ty.into(),
            "go" => format!("*{ty}"),
            "python" => format!("{ty} | None"),
            _ => format!("{ty}?"),
        }
    }

    fn class(&mut self, shape: &Shape, fields: &[(String, Slot)], hint: &str) -> String {
        if let Some(c) = self.classes.iter().find(|c| c.shape == *shape && !fields.is_empty()) {
            return c.name.clone();
        }
        let name = self.unique(type_name(hint, self.lang));
        // Reserve the position so the outer type is printed before the ones it uses.
        let at = self.classes.len();
        self.classes.push(Class { name: name.clone(), fields: vec![], shape: shape.clone() });
        let mut used = HashSet::new();
        let mut out = vec![];
        for (key, slot) in fields {
            let mut ty = self.ty(slot, key);
            if slot.optional && !slot.nullable && self.lang != "typescript" {
                ty = self.nullable(&ty);
            }
            let base = field_ident(key, self.lang);
            let mut ident = base.clone();
            let mut n = 2;
            // C# does not allow a member named like its class.
            while (self.lang == "csharp" && ident == name) || !used.insert(ident.clone()) {
                ident = format!("{base}{n}");
                n += 1;
            }
            out.push(Field { json: key.clone(), ident, ty, slot: slot.clone() });
        }
        self.classes[at].fields = out;
        name
    }

    fn render(&self, alias: Option<(&str, &str)>) -> String {
        let quoted = |s: &str| Json::str(s).compact();
        let mut blocks: Vec<String> = vec![];
        let mut head = String::new();
        let any_renamed = self.classes.iter().flat_map(|c| &c.fields).any(|f| f.ident != f.json);
        match self.lang {
            "rust" => head = "use serde::{Deserialize, Serialize};\n".into(),
            "csharp" => head = "using System.Collections.Generic;\nusing System.Text.Json.Serialization;\n".into(),
            "kotlin" => {
                head = "import kotlinx.serialization.Serializable\n".into();
                if any_renamed {
                    head.insert_str(0, "import kotlinx.serialization.SerialName\n");
                }
            }
            "python" => {
                head = "from __future__ import annotations\n\nfrom dataclasses import dataclass\n".into();
                if self.classes.iter().flat_map(|c| &c.fields).any(|f| f.ty.contains("Any"))
                    || alias.is_some_and(|(_, t)| t.contains("Any"))
                {
                    head.push_str("from typing import Any\n");
                }
            }
            _ => {}
        }
        for c in &self.classes {
            let mut s = String::new();
            let name = &c.name;
            match self.lang {
                "typescript" => {
                    s += &format!("export interface {name} {{\n");
                    for f in &c.fields {
                        let key = if is_js_ident(&f.json) { f.json.clone() } else { quoted(&f.json) };
                        s += &format!("  {key}{}: {};\n", if f.slot.optional { "?" } else { "" }, f.ty);
                    }
                    s += "}";
                }
                "rust" => {
                    s += &format!("#[derive(Debug, Clone, Serialize, Deserialize)]\npub struct {name} {{\n");
                    for f in &c.fields {
                        let mut attrs = vec![];
                        if f.ident != f.json {
                            attrs.push(format!("rename = {}", quoted(&f.json)));
                        }
                        if f.slot.optional {
                            attrs.push("default".into());
                            if f.ty.starts_with("Option<") {
                                attrs.push("skip_serializing_if = \"Option::is_none\"".into());
                            }
                        }
                        if !attrs.is_empty() {
                            s += &format!("    #[serde({})]\n", attrs.join(", "));
                        }
                        s += &format!("    pub {}: {},\n", f.ident, f.ty);
                    }
                    s += "}";
                }
                "go" => {
                    let w = c.fields.iter().map(|f| f.ident.len()).max().unwrap_or(0);
                    let tw = c.fields.iter().map(|f| f.ty.len()).max().unwrap_or(0);
                    s += &format!("type {name} struct {{\n");
                    for f in &c.fields {
                        let omit = if f.slot.optional { ",omitempty" } else { "" };
                        // Struct tags are raw strings: a backquote cannot appear, and quotes need escaping.
                        let key = f.json.replace('`', "").replace('\\', "\\\\").replace('"', "\\\"");
                        s += &format!("\t{:<w$} {:<tw$} `json:\"{key}{omit}\"`\n", f.ident, f.ty);
                    }
                    s += "}";
                }
                "csharp" => {
                    s += &format!("public class {name}\n{{\n");
                    for (i, f) in c.fields.iter().enumerate() {
                        if i > 0 {
                            s.push('\n');
                        }
                        let init = if f.slot.loose() || matches!(f.ty.as_str(), "int" | "long" | "double" | "bool") {
                            ""
                        } else {
                            " = default!;"
                        };
                        s += &format!(
                            "    [JsonPropertyName({})]\n    public {} {} {{ get; set; }}{init}\n",
                            quoted(&f.json),
                            f.ty,
                            f.ident
                        );
                    }
                    s += "}";
                }
                "kotlin" => {
                    let kind = if c.fields.is_empty() { "class" } else { "data class" };
                    s += &format!("@Serializable\n{kind} {name}");
                    if !c.fields.is_empty() {
                        s += "(\n";
                        for f in &c.fields {
                            if f.ident != f.json {
                                s += &format!("    @SerialName({})\n", quoted(&f.json).replace('$', "\\$"));
                            }
                            s += &format!("    val {}: {}{},\n", f.ident, f.ty, if f.slot.optional { " = null" } else { "" });
                        }
                        s += ")";
                    }
                }
                _ => {
                    s += &format!("@dataclass\nclass {name}:\n");
                    if c.fields.is_empty() {
                        s += "    pass\n";
                    }
                    // Fields with a default must come last in a dataclass.
                    let (optional, required): (Vec<_>, Vec<_>) = c.fields.iter().partition(|f| f.slot.optional);
                    for f in required.iter().chain(&optional) {
                        let note = if f.ident == f.json { String::new() } else { format!("  # {}", quoted(&f.json)) };
                        s += &format!("    {}: {}{}{note}\n", f.ident, f.ty, if f.slot.optional { " = None" } else { "" });
                    }
                    s.pop();
                }
            }
            blocks.push(s);
        }
        if let Some((name, ty)) = alias {
            blocks.push(match self.lang {
                "typescript" => format!("export type {name} = {ty};"),
                "rust" => format!("pub type {name} = {ty};"),
                "go" => format!("type {name} {ty}"),
                "csharp" if ty.starts_with("List<") => format!("public class {name} : {ty} {{ }}"),
                "csharp" => format!("// {name}: {ty}"),
                "kotlin" => format!("typealias {name} = {ty}"),
                _ => format!("{name} = {ty}"),
            });
        }
        if !head.is_empty() {
            blocks.insert(0, head.trim_end().to_owned());
        }
        let gap = if self.lang == "python" { "\n\n\n" } else { "\n\n" };
        blocks.join(gap) + "\n"
    }
}

fn schema_of(slot: &Slot) -> Json<'static> {
    let field = |k: &str, v: Json<'static>| (k.to_owned().into(), v);
    let kind = match &slot.shape {
        Shape::Unknown | Shape::Mixed => return Json::Obj(vec![]),
        Shape::Bool => "boolean",
        Shape::Int { .. } => "integer",
        Shape::Float => "number",
        Shape::Text => "string",
        Shape::List(_) => "array",
        Shape::Object(_) => "object",
    };
    let ty = if slot.nullable { Json::Arr(vec![Json::str(kind), Json::str("null")]) } else { Json::str(kind) };
    let mut out = vec![field("type", ty)];
    match &slot.shape {
        Shape::List(item) => out.push(field("items", schema_of(item))),
        Shape::Object(fields) => {
            let props = fields.iter().map(|(k, s)| (k.clone().into(), schema_of(s))).collect();
            out.push(field("properties", Json::Obj(props)));
            let required: Vec<_> = fields.iter().filter(|(_, s)| !s.optional).map(|(k, _)| Json::str(k.clone())).collect();
            if !required.is_empty() {
                out.push(field("required", Json::Arr(required)));
            }
        }
        _ => {}
    }
    Json::Obj(out)
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run};
    use serde_json::json;

    const SRC: &str = r#"{"user-id": 1, "tags": ["a"], "type": null, "items": [
        {"id": 1, "price": 1, "note": "x"},
        {"id": 5000000000, "price": 2.5, "note": null, "extra": {"ok": true}}
    ], "matrix": [[1, 2], []], "odd": [1, "a"]}"#;

    fn gen_for(lang: &str, src: &str) -> String {
        run("dev.json_types", src, json!({"language": lang})).text
    }

    #[test]
    fn typescript_merges_array_items() {
        assert_eq!(
            gen_for("typescript", SRC),
            "export interface Root {\n  \"user-id\": number;\n  tags: string[];\n  type: unknown;\n  items: Item[];\n  matrix: number[][];\n  odd: unknown[];\n}\n\n\
             export interface Item {\n  id: number;\n  price: number;\n  note: string | null;\n  extra?: Extra;\n}\n\n\
             export interface Extra {\n  ok: boolean;\n}\n"
        );
    }

    #[test]
    fn rust_renames_reserved_and_invalid_names() {
        let t = gen_for("rust", SRC);
        assert!(t.contains("#[serde(rename = \"user-id\")]\n    pub user_id: i64,"), "{t}");
        assert!(t.contains("#[serde(rename = \"type\")]\n    pub type_: serde_json::Value,"), "{t}");
        assert!(t.contains("pub price: f64,\n    pub note: Option<String>,"), "{t}");
        assert!(t.contains("#[serde(default, skip_serializing_if = \"Option::is_none\")]\n    pub extra: Option<Extra>,"), "{t}");
    }

    #[test]
    fn other_languages() {
        let go = gen_for("go", SRC);
        assert!(go.contains("`json:\"user-id\"`") && go.contains("Extra *Extra  `json:\"extra,omitempty\"`"), "{go}");
        let cs = gen_for("csharp", SRC);
        assert!(cs.contains("public long Id { get; set; }") && cs.contains("public string? Note { get; set; }"), "{cs}");
        let kt = gen_for("kotlin", SRC);
        assert!(
            kt.contains("@SerialName(\"user-id\")\n    val userId: Int,") && kt.contains("val extra: Extra? = null,"),
            "{kt}"
        );
        let py = gen_for("python", SRC);
        assert!(
            py.contains("    note: str | None\n    extra: Extra | None = None") && py.contains("from typing import Any"),
            "{py}"
        );
    }

    #[test]
    fn schema_is_valid_json_with_required_fields() {
        let s: serde_json::Value = serde_json::from_str(&gen_for("json_schema", SRC)).unwrap();
        let item = &s["properties"]["items"]["items"];
        assert_eq!(item["required"], json!(["id", "price", "note"]));
        assert_eq!(item["properties"]["note"]["type"], json!(["string", "null"]));
        assert_eq!(s["title"], "Root");
    }

    #[test]
    fn root_lists_and_scalars_get_an_alias() {
        assert_eq!(
            gen_for("typescript", r#"[{"a":1}]"#),
            "export interface RootItem {\n  a: number;\n}\n\nexport type Root = RootItem[];\n"
        );
        assert_eq!(gen_for("rust", "[1]"), "use serde::{Deserialize, Serialize};\n\npub type Root = Vec<i64>;\n");
    }

    #[test]
    fn identical_shapes_share_a_type_and_names_never_clash() {
        let out = run("dev.json_types", r#"{"from":{"x":1},"to":{"x":2},"a":{"b":{"q":1}},"c":{"b":{"q":"s"}}}"#, json!({}));
        assert!(out.text.contains("from: From;\n  to: From;"), "{}", out.text);
        assert!(out.text.contains("interface B {") && out.text.contains("interface B2 {"), "{}", out.text);
        assert_eq!(fact(&out, "types"), "6");
        let odd = gen_for("rust", r#"{"":1,"9a":1,"ação":1,"a b":1,"a-b":2}"#);
        for id in ["pub field:", "pub n9a:", "pub acao:", "pub a_b:", "pub a_b2:"] {
            assert!(odd.contains(id), "{id} in {odd}");
        }
    }

    #[test]
    fn invalid_json_is_a_diagnostic() {
        let out = run("dev.json_types", "{\"a\": ", json!({}));
        assert!(out.text.is_empty() && out.diagnostics.len() == 1);
        assert!(run("dev.json_types", "", json!({})).diagnostics.is_empty());
    }
}
