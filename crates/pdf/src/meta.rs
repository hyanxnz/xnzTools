//! Document properties: reading, changing and removing them.

use crate::doc::{
    Pdf, as_dict, catalog, get, get_dict, get_name, get_text, info_mut, map_err, plain, read, shorten_jpeg_streams,
};
use crate::geometry::{MM, PageBox};
use crate::{text, view};
use lopdf::{Dictionary, Document, Object, Stream};
use rand::RngExt as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use xnz_core::{CallCtx, Category, Ctx, Error, FileKind, Outcome, Param, Params, Produces, Registry, Result, ToolSpec};

/// Entry in the information dictionary and the matching XMP property.
const FIELDS: [(&str, &str, &str); 4] = [
    ("title", "Title", "dc:title"),
    ("author", "Author", "dc:creator"),
    ("subject", "Subject", "dc:description"),
    ("keywords", "Keywords", "pdf:Keywords"),
];

pub fn register(r: &mut Registry) {
    r.each(
        ToolSpec::each("pdf.metadata", Category::Pdf, &[FileKind::Pdf], Produces::Same).suffix("-metadata").params(vec![
            Param::text("title", ""),
            Param::text("author", ""),
            Param::text("subject", ""),
            Param::text("keywords", ""),
            Param::bool("clear_all", false),
            Param::password("password").advanced(),
        ]),
        metadata,
    );
    r.each(
        ToolSpec::each("pdf.info", Category::Pdf, &[FileKind::Pdf], Produces::Report)
            .params(vec![Param::password("password").advanced()]),
        info,
    );
    r.call("pdf.open", open);
}

fn metadata(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let changes: Vec<(&str, &str)> = FIELDS
        .iter()
        .filter_map(|(param, key, _)| Some((*key, p.opt_str(param)?.trim())))
        .filter(|(_, v)| !v.is_empty())
        .collect();
    let clear_all = p.bool("clear_all");
    if changes.is_empty() && !clear_all {
        return Err(Error::param("title", "fill in at least one property, or choose to remove them all"));
    }
    let mut pdf = Pdf::input(ctx, input, p)?;
    if clear_all {
        clear(&mut pdf.doc);
    }
    if !changes.is_empty() {
        edit(&mut pdf.doc, &changes, clear_all)?;
    }
    pdf.deliver(ctx)
}

/// Removes everything that describes the document instead of being part of it, including what
/// cameras and editors left inside the images.
pub fn clear(doc: &mut Document) {
    doc.trailer.remove(b"Info");
    for object in doc.objects.values_mut() {
        let dict = match object {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &mut s.dict,
            _ => continue,
        };
        for key in [&b"Metadata"[..], b"PieceInfo", b"LastModified"] {
            dict.remove(key);
        }
    }
    shorten_jpeg_streams(doc);
    set_random_id(doc);
}

pub fn set_random_id(doc: &mut Document) {
    let mut id = [0u8; 16];
    rand::rng().fill(&mut id);
    let id = Object::String(id.to_vec(), lopdf::StringFormat::Hexadecimal);
    doc.trailer.set("ID", vec![id.clone(), id]);
}

fn edit(doc: &mut Document, changes: &[(&str, &str)], cleared: bool) -> Result<()> {
    let old_xmp = xmp(doc);
    let info = info_mut(doc)?;
    for (_, key, property) in FIELDS {
        // PDF 2.0 files may keep their properties in the XMP packet only.
        if !info.has(key.as_bytes())
            && let Some(value) = old_xmp.as_deref().and_then(|x| xmp_value(x, property))
        {
            info.set(key, lopdf::text_string(&value));
        }
    }
    for (key, value) in changes {
        info.set(*key, lopdf::text_string(value));
    }
    if !cleared {
        info.set("ModDate", Object::string_literal(now()));
    }
    // The two places have to agree, or readers show whichever they prefer.
    if let Some(old) = old_xmp {
        let packet = xmp_packet(doc, &old);
        let mut dict = Dictionary::new();
        dict.set("Type", "Metadata");
        dict.set("Subtype", "XML");
        let id = doc.add_object(Stream::new(dict, packet.into_bytes()));
        doc.catalog_mut().map_err(map_err)?.set("Metadata", id);
    }
    Ok(())
}

fn xmp(doc: &Document) -> Option<String> {
    let stream = get(doc, catalog(doc)?, b"Metadata")?.as_stream().ok()?;
    let text = String::from_utf8_lossy(&plain(stream).ok()?).into_owned();
    text.contains("rdf:RDF").then_some(text)
}

/// Text of an XMP property, written either as an element or as an attribute.
fn xmp_value(xmp: &str, name: &str) -> Option<String> {
    let raw = if let Some(at) = xmp.find(&format!("<{name}")) {
        let element = &xmp[at..];
        let element = &element[element.find('>')? + 1..];
        &element[..element.find(&format!("</{name}>"))?]
    } else {
        let start = format!("{name}=\"");
        let value = &xmp[xmp.find(&start)? + start.len()..];
        &value[..value.find('"')?]
    };
    let (mut text, mut inside) = (String::new(), false);
    for c in raw.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            c if !inside => text.push(c),
            _ => {}
        }
    }
    let text =
        text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// A fresh packet with the properties in the information dictionary. Keeps the PDF/A declaration.
