//! Tools that take pages apart and put them together: merge, split, extract, organize, rotate.

use crate::assemble::{Builder, Source};
use crate::compress::dedupe;
use crate::doc::{Pdf, in_page_tree, map_err, note_decrypted, save};
use crate::geometry::PageBox;
use crate::outline::{Bookmark, Target, remap};
use lopdf::{Document, Object, ObjectId};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use xnz_core::names::stem_of;
use xnz_core::params::parse_pages;
use xnz_core::{Category, Ctx, Error, ErrorCode, FileKind, Outcome, Param, Params, Produces, Registry, Result, ToolSpec};

pub fn register(r: &mut Registry) {
    let each = |id| ToolSpec::each(id, Category::Pdf, &[FileKind::Pdf], Produces::Same);
    let password = || Param::password("password").advanced();
    r.collect(
        ToolSpec::collect("pdf.merge", Category::Pdf, &[FileKind::Pdf], Produces::Same)
            .suffix("-merged")
            .min_inputs(2)
            .params(vec![Param::bool("bookmarks", true), password()]),
        merge,
    );
    r.each(
        each("pdf.split").suffix("-split").params(vec![
            Param::select("mode", &["each_page", "every", "ranges", "max_size"], "each_page"),
            Param::int("every", 1, 10_000, 2).when("mode", &["every"]),
            Param::text("ranges", "").required().when("mode", &["ranges"]),
            Param::size("max_size", 10_000_000).when("mode", &["max_size"]),
            password(),
        ]),
        split,
    );
    r.each(
        each("pdf.extract").suffix("-pages").params(vec![
            Param::select("mode", &["keep", "remove"], "keep"),
            Param::pages("pages").required(),
            password(),
        ]),
        extract,
    );
    r.each(
        each("pdf.organize").suffix("-organized").own_screen().params(vec![Param::text("plan", "").required(), password()]),
        organize,
    );
    r.each(
        each("pdf.rotate").suffix("-rotated").live_preview().params(vec![
            Param::select("angle", &["90", "180", "270"], "90"),
            Param::pages("pages"),
            password(),
        ]),
        rotate,
    );
}

/// Says which of several files a problem is about.
fn about(path: &Path) -> impl Fn(Error) -> Error {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    move |mut e| {
        e.detail = format!("{name}: {}", e.detail);
        e
    }
}

fn merge(ctx: &Ctx, inputs: &[PathBuf], p: &Params) -> Result<Outcome> {
    let mut merged = Builder::default();
    let mut encrypted = false;
    for (i, path) in inputs.iter().enumerate() {
        ctx.step(i, inputs.len() + 1)?;
        let _memory = ctx.reserve(2 * std::fs::metadata(path)?.len());
        let source = Source::new(Pdf::open(path, p.opt_str("password")).map_err(about(path))?);
        let all: Vec<usize> = (0..source.pdf.pages.len()).collect();
        let start = merged.append(&source, &all).map_err(about(path))?;
        merged.add_attachments(&source);
        if p.bool("bookmarks") {
            merged.bookmarks.push(Bookmark {
                title: lopdf::text_string(&stem_of(path)),
                target: Some(Target { page: start, view: vec!["Fit".into()] }),
                open: false,
                look: vec![],
                children: remap(source.bookmarks.clone(), &|page| Some(start + page)),
            });
        } else {
            merged.keep_bookmarks(&source, &all, start);
        }
        encrypted |= source.pdf.doc.was_encrypted();
    }
    ctx.step(inputs.len(), inputs.len() + 1)?;
    let mut doc = merged.finish()?;
    // Files from the same origin tend to embed the same fonts and logos.
    dedupe(&mut doc);
    let out = ctx.output("pdf");
    save(&mut doc, &out)?;
    Ok(note_decrypted(Outcome::file(out), encrypted))
}

/// A new document with only the given pages of the source.
fn subset(source: &Source, pages: &[usize], attachments: bool) -> Result<Document> {
    let mut part = Builder::default();
    part.describe_like(source, attachments);
    let start = part.append(source, pages)?;
    part.keep_bookmarks(source, pages, start);
    part.finish()
}

