//! Invisible text over scanned pages, so that recognized words can be searched, selected and copied.

use crate::doc::{Pdf, flate, too_large};
use crate::geometry::{Matrix, PageBox, operands, page_rect};
use crate::stamp::{form_dict, place};
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;
use xnz_core::{Error, Result};

/// A piece of text and the box it covers, in points from the top left of the page as displayed.
#[derive(Debug, Clone, PartialEq)]
pub struct TextSpan {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Width of every character at size 1; the text is stretched to fill its box.
const ADVANCE: f64 = 0.5;
/// Height of the baseline above the bottom of the box, relative to its height.
const DESCENT: f64 = 0.2;

/// Writes a copy of `input` with invisible text on the given pages (counted from 0).
pub fn add_text_layer(input: &Path, output: &Path, pages: &[(usize, Vec<TextSpan>)]) -> Result<()> {
    let mut pdf = Pdf::open(input, None)?;
    let mut codes: BTreeMap<char, u16> = BTreeMap::new();
    for c in pages.iter().flat_map(|(_, spans)| spans).flat_map(|s| s.text.chars()) {
        codes.entry(c).or_insert(0);
    }
    for (i, code) in codes.values_mut().enumerate() {
        // Code 0 stands for a missing character.
        *code = u16::try_from(i + 1).map_err(|_| too_large("the set of characters"))?;
    }
    let font = if codes.is_empty() { None } else { Some(add_font(&mut pdf.doc, &codes)?) };
    for (index, spans) in pages {
        let size = PageBox::of(&pdf.doc, pdf.page(*index)?).size();
        let content = content(spans, size.1, &codes);
        let (Some(font), false) = (font, content.is_empty()) else { continue };
        let mut fonts = Dictionary::new();
        fonts.set("F", font);
        let mut resources = Dictionary::new();
        resources.set("Font", fonts);
        let form = pdf.doc.add_object(flate(form_dict(page_rect(size.0, size.1), resources), content.into_bytes()));
        place(&mut pdf, *index, form, false)?;
    }
    pdf.save(output)
}

fn content(spans: &[TextSpan], page_height: f64, codes: &BTreeMap<char, u16>) -> String {
    let mut out = String::new();
    for span in spans {
        let count = span.text.chars().count() as f64;
        let sound = [span.x, span.y, span.width, span.height].iter().all(|v| v.is_finite() && v.abs() < 1e6);
        if span.text.trim().is_empty() || !sound || span.width <= 0.0 || span.height <= 0.0 {
            continue;
        }
        let stretch = 100.0 * span.width / (count * ADVANCE * span.height);
        let baseline = Matrix::translate(span.x, page_height - span.y - span.height * (1.0 - DESCENT));
        // Writing to a String cannot fail.
        let _ = write!(out, "/F {}Tf {}Tz {}Tm <", operands(&[span.height]), operands(&[stretch]), operands(&baseline.0));
        for c in span.text.chars() {
            let _ = write!(out, "{:04x}", codes.get(&c).copied().unwrap_or(0));
        }
        out.push_str("> Tj\n");
    }
    if out.is_empty() { out } else { format!("BT 3 Tr\n{out}ET") }
}

/// A font whose characters have a meaning and a width but nothing to draw.
fn add_font(doc: &mut Document, codes: &BTreeMap<char, u16>) -> Result<ObjectId> {
    const NAME: &str = "XnzInvisible";
    let mut file = Dictionary::new();
    let program = empty_font(codes.len() as u16 + 1);
    file.set("Length1", program.len() as i64);
    let file = doc.add_object(flate(file, program));

    let mut descriptor = Dictionary::new();
    descriptor.set("Type", "FontDescriptor");
    descriptor.set("FontName", NAME);
    // Symbolic, fixed pitch.
    descriptor.set("Flags", 5);
    descriptor.set("FontBBox", [0, -200, 500, 800].map(Object::Integer).to_vec());
    descriptor.set("ItalicAngle", 0);
    descriptor.set("Ascent", 800);
    descriptor.set("Descent", -200);
    descriptor.set("CapHeight", 800);
    descriptor.set("StemV", 80);
    descriptor.set("FontFile2", file);
    let descriptor = doc.add_object(descriptor);

    let mut system = Dictionary::new();
    system.set("Registry", Object::string_literal("Adobe"));
    system.set("Ordering", Object::string_literal("Identity"));
    system.set("Supplement", 0);
    let mut descendant = Dictionary::new();
    descendant.set("Type", "Font");
    descendant.set("Subtype", "CIDFontType2");
    descendant.set("BaseFont", NAME);
    descendant.set("CIDSystemInfo", system);
    descendant.set("FontDescriptor", descriptor);
    descendant.set("DW", (ADVANCE * 1000.0) as i64);
    descendant.set("CIDToGIDMap", "Identity");
    let descendant = doc.add_object(descendant);

    let to_unicode = doc.add_object(flate(Dictionary::new(), to_unicode(codes).into_bytes()));
    let mut font = Dictionary::new();
    font.set("Type", "Font");
    font.set("Subtype", "Type0");
    font.set("BaseFont", NAME);
    font.set("Encoding", "Identity-H");
    font.set("DescendantFonts", vec![Object::Reference(descendant)]);
    font.set("ToUnicode", to_unicode);
    doc.try_add_object(font).map_err(Error::internal)
}

fn to_unicode(codes: &BTreeMap<char, u16>) -> String {
    let mut out = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<0000> <ffff>\nendcodespacerange\n",
    );
    let entries: Vec<_> = codes.iter().collect();
    // The format allows at most 100 entries per block.
    for block in entries.chunks(100) {
        let _ = writeln!(out, "{} beginbfchar", block.len());
        for (c, code) in block {
            let _ = write!(out, "<{code:04x}> <");
            for unit in c.encode_utf16(&mut [0; 2]) {
                let _ = write!(out, "{unit:04x}");
            }
            out.push_str(">\n");
        }
        out.push_str("endbfchar\n");
    }
    out + "endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n"
}