fn xmp_packet(doc: &Document, old: &str) -> String {
    let escape = |text: &str| -> String {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    };
    let info = get_dict(doc, &doc.trailer, b"Info");
    let value = |key: &str| get_text(doc, info?, key.as_bytes()).map(|v| escape(&v));
    let mut body = String::new();
    // Writing to a String cannot fail.
    for (_, key, property) in FIELDS {
        let Some(value) = value(key) else { continue };
        let _ = match property {
            "dc:creator" => writeln!(body, "<{property}><rdf:Seq><rdf:li>{value}</rdf:li></rdf:Seq></{property}>"),
            "pdf:Keywords" => writeln!(body, "<{property}>{value}</{property}>"),
            _ => writeln!(body, "<{property}><rdf:Alt><rdf:li xml:lang=\"x-default\">{value}</rdf:li></rdf:Alt></{property}>"),
        };
    }
    for (key, property) in [("Producer", "pdf:Producer"), ("Creator", "xmp:CreatorTool")] {
        if let Some(value) = value(key) {
            let _ = writeln!(body, "<{property}>{value}</{property}>");
        }
    }
    for (key, property) in [("CreationDate", "xmp:CreateDate"), ("ModDate", "xmp:ModifyDate")] {
        if let Some(date) = value(key).and_then(|v| iso_date(&v)) {
            let _ = writeln!(body, "<{property}>{date}</{property}>");
        }
    }
    for property in ["pdfaid:part", "pdfaid:conformance", "pdfaid:rev"] {
        if let Some(value) = xmp_value(old, property) {
            let _ = writeln!(body, "<{property}>{}</{property}>", escape(&value));
        }
    }
    format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n\
         <rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" \
         xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\">\n{body}</rdf:Description>\n\
         </rdf:RDF></x:xmpmeta>\n<?xpacket end=\"w\"?>"
    )
}

/// The current time as a PDF date.
fn now() -> String {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, time) = (seconds / 86_400, seconds % 86_400);
    // Civil date from days since 1970, counting years from March so that leap days come last.
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!("D:{year:04}{month:02}{day:02}{:02}{:02}{:02}Z", time / 3_600, time / 60 % 60, time % 60)
}

