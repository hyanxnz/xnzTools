//! Text extraction. `hayro` resolves fonts, encodings and positions; this module turns positioned
//! glyphs back into words, lines and columns.

use crate::view::{self, Visitor, walk};
use hayro::hayro_interpret::font::{Glyph as FontGlyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro::hayro_interpret::{InterpreterCache, kurbo::Affine, kurbo::Vec2};
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::page::Page;
use std::collections::HashMap;
use std::path::Path;
use unicode_normalization::{UnicodeNormalization, char::compose, char::is_combining_mark};
use xnz_core::{Category, Ctx, Error, ErrorCode, FileKind, Outcome, Param, Params, Produces, Registry, Result, ToolSpec};

// Distances below are in font sizes.

/// A gap this wide between two letters is a space, even if the file has no space character there.
const SPACE: f64 = 0.15;
/// A gap this wide separates table cells or columns rather than words.
const CELL: f64 = 1.5;
/// Letters whose baselines differ by less than this are on the same line (superscripts).
const SAME_LINE: f64 = 0.45;
/// Keeps memory bounded on pages that repeat a drawing millions of times.
const MAX_GLYPHS: usize = 2_000_000;

pub fn register(r: &mut Registry) {
    r.each(
        ToolSpec::each("pdf.text", Category::Pdf, &[FileKind::Pdf], Produces::Kind(FileKind::Text)).params(vec![
            Param::pages("pages"),
            Param::select("page_break", &["blank_line", "page_number", "form_feed"], "blank_line"),
            Param::password("password").advanced(),
        ]),
        extract,
    );
}

fn extract(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let pdf = view::load(input, p.opt_str("password"))?;
    let pages = p.pages("pages", pdf.pages().len())?;
    let cache = InterpreterCache::new();
    let (mut out, mut readable, mut unknown) = (String::new(), 0, 0);
    for (i, &index) in pages.iter().enumerate() {
        ctx.step(i, pages.len())?;
        let page = page_text(view::page(&pdf, index)?, &cache)?;
        readable += page.readable;
        unknown += page.unknown;
        match p.str("page_break") {
            "page_number" => out.push_str(&format!("{}--- {} ---\n\n", if i == 0 { "" } else { "\n" }, index + 1)),
            "form_feed" if i > 0 => out.push('\u{c}'),
            _ if i > 0 && !page.text.is_empty() && !out.is_empty() => out.push('\n'),
            _ => {}
        }
        out.push_str(&page.text);
    }
    if readable <= unknown {
        let why = if unknown > 0 { "its fonts do not say which letters they show" } else { "it only has images" };
        return Err(Error::new(
            ErrorCode::NothingToDo,
            format!("needs_ocr: the PDF has no usable text layer ({why}); run OCR on it"),
        ));
    }
    let path = ctx.output("txt");
    std::fs::write(&path, out)?;
    Ok(Outcome::file(path))
}

pub struct PageText {
    pub text: String,
    /// Letters found, and glyphs whose meaning the file does not tell.
    pub readable: usize,
    pub unknown: usize,
}

pub fn page_text<'a>(page: &'a Page<'a>, cache: &InterpreterCache<'a>) -> Result<PageText> {
    let mut collector = Collector::default();
    walk(page, cache, &mut collector)?;
    let Collector { directions, readable, unknown, .. } = collector;
    let mut directions: Vec<_> = directions.into_iter().collect();
    // Upright text first, then the rest in the order it was drawn.
    directions.sort_by_key(|(angle, d)| (*angle != 0, d.order));
    let mut blocks: Vec<String> = vec![];
    for (_, direction) in directions {
        let mut lines = vec![];
        layout(segments(direction.glyphs), &mut lines);
        let block = join_lines(&lines);
        if !block.is_empty() {
            blocks.push(block);
        }
    }
    Ok(PageText { text: blocks.join("\n"), readable, unknown })
}