fn split(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let source = Source::new(Pdf::input(ctx, input, p)?);
    let total = source.pdf.pages.len();
    let all: Vec<usize> = (0..total).collect();
    let mode = p.str("mode");
    let mut parts: Vec<(Option<String>, Vec<usize>)> = match mode {
        "ranges" => ranges(p.str("ranges"), total)?.into_iter().map(|(label, pages)| (Some(label), pages)).collect(),
        "every" => all.chunks(p.int("every").max(1) as usize).map(|c| (None, c.to_vec())).collect(),
        "max_size" => by_size(&source, p.u64("max_size"))?.into_iter().map(|pages| (None, pages)).collect(),
        _ => all.iter().map(|page| (None, vec![*page])).collect(),
    };
    if parts.len() == 1 && parts[0].1 == all {
        return Err(Error::new(ErrorCode::NothingToDo, "these options would leave the document in one piece"));
    }

    let dir = ctx.output_dir("")?;
    let digits = parts.len().to_string().len();
    let limit = if mode == "max_size" { p.u64("max_size") } else { u64::MAX };
    let mut outputs: Vec<PathBuf> = vec![];
    // Parts are taken from the back so that one found too big can be replaced by its two halves.
    parts.reverse();
    let mut done = 0;
    while let Some((label, pages)) = parts.pop() {
        ctx.step(done, total.max(done + 1))?;
        let label = label.unwrap_or_else(|| format!("{:0digits$}", outputs.len() + 1));
        let mut path = dir.join(xnz_core::names::sanitize(&format!("{}-{label}.pdf", ctx.name())));
        path = xnz_core::names::next_free(&path, |p| p.exists());
        save(&mut subset(&source, &pages, false)?, &path)?;
        if std::fs::metadata(&path)?.len() > limit {
            std::fs::remove_file(&path)?;
            if let [page] = pages[..] {
                let why = format!("page {} alone is larger than the maximum size", page + 1);
                return Err(Error::new(ErrorCode::Unreachable, why));
            }
            let (first, second) = pages.split_at(pages.len() / 2);
            parts.push((None, second.to_vec()));
            parts.push((None, first.to_vec()));
            continue;
        }
        done += pages.len();
        outputs.push(path);
    }
    Ok(source.pdf.noted(Outcome::files(outputs)))
}

/// `1-3; 4-6, 9` gives two files. Without a `;`, every item separated by commas is a file.
fn ranges(text: &str, total: usize) -> Result<Vec<(String, Vec<usize>)>> {
    let separator = if text.contains([';', '\n']) { &[';', '\n'][..] } else { &[','][..] };
    let items = text.split(separator).map(str::trim).filter(|s| !s.is_empty());
    let parse = |item: &str| {
        let pages = parse_pages(item, total).map_err(|e| Error::param("ranges", e))?;
        let mut label: String = item.split_whitespace().collect::<Vec<_>>().join("");
        if label.len() > 40 {
            label = format!("{}...", &label[..40]);
        }
        Ok((label, pages))
    };
    let out: Vec<_> = items.map(parse).collect::<Result<_>>()?;
    if out.is_empty() { Err(Error::param("ranges", "no pages selected")) } else { Ok(out) }
}

/// Groups consecutive pages so that each group should stay below `limit` once saved.
fn by_size(source: &Source, limit: u64) -> Result<Vec<Vec<usize>>> {
    // Header, cross-reference table and document properties.
    const FIXED: u64 = 1_500;
    if limit < 10_000 {
        return Err(Error::param("max_size", "must be at least 10 KB"));
    }
    let doc = &source.pdf.doc;
    let mut parts: Vec<Vec<usize>> = vec![];
    let (mut current, mut used, mut size) = (vec![], HashSet::new(), FIXED);
    for (index, id) in source.pdf.pages.iter().enumerate() {
        let objects = reachable(doc, *id);
        let cost = |used: &HashSet<ObjectId>| objects.iter().filter(|(id, _)| !used.contains(id)).map(|(_, s)| s).sum::<u64>();
        let mut added = cost(&used);
        if !current.is_empty() && size + added > limit {
            parts.push(std::mem::take(&mut current));
            used.clear();
            size = FIXED;
            added = cost(&used);
        }
        size += added;
        used.extend(objects.iter().map(|(id, _)| *id));
        current.push(index);
    }
    parts.push(current);
    Ok(parts)
}

/// Objects a page needs, with the space each takes in the file.
fn reachable(doc: &Document, page: ObjectId) -> Vec<(ObjectId, u64)> {
    fn scan(obj: &Object, refs: &mut Vec<ObjectId>) -> u64 {
        match obj {
            Object::Reference(id) => {
                refs.push(*id);
                8
            }
            Object::Array(a) => 2 + a.iter().map(|o| scan(o, refs) + 1).sum::<u64>(),
            Object::Dictionary(d) => 4 + d.iter().map(|(k, v)| k.len() as u64 + 2 + scan(v, refs)).sum::<u64>(),
            Object::Stream(s) => {
                let dict: u64 = s.dict.iter().map(|(k, v)| k.len() as u64 + 2 + scan(v, refs)).sum();
                s.content.len() as u64 + dict + 60
            }
            Object::String(s, _) => s.len() as u64 + 2,
            Object::Name(n) => n.len() as u64 + 1,
            _ => 5,
        }
    }
    let (mut out, mut seen, mut queue) = (vec![], HashSet::from([page]), vec![page]);
    while let Some(id) = queue.pop() {
        let Ok(object) = doc.get_object(id) else { continue };
        if id != page && object.as_dict().is_ok_and(in_page_tree) {
            continue;
        }
        let mut refs = vec![];
        let size = scan(object, &mut refs);
        // Everything but streams is packed into compressed object streams.
        out.push((id, if matches!(object, Object::Stream(_)) { size } else { size / 2 + 8 }));
        queue.extend(refs.into_iter().filter(|r| seen.insert(*r)));
    }
    out
}