/// `D:20240131120000-03'00'` as `2024-01-31T12:00:00-03:00`; missing parts take their lowest value.
fn iso_date(text: &str) -> Option<String> {
    let text = text.trim().trim_start_matches("D:");
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let (stamp, zone) = text.split_at(digits.min(14));
    let part = |from: usize, to: usize, missing: u32| stamp.get(from..to).map_or(Some(missing), |s| s.parse().ok());
    let year = stamp.get(..4)?;
    let (month, day) = (part(4, 6, 1)?, part(6, 8, 1)?);
    let (hour, minute, second) = (part(8, 10, 0)?, part(10, 12, 0)?, part(12, 14, 0)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let digits: String = zone.chars().filter(char::is_ascii_digit).collect();
    let zone = match (zone.chars().next(), digits.len()) {
        (Some('Z'), _) => "Z".into(),
        (Some(sign @ ('+' | '-')), 2..) => format!("{sign}{}:{}", &digits[..2], digits.get(2..4).unwrap_or("00")),
        _ => String::new(),
    };
    Some(format!("{year}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{zone}"))
}

#[derive(Serialize)]
struct Info {
    pages: usize,
    version: String,
    encrypted: bool,
    title: Option<String>,
    author: Option<String>,
    subject: Option<String>,
    keywords: Option<String>,
    creator: Option<String>,
    producer: Option<String>,
    created: Option<String>,
    modified: Option<String>,
    page_sizes: Vec<PageSize>,
    has_text: bool,
    images: usize,
    fonts: BTreeSet<String>,
    size: u64,
}

#[derive(Serialize)]
struct PageSize {
    width_mm: f64,
    height_mm: f64,
    count: usize,
}

fn info(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let bytes = read(input)?;
    let size = bytes.len() as u64;
    let _memory = ctx.reserve(4 * size);
    let mut pdf = Pdf::parse(&bytes, p.opt_str("password"))?;
    // Files keep leftovers of earlier edits; only what is in use counts.
    pdf.doc.prune_objects();
    ctx.step(1, 3)?;
    let has_text = text::has_text(ctx, &view::parse(bytes, p.opt_str("password"))?)?;
    ctx.step(2, 3)?;

    let doc = &pdf.doc;
    let mut page_sizes: Vec<PageSize> = vec![];
    for index in 0..pdf.pages.len() {
        let (w, h) = PageBox::of(doc, pdf.page(index)?).size();
        let [width_mm, height_mm] = [w, h].map(|v| (v / MM * 10.0).round() / 10.0);
        match page_sizes.iter_mut().find(|s| s.width_mm == width_mm && s.height_mm == height_mm) {
            Some(same) => same.count += 1,
            None => page_sizes.push(PageSize { width_mm, height_mm, count: 1 }),
        }
    }
    page_sizes.sort_by_key(|s| std::cmp::Reverse(s.count));

    let (mut fonts, mut images, mut masks) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for (id, object) in &doc.objects {
        let Some(dict) = as_dict(object) else { continue };
        let is_stream = matches!(object, Object::Stream(_));
        if is_stream && get_name(doc, dict, b"Subtype") == Some(b"Image") {
            images.insert(*id);
            masks.extend([&b"SMask"[..], b"Mask"].iter().filter_map(|k| dict.get(k).ok()?.as_reference().ok()));
        }
        // The descendant of a composite font repeats its name.
        if let Some(name) = get_name(doc, dict, b"BaseFont")
            && dict.has_type(b"Font")
        {
            fonts.insert(font_name(name));
        }
    }
    let properties = get_dict(doc, &doc.trailer, b"Info");
    let packet = xmp(doc);
    let text = |key: &str, property: &str| {
        let own = properties.and_then(|i| get_text(doc, i, key.as_bytes()));
        own.or_else(|| xmp_value(packet.as_deref()?, property))
    };
    let date = |key: &str, property: &str| {
        let own = properties.and_then(|i| get_text(doc, i, key.as_bytes())).and_then(|d| iso_date(&d));
        own.or_else(|| xmp_value(packet.as_deref()?, property))
    };
    let catalog_version =
        catalog(doc).and_then(|c| get_name(doc, c, b"Version")).map(|v| String::from_utf8_lossy(v).into_owned());
    let report = Info {
        pages: pdf.pages.len(),
        version: catalog_version.filter(|v| v.len() == 3).map_or(doc.version.clone(), |v| v.max(doc.version.clone())),
        encrypted: doc.was_encrypted(),
        title: text("Title", "dc:title"),
        author: text("Author", "dc:creator"),
        subject: text("Subject", "dc:description"),
        keywords: text("Keywords", "pdf:Keywords"),
        creator: text("Creator", "xmp:CreatorTool"),
        producer: text("Producer", "pdf:Producer"),
        created: date("CreationDate", "xmp:CreateDate"),
        modified: date("ModDate", "xmp:ModifyDate"),
        page_sizes,
        has_text,
        images: images.difference(&masks).count(),
        fonts,
        size,
    };
    Outcome::report(report)
}

/// `ABCDEF+Arial,Bold` is a subset of `Arial Bold`.
fn font_name(raw: &[u8]) -> String {
    let name = String::from_utf8_lossy(raw);
    let name = match name.split_once('+') {
        Some((tag, rest)) if tag.len() == 6 && tag.bytes().all(|b| b.is_ascii_uppercase()) => rest,
        _ => &name,
    };
    name.replace(',', " ")
}

#[derive(Deserialize)]
struct OpenArgs {
    path: PathBuf,
    password: Option<String>,
}

fn open(_: &CallCtx, args: Value) -> Result<Value> {
    let args: OpenArgs = serde_json::from_value(args).map_err(|e| Error::input(e.to_string()))?;
    let password = args.password.as_deref().filter(|p| !p.is_empty());
    // Leaves the document in the cache the thumbnails are drawn from.
    let sizes = view::page_sizes(&args.path, password)?;
    let pages: Vec<Value> = sizes.iter().map(|(w, h, r)| json!({ "width": w, "height": h, "rotation": r })).collect();
    let about = Document::load_metadata_mem_with_password(&read(&args.path)?, password.unwrap_or_default());
    let title = about.as_ref().ok().and_then(|a| a.title.clone()).filter(|t| !t.trim().is_empty());
    Ok(json!({ "pages": pages, "encrypted": about.is_ok_and(|a| a.encrypted), "title": title }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(iso_date("D:20240131120000-03'00'").unwrap(), "2024-01-31T12:00:00-03:00");
        assert_eq!(iso_date("D:2024").unwrap(), "2024-01-01T00:00:00");
        assert_eq!(iso_date("D:20240131120000Z00'00'").unwrap(), "2024-01-31T12:00:00Z");
        for bad in ["", "yesterday", "D:20241331", "D:éé"] {
            assert_eq!(iso_date(bad), None, "{bad}");
        }
        assert!(iso_date(&now()).unwrap().as_str() > "2025");
    }

    #[test]
    fn xmp_values() {
        let xmp = r#"<rdf:Description pdf:Producer="A &amp; B"><dc:title><rdf:Alt><rdf:li xml:lang="x">Olá</rdf:li></rdf:Alt></dc:title>"#;
        assert_eq!(xmp_value(xmp, "dc:title").unwrap(), "Olá");
        assert_eq!(xmp_value(xmp, "pdf:Producer").unwrap(), "A & B");
        assert_eq!(xmp_value(xmp, "dc:creator"), None);
        assert_eq!(xmp_value("<dc:title", "dc:title"), None);
    }
}