/// Whether any page has text that can be extracted.
pub fn has_text(ctx: &Ctx, pdf: &Pdf) -> Result<bool> {
    let cache = InterpreterCache::new();
    for page in pdf.pages().iter() {
        ctx.check()?;
        let mut collector = Collector::default();
        walk(page, &cache, &mut collector)?;
        if collector.readable > collector.unknown {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A letter in a coordinate system turned so that its text runs left to right, y down.
#[derive(Debug, Clone)]
struct Glyph {
    text: String,
    x: f64,
    /// Where the next letter is expected. Two guesses, because substitute fonts come stretched to
    /// the width of the original and the amount is not reported.
    ends: [f64; 2],
    y: f64,
    size: f64,
}

impl Glyph {
    fn end(&self) -> f64 {
        self.ends[0]
    }
    fn gap_to(&self, next: &Self) -> f64 {
        let [a, b] = self.ends.map(|end| next.x - end);
        if a.abs() < b.abs() { a } else { b }
    }
    fn center(&self) -> f64 {
        (self.x + self.end()) / 2.0
    }
}

#[derive(Default)]
struct Direction {
    order: usize,
    glyphs: Vec<Glyph>,
    /// Letters by approximate position, to drop text drawn twice to look bold or shadowed.
    seen: HashMap<(i64, i64), Vec<usize>>,
}

/// Gathers glyphs, grouped by the angle of their text in degrees.
#[derive(Default)]
struct Collector {
    directions: HashMap<i32, Direction>,
    count: usize,
    readable: usize,
    unknown: usize,
}

impl<'a> Visitor<'a> for Collector {
    fn glyphs(&mut self, run: &GlyphRun<'_, 'a>, at: Affine) {
        for glyph in run.glyphs() {
            if self.count >= MAX_GLYPHS {
                return;
            }
            self.count += 1;
            let text = match glyph.as_unicode() {
                Some(BfString::Char(c)) => clean(&c.to_string()),
                Some(BfString::String(s)) => clean(&s),
                None => {
                    self.unknown += 1;
                    "\u{fffd}".into()
                }
            };
            if text.is_empty() {
                continue;
            }
            let advance = match &**glyph {
                FontGlyph::Outline(g) => g.advance_width(),
                FontGlyph::Type3(g) => g.advance_width(),
            };
            let place = at * glyph.transform();
            let [a, b, c, d, x, y] = place.as_coeffs();
            let (right, up) = (Vec2::new(a, b) * 1000.0, Vec2::new(c, d) * 1000.0);
            let advance = f64::from(advance.unwrap_or(500.0)) / 1000.0;
            // Along the text and across it; vertical writing advances down the page.
            let (along, size, other) = match run.writing_mode() {
                WritingMode::Horizontal => (right * advance, up.hypot(), up.hypot() * advance),
                WritingMode::Vertical => (up * advance, right.hypot(), right.hypot() * advance.abs()),
            };
            let heading = if along.hypot() > 1e-6 { along } else { right };
            if !(size.is_finite() && size > 0.01 && x.is_finite() && y.is_finite() && heading.hypot() > 0.0) {
                continue;
            }
            let angle = heading.atan2().to_degrees();
            // Tolerate the slight tilt of deskewed scans within one group.
            let angle = ((angle / 5.0).round() as i32 * 5).rem_euclid(360);
            let (sin, cos) = f64::from(angle).to_radians().sin_cos();
            let (x, y) = (x * cos + y * sin, y * cos - x * sin);
            let ends = [x + along.hypot(), x + other];
            if !text.trim().is_empty() && text != "\u{fffd}" {
                self.readable += 1;
            }
            let order = self.directions.len();
            let direction = self.directions.entry(angle).or_insert_with(|| Direction { order, ..Default::default() });
            direction.push(Glyph { text, x, ends, y, size });
        }
    }
}

impl Direction {
    fn push(&mut self, glyph: Glyph) {
        let cell = |v: f64| (v / 2.0).round() as i64;
        let (cx, cy) = (cell(glyph.x), cell(glyph.y));
        let near = (cx - 1..=cx + 1).flat_map(|x| (cy - 1..=cy + 1).map(move |y| (x, y)));
        let close = glyph.size * 0.08;
        let repeated = near.filter_map(|k| self.seen.get(&k)).flatten().any(|i| {
            let old = &self.glyphs[*i];
            old.text == glyph.text && (old.x - glyph.x).abs() < close && (old.y - glyph.y).abs() < close
        });
        if repeated && !glyph.text.trim().is_empty() {
            return;
        }
        if let Some(last) = self.glyphs.last_mut()
            && let Some(joined) = accented(last, &glyph)
        {
            *last = joined;
            return;
        }
        self.seen.entry((cx, cy)).or_default().push(self.glyphs.len());
        self.glyphs.push(glyph);
    }
}

/// Normalizes what a font says a glyph means.
fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{fb00}' => out.push_str("ff"),
            '\u{fb01}' => out.push_str("fi"),
            '\u{fb02}' => out.push_str("fl"),
            '\u{fb03}' => out.push_str("ffi"),
            '\u{fb04}' => out.push_str("ffl"),
            '\u{fb05}' | '\u{fb06}' => out.push_str("st"),
            // Bullets of Symbol and Wingdings.
            '\u{f0b7}' | '\u{f0a7}' => out.push('•'),
            '\t' | '\n' | '\r' | '\u{a0}' | '\u{2000}'..='\u{200a}' | '\u{3000}' => out.push(' '),
            '\u{200b}'..='\u{200f}' | '\u{feff}' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// The combining form of an accent that a font draws as a character of its own.
fn combining(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return None };
    Some(match c {
        '`' | '\u{2cb}' => '\u{300}',
        '´' | '\u{2ca}' => '\u{301}',
        '^' | 'ˆ' => '\u{302}',
        '~' | '˜' => '\u{303}',
        '¯' | '\u{2c9}' => '\u{304}',
        '˘' => '\u{306}',
        '˙' => '\u{307}',
        '¨' => '\u{308}',
        '˚' => '\u{30a}',
        '˝' => '\u{30b}',
        'ˇ' => '\u{30c}',
        '¸' => '\u{327}',
        '˛' => '\u{328}',
        c if is_combining_mark(c) => c,
        _ => return None,
    })
}

/// Joins a letter and an accent drawn on top of each other, as older LaTeX fonts do for "ã" or "ç".
fn accented(a: &Glyph, b: &Glyph) -> Option<Glyph> {
    let (letter, accent) = match (combining(&a.text), combining(&b.text)) {
        (Some(mark), None) => (b, mark),
        (None, Some(mark)) => (a, mark),
        _ => return None,
    };
    let mut chars = letter.text.chars();
    let base = match (chars.next()?, chars.next()) {
        ('ı', None) => 'i',
        ('ȷ', None) => 'j',
        (c, None) => c,
        _ => return None,
    };
    let size = a.size.max(b.size);
    if (a.center() - b.center()).abs() > 0.3 * size || (a.y - b.y).abs() > 0.6 * size {
        return None;
    }
    Some(Glyph { text: compose(base, accent)?.to_string(), ..letter.clone() })
}

/// A piece of a line without wide gaps.
#[derive(Debug, Clone)]
struct Segment {
    text: String,
    x0: f64,
    x1: f64,
    y: f64,
    size: f64,
}

/// Joins letters drawn one after the other into segments.
fn segments(glyphs: Vec<Glyph>) -> Vec<Segment> {
    let mut out: Vec<Segment> = vec![];
    let mut previous: Option<Glyph> = None;
    for glyph in glyphs {
        let joined = previous.as_ref().and_then(|p| {
            let size = p.size.max(glyph.size);
            let gap = p.gap_to(&glyph) / size;
            ((p.y - glyph.y).abs() < SAME_LINE * size && (-0.6..CELL).contains(&gap)).then_some(gap)
        });
        match (joined, out.last_mut()) {
            (Some(gap), Some(segment)) => {
                if gap > SPACE && !segment.text.ends_with(' ') && !glyph.text.starts_with(' ') {
                    segment.text.push(' ');
                }
                segment.text.push_str(&glyph.text);
                if !glyph.text.trim().is_empty() {
                    segment.x1 = segment.x1.max(glyph.end());
                    // The line sits where its largest letters are, not where a superscript is.
                    if glyph.size > segment.size * 1.05 {
                        (segment.y, segment.size) = (glyph.y, glyph.size);
                    }
                }
            }
            _ => out.push(Segment { text: glyph.text.clone(), x0: glyph.x, x1: glyph.end(), y: glyph.y, size: glyph.size }),
        }
        previous = Some(glyph);
    }
    out.retain(|s| !s.text.trim().is_empty());
    for segment in &mut out {
        // Trailing spaces were never counted in the width; leading ones hardly matter.
        segment.text.truncate(segment.text.trim_end().len());
    }
    out
}

struct Row {
    y: f64,
    size: f64,
    segments: Vec<Segment>,
}

fn rows(mut segments: Vec<Segment>) -> Vec<Row> {
    segments.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut out: Vec<Row> = vec![];
    for segment in segments {
        match out.last_mut() {
            Some(row) if (segment.y - row.y).abs() < SAME_LINE * row.size.min(segment.size) => {
                row.size = row.size.max(segment.size);
                row.segments.push(segment);
            }
            _ => out.push(Row { y: segment.y, size: segment.size, segments: vec![segment] }),
        }
    }
    for row in &mut out {
        row.segments.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        // Words placed one by one arrive as separate segments.
        let mut merged: Vec<Segment> = vec![];
        for next in std::mem::take(&mut row.segments) {
            match merged.last_mut() {
                Some(last) if next.x0 - last.x1 < 0.8 * next.size.max(last.size) => {
                    let gap = (next.x0 - last.x1) / next.size.max(last.size);
                    if gap > SPACE && !next.text.starts_with(' ') {
                        last.text.push(' ');
                    }
                    last.text.push_str(&next.text);
                    last.x1 = last.x1.max(next.x1);
                    last.size = last.size.max(next.size);
                }
                _ => merged.push(next),
            }
        }
        row.segments = merged;
    }
    out
}

struct Line {
    text: String,
    y: f64,
    size: f64,
    /// First line of a column or of the text around it.
    starts_block: bool,
}

/// Reads rows top to bottom, except where a stretch of them is set in columns of running text:
/// those are read one after the other.
fn layout(segments: Vec<Segment>, out: &mut Vec<Line>) {
    let rows = rows(segments);
    let mut starts_block = true;
    let mut at = 0;
    while at < rows.len() {
        let (end, gutter) = band(&rows[at..]);
        let stretch = &rows[at..at + end];
        at += end;
        if let Some(gutter) = gutter {
            let all = stretch.iter().flat_map(|r| r.segments.iter().cloned());
            let (left, right): (Vec<_>, Vec<_>) = all.partition(|s| s.x1 <= gutter);
            layout(left, out);
            layout(right, out);
            starts_block = true;
            continue;
        }
        for row in stretch {
            let mut text = String::new();
            for (i, segment) in row.segments.iter().enumerate() {
                if i > 0 {
                    text.push('\t');
                }
                text.push_str(segment.text.trim());
            }
            out.push(Line { text, y: row.y, size: row.size, starts_block });
            starts_block = false;
        }
    }
}

/// How many of the first rows belong together, and the x position between their two columns.
fn band(rows: &[Row]) -> (usize, Option<f64>) {
    let min = rows.iter().flat_map(|r| &r.segments).map(|s| s.x0).fold(f64::MAX, f64::min);
    let max = rows.iter().flat_map(|r| &r.segments).map(|s| s.x1).fold(f64::MIN, f64::max);
    // Stretches of x used by some row so far, sorted and disjoint.
    let mut used: Vec<(f64, f64)> = vec![];
    let mut gaps: Vec<(f64, f64)> = vec![];
    let mut end = 0;
    for row in rows {
        let mut merged: Vec<(f64, f64)> = vec![];
        let mut all = used.clone();
        all.extend(row.segments.iter().map(|s| (s.x0, s.x1)));
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (x0, x1) in all {
            match merged.last_mut() {
                Some(last) if x0 - last.1 < 0.9 * row.size => last.1 = last.1.max(x1),
                _ => merged.push((x0, x1)),
            }
        }
        let now: Vec<_> = merged.windows(2).map(|w| (w[0].1, w[1].0)).collect();
        let too_wide = merged.iter().any(|(x0, x1)| x1 - x0 > 0.7 * (max - min));
        if now.is_empty() && (!gaps.is_empty() || too_wide) {
            break;
        }
        (used, gaps) = (merged, now);
        end += 1;
    }
    if end == 0 {
        return (1, None);
    }
    let gutter = gaps.iter().find(|(from, to)| {
        let of = |left: bool| {
            let all = rows[..end].iter().flat_map(|r| &r.segments);
            let side: Vec<&Segment> = all.filter(|s| (s.x1 <= *from + 0.01) == left).collect();
            let width = side.iter().map(|s| s.x1).fold(f64::MIN, f64::max) - side.iter().map(|s| s.x0).fold(f64::MAX, f64::min);
            let mean = side.iter().map(|s| s.x1 - s.x0).sum::<f64>() / side.len().max(1) as f64;
            let size = side.iter().map(|s| s.size).sum::<f64>() / side.len().max(1) as f64;
            // Running text fills its column line after line; table cells are short.
            side.len() >= 3 && mean > 9.0 * size && mean > 0.5 * width
        };
        to > from && of(true) && of(false)
    });
    let Some(&(from, to)) = gutter else { return (end, None) };

    // What stands above or below the columns may fit in the width of one of them. It is set apart
    // by a gap, and below them it has to look different, as a table or a signature does: otherwise
    // it is the rest of a longer first column.
    let gap = |i: usize| rows[i].y - rows[i - 1].y > 1.7 * rows[i].size.min(rows[i - 1].size);
    let on_right = |row: &Row| row.segments.iter().any(|s| s.x0 >= to - 0.01);
    let first = rows[..end].iter().position(on_right).unwrap_or(0);
    if let Some(above) = (1..=first).rev().find(|i| gap(*i)) {
        return (above, None);
    }
    let last = rows[..end].iter().rposition(on_right).unwrap_or(end - 1);
    let fills = |row: &Row| row.segments.iter().any(|s| s.x1 - s.x0 > 0.7 * (from - min));
    let prose = rows[..end].iter().rposition(fills).unwrap_or(0).max(last);
    let end = (prose + 1..end).find(|i| gap(*i)).unwrap_or(end);
    (end, Some((from + to) / 2.0))
}

fn join_lines(lines: &[Line]) -> String {
    let mut pitches: Vec<f64> = lines.windows(2).filter(|w| !w[1].starts_block).map(|w| w[1].y - w[0].y).collect();
    pitches.sort_by(f64::total_cmp);
    let usual = pitches.get(pitches.len() / 2).copied().unwrap_or(0.0);
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        if let Some(previous) = i.checked_sub(1).map(|i| &lines[i]) {
            let pitch = line.y - previous.y;
            let size = line.size.min(previous.size);
            // With only a few lines there is no usual distance to compare with.
            if line.starts_block || (pitch > 1.4 * usual && pitch > 1.5 * size) || (pitches.len() < 3 && pitch > 2.5 * size) {
                out.push('\n');
            }
        }
        let text: String = line.text.nfc().collect();
        // A soft hyphen shows only where the line breaks.
        let text = text.strip_suffix('\u{ad}').map_or(text.clone(), |t| format!("{t}-")).replace('\u{ad}', "");
        out.push_str(&text);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(text: &str, x0: f64, x1: f64, y: f64) -> Segment {
        Segment { text: text.into(), x0, x1, y, size: 10.0 }
    }
    fn read(segments: Vec<Segment>) -> String {
        let mut lines = vec![];
        layout(segments, &mut lines);
        join_lines(&lines)
    }

    #[test]
    fn columns_are_read_one_after_the_other() {
        let mut page = vec![segment("A title across both columns", 50.0, 500.0, 50.0)];
        for i in 0..5 {
            let y = 80.0 + 12.0 * f64::from(i);
            page.push(segment(&format!("right {i}"), 300.0, 500.0, y + 3.0));
            page.push(segment(&format!("left {i}"), 50.0, 280.0, y));
        }
        page.push(segment("A footer across both", 50.0, 450.0, 200.0));
        let text = read(page);
        let order: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(order[0], "A title across both columns");
        assert_eq!(order[1..6], ["left 0", "left 1", "left 2", "left 3", "left 4"]);
        assert_eq!(order[6..11], ["right 0", "right 1", "right 2", "right 3", "right 4"]);
        assert_eq!(order[11], "A footer across both");
    }

    #[test]
    fn what_follows_the_columns_is_read_after_them() {
        let column = |x: f64, name: &str, lines: u8| -> Vec<Segment> {
            (0..lines).map(|i| segment(&format!("{name} {i}"), x, x + 220.0, 80.0 + 12.0 * f64::from(i))).collect()
        };
        let mut page = [column(50.0, "left", 6), column(300.0, "right", 4)].concat();
        page.push(segment("Item", 50.0, 80.0, 170.0));
        page.push(segment("Price", 120.0, 150.0, 170.0));
        page.push(segment("Above", 50.0, 90.0, 40.0));
        let text = read(page);
        let order: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(order[..2], ["Above", "left 0"]);
        assert_eq!(order[6..], ["left 5", "right 0", "right 1", "right 2", "right 3", "Item\tPrice"]);
    }

    #[test]
    fn tables_are_read_row_by_row() {
        let rows = [("Item", "Price"), ("Pen", "1.50"), ("Ink", "7.00"), ("Pad", "3.20")];
        let cells = rows.iter().zip(0..).flat_map(|((a, b), i)| {
            let y = 100.0 + 12.0 * f64::from(i);
            [segment(a, 50.0, 80.0, y), segment(b, 300.0, 330.0, y)]
        });
        assert_eq!(read(cells.collect()), "Item\tPrice\nPen\t1.50\nInk\t7.00\nPad\t3.20\n");
    }

    #[test]
    fn overlapping_accents_become_letters() {
        let glyph = |text: &str, x: f64, w: f64| Glyph { text: text.into(), x, ends: [x + w; 2], y: 0.0, size: 10.0 };
        assert_eq!(accented(&glyph("˜", 0.2, 5.0), &glyph("a", 0.0, 5.0)).unwrap().text, "ã");
        assert_eq!(accented(&glyph("c", 0.0, 4.5), &glyph("¸", 0.1, 4.5)).unwrap().text, "ç");
        assert_eq!(accented(&glyph("´", 0.0, 5.0), &glyph("ı", 1.0, 2.8)).unwrap().text, "í");
        assert!(accented(&glyph("~", 0.0, 5.0), &glyph("a", 5.0, 5.0)).is_none(), "side by side stays as typed");
    }
}