fn extract(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let source = Source::new(Pdf::input(ctx, input, p)?);
    let total = source.pdf.pages.len();
    let mut pages = p.pages("pages", total)?;
    if p.str("mode") == "remove" {
        let removed: HashSet<usize> = pages.into_iter().collect();
        pages = (0..total).filter(|i| !removed.contains(i)).collect();
        if pages.is_empty() {
            return Err(Error::param("pages", "this would remove every page"));
        }
    }
    let out = ctx.output("pdf");
    save(&mut subset(&source, &pages, true)?, &out)?;
    Ok(source.pdf.noted(Outcome::file(out)))
}

#[derive(Debug, PartialEq)]
enum Step {
    Page { index: usize, turn: i64 },
    Blank,
}

/// `3, 1@90, 2-4, blank`: the pages of the result, each optionally turned clockwise.
fn parse_plan(plan: &str, total: usize) -> Result<Vec<Step>> {
    const MAX_PAGES: usize = 100_000;
    let bad = |why: String| Error::param("plan", why);
    let mut steps = vec![];
    for item in plan.split([',', ';', '\n']).map(str::trim).filter(|s| !s.is_empty()) {
        if item.eq_ignore_ascii_case("blank") {
            steps.push(Step::Blank);
            continue;
        }
        let (pages, turn) = item.split_once('@').unwrap_or((item, "0"));
        let turn = turn.trim().parse::<i64>().ok().filter(|t| t % 90 == 0);
        let turn = turn.ok_or_else(|| bad(format!("`{item}`: pages turn in steps of 90")))?.rem_euclid(360);
        let pages = parse_pages(pages, total).map_err(bad)?;
        steps.extend(pages.into_iter().map(|index| Step::Page { index, turn }));
        if steps.len() > MAX_PAGES {
            return Err(bad("too many pages".into()));
        }
    }
    if steps.is_empty() { Err(bad("no pages selected".into())) } else { Ok(steps) }
}

fn organize(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let source = Source::new(Pdf::input(ctx, input, p)?);
    let steps = parse_plan(p.str("plan"), source.pdf.pages.len())?;
    let wanted: Vec<usize> =
        steps.iter().filter_map(|s| if let Step::Page { index, .. } = s { Some(*index) } else { None }).collect();
    if wanted.is_empty() {
        return Err(Error::param("plan", "at least one page must be kept"));
    }

    let mut result = Builder::default();
    result.describe_like(&source, true);
    result.append(&source, &wanted)?;
    ctx.step(1, 2)?;
    let mut copied = std::mem::take(&mut result.pages).into_iter();
    // A leading blank page takes the size of the page that follows it.
    let (mut size, mut positions) = (PageBox::of(&source.pdf.doc, source.pdf.page(wanted[0])?).size(), vec![]);
    for step in &steps {
        match step {
            Step::Blank => result.blank(size.0, size.1),
            Step::Page { index, turn: by } => {
                let Some(id) = copied.next() else { break };
                size = turn(&mut result.doc, id, *by)?.size();
                positions.push((*index, result.pages.len()));
                result.pages.push(id);
            }
        }
    }
    let position = |page: usize| positions.iter().find(|(index, _)| *index == page).map(|(_, at)| *at);
    result.bookmarks = remap(source.bookmarks.clone(), &position);
    let out = ctx.output("pdf");
    save(&mut result.finish()?, &out)?;
    Ok(source.pdf.noted(Outcome::file(out)))
}

/// Turns a page clockwise from however it is displayed now.
fn turn(doc: &mut Document, page: ObjectId, by: i64) -> Result<PageBox> {
    let mut shown = PageBox::of(doc, doc.get_dictionary(page).map_err(map_err)?);
    shown.rotate = (shown.rotate + by).rem_euclid(360);
    doc.get_dictionary_mut(page).map_err(map_err)?.set("Rotate", shown.rotate);
    Ok(shown)
}

fn rotate(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let mut pdf = Pdf::input(ctx, input, p)?;
    let by = p.str("angle").parse().map_err(|_| Error::param("angle", "not a number"))?;
    let pages: HashSet<usize> = p.pages("pages", pdf.pages.len())?.into_iter().collect();
    for index in pages {
        let id = pdf.pages[index];
        turn(&mut pdf.doc, id, by)?;
    }
    pdf.deliver(ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans() {
        let page = |index, turn| Step::Page { index, turn };
        assert_eq!(parse_plan("3, 1@90, 2, blank", 3).unwrap(), [page(2, 0), page(0, 90), page(1, 0), Step::Blank]);
        assert_eq!(parse_plan("1-2@-90", 3).unwrap(), [page(0, 270), page(1, 270)]);
        for bad in ["", "9", "1@45", "1@x", "blanc", ","] {
            assert_eq!(parse_plan(bad, 3).unwrap_err().param.as_deref(), Some("plan"), "{bad}");
        }
    }

    #[test]
    fn split_ranges() {
        let parsed = ranges("1 - 2; 3, 5", 5).unwrap();
        assert_eq!(parsed, [("1-2".to_owned(), vec![0, 1]), ("3,5".to_owned(), vec![2, 4])]);
        assert_eq!(ranges("1-2, 4", 5).unwrap().len(), 2);
        assert!(ranges(" ; ", 5).is_err());
        assert!(ranges("6", 5).is_err());
    }
}