/// The smallest TrueType font that readers accept: `glyphs` empty glyphs of equal width.
fn empty_font(glyphs: u16) -> Vec<u8> {
    let be = |values: &[u16]| values.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>();
    let head = be(&[
        1,
        0,
        1,
        0, // version, revision
        0,
        0, // checksum adjustment, filled in below
        0x5f0f,
        0x3cf5, // magic number
        0,
        1000, // flags, units per em
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0, // created, modified
        0,
        -200i16 as u16,
        500,
        800, // bounding box
        0,
        8,
        2,
        0,
        0, // style, smallest size, direction, short offsets, glyph format
    ]);
    let hhea = be(&[1, 0, 800, -200i16 as u16, 0, 500, 0, 0, 500, 1, 0, 0, 0, 0, 0, 0, 0, 1]);
    // Version 1.0 lists 13 limits; none applies to empty glyphs, but one zone is the minimum.
    let maxp = be(&[1, 0, glyphs, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
    // One full entry, then only the left side bearings.
    let hmtx = [be(&[500, 0]), vec![0; 2 * (usize::from(glyphs) - 1)]].concat();
    let loca = vec![0; 2 * (usize::from(glyphs) + 1)];
    // Some readers reject a table without any data.
    let glyf = vec![0; 4];
    let tables: [(&[u8; 4], Vec<u8>); 6] =
        [(b"glyf", glyf), (b"head", head), (b"hhea", hhea), (b"hmtx", hmtx), (b"loca", loca), (b"maxp", maxp)];

    let checksum = |data: &[u8]| {
        data.chunks(4).fold(0u32, |sum, chunk| {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            sum.wrapping_add(u32::from_be_bytes(word))
        })
    };
    // Table count, then the values that speed up a binary search over the tables.
    let mut out = [vec![0, 1, 0, 0], be(&[6, 64, 2, 32])].concat();
    let mut body = vec![];
    let start = 12 + 16 * tables.len();
    let mut head_at = 0;
    for (tag, data) in &tables {
        if *tag == b"head" {
            head_at = start + body.len();
        }
        out.extend_from_slice(*tag);
        out.extend(checksum(data).to_be_bytes());
        out.extend(((start + body.len()) as u32).to_be_bytes());
        out.extend((data.len() as u32).to_be_bytes());
        body.extend_from_slice(data);
        body.resize(body.len().next_multiple_of(4), 0);
    }
    out.extend(body);
    let adjustment = 0xb1b0_afbau32.wrapping_sub(checksum(&out));
    out[head_at + 8..head_at + 12].copy_from_slice(&adjustment.to_be_bytes());
    out
}
