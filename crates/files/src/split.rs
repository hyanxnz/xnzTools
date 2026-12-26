//! Cuts a file into numbered parts and puts them back together, with checksums to prove it.

use crate::checksum::{Line, parse_sums};
use crate::fsx::{self, name_of};
use crate::hashing::{Algorithm, Hasher, read_blocks};
use crate::walk::list;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use xnz_core::kind::ext_of;
use xnz_core::names::path_key;
use xnz_core::output::collect_name;
use xnz_core::{
    Category, Cost, Ctx, Error, ErrorCode, FileKind, Note, Outcome, Param, Params, Produces, Registry, Result, ToolSpec,
};

/// What `.001` numbering allows.
const MAX_PARTS: u64 = 999;
const SIDECAR: &str = "sha256";
const JOINED: &str = "-joined";

pub fn register(r: &mut Registry) {
    let c = Category::Files;
    let any = &[FileKind::Any];
    let params = vec![Param::size("part_size", 100_000_000)];
    r.each(ToolSpec::each("files.split", c, any, Produces::Kind(FileKind::Any)).cost(Cost::Io).params(params), split);
    let spec = ToolSpec::collect("files.join", c, any, Produces::Kind(FileKind::Any));
    r.collect(spec.suffix(JOINED).cost(Cost::Io), join);
}

fn split(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let part_size = p.u64("part_size");
    if part_size == 0 {
        return Err(Error::param("part_size", "must be more than zero"));
    }
    let mut source = fsx::open_named(input)?;
    let size = source.metadata()?.len();
    let parts = size.div_ceil(part_size);
    if parts < 2 {
        return Err(Error::new(ErrorCode::NothingToDo, "the file already fits in one part"));
    }
    if parts > MAX_PARTS {
        let least = size.div_ceil(MAX_PARTS);
        return Err(Error::param("part_size", format!("{parts} parts; the limit is {MAX_PARTS}, use at least {least} bytes")));
    }
    let ext = ext_of(input);
    let name = if ext.is_empty() { ctx.name().to_string() } else { format!("{}.{ext}", ctx.name()) };
    let dir = ctx.output_dir("-parts")?;
    let mut whole = Hasher::new(Algorithm::Sha256);
    let mut sums = vec![];
    let mut outputs = vec![];
    let mut done = 0u64;
    for n in 1..=parts {
        let part = format!("{name}.{n:03}");
        let path = dir.join(&part);
        let mut w = BufWriter::new(File::create(&path)?);
        let mut hash = Hasher::new(Algorithm::Sha256);
        let wanted = part_size.min(size - done);
        let got = read_blocks(&mut (&mut source).take(wanted), |b| {
            w.write_all(b)?;
            rayon::join(|| hash.update(b), || whole.update(b));
            done += b.len() as u64;
            ctx.progress(done as f32 / size as f32);
            ctx.check()
        })?;
        if got != wanted {
            return Err(Error::input("the file changed while it was being read"));
        }
        w.flush()?;
        sums.push(format!("{}  {part}\n", hash.finish()));
        outputs.push(path);
    }
    // The whole file comes first, so `sha256sum -c` checks the parts now and the result after joining.
    sums.insert(0, format!("{}  {name}\n", whole.finish()));
    let sidecar = dir.join(format!("{name}.{SIDECAR}"));
    std::fs::write(&sidecar, sums.concat())?;
    outputs.push(sidecar);
    Ok(Outcome::files(outputs).with_note(Note::new("split_parts").arg("count", parts)))
}

/// `video.mp4.007` → (`video.mp4`, 7).
fn part_of(path: &Path) -> Option<(String, u64)> {
    let name = name_of(path);
    let (base, n) = name.rsplit_once('.')?;
    if base.is_empty() || n.len() < 3 || n.len() > 6 || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((base.into(), n.parse().ok()?))
}

/// Works from any one part: the others are looked up beside it.
fn join(ctx: &Ctx, inputs: &[PathBuf], _: &Params) -> Result<Outcome> {
    let mut base: Option<String> = None;
    let mut parts: BTreeMap<u64, PathBuf> = BTreeMap::new();
    for i in inputs.iter().filter(|i| ext_of(i) != SIDECAR) {
        let (b, n) =
            part_of(i).ok_or_else(|| Error::input(format!("`{}` is not a numbered part like video.mp4.001", name_of(i))))?;
        if base.as_ref().is_some_and(|x| !x.eq_ignore_ascii_case(&b)) {
            return Err(Error::input("these parts belong to different files; join one at a time"));
        }
        base.get_or_insert(b);
        if parts.insert(n, i.clone()).is_some_and(|old| path_key(&old) != path_key(i)) {
            return Err(Error::input(format!("part {n} was given twice")));
        }
    }
    let base = base.ok_or_else(|| Error::input("no numbered parts like video.mp4.001"))?;
    let folder = inputs[0].parent().unwrap_or(Path::new("."));
    let mut sidecar = inputs.iter().find(|i| ext_of(i) == SIDECAR).cloned();
    for e in list(folder).map_err(|e| fsx::at(folder, e))?.0 {
        if let Some((_, n)) = part_of(&e.path).filter(|(b, _)| b.to_lowercase() == base.to_lowercase()) {
            parts.entry(n).or_insert(e.path);
        } else if sidecar.is_none() && e.name().to_lowercase() == format!("{base}.{SIDECAR}").to_lowercase() {
            sidecar = Some(e.path);
        }
    }

    let sums = sidecar.map(|s| parse_sums(&s)).transpose()?.unwrap_or_default();
    let listed = sums
        .iter()
        .filter_map(|l| part_of(Path::new(&l.name)).filter(|(b, _)| b.eq_ignore_ascii_case(&base)))
        .map(|(_, n)| n)
        .max();
    // Some programs count from zero.
    let first = parts.keys().next().copied().unwrap_or(1).min(1);
    let last = parts.keys().last().copied().unwrap_or(1).max(listed.unwrap_or(0));
    if let Some(n) = (first..=last).find(|n| !parts.contains_key(n)) {
        return Err(Error::new(ErrorCode::NotFound, format!("part {base}.{n:03} is missing")));
    }
    let sizes = parts.values().map(|p| Ok(fsx::lstat(p).map_err(|e| fsx::at(p, e))?.len())).collect::<Result<Vec<u64>>>()?;
    let total: u64 = sizes.iter().sum();
    let (tail, body) = sizes.split_last().ok_or_else(|| Error::internal("no parts"))?;
    if body.windows(2).any(|w| w[0] != w[1]) || body.first().is_some_and(|b| tail > b) {
        return Err(Error::corrupt("the parts have uneven sizes; one of them is incomplete"));
    }

    let name = if ctx.name() == collect_name(&inputs[0], JOINED) {
        base.clone()
    } else {
        match ext_of(Path::new(&base)) {
            e if e.is_empty() => ctx.name().to_string(),
            e => format!("{}.{e}", ctx.name()),
        }
    };
    let out = ctx.output_named(&name);
    let mut w = BufWriter::new(File::create(&out)?);
    let expected = |name: &str| sums.iter().find(|l| l.name.eq_ignore_ascii_case(name)).map(|l: &Line| l.hash.as_str());
    let mut whole = Hasher::new(Algorithm::Sha256);
    let mut done = 0u64;
    for path in parts.values() {
        let mut f = fsx::open_named(path)?;
        let mut hash = Hasher::new(Algorithm::Sha256);
        read_blocks(&mut f, |b| {
            w.write_all(b)?;
            rayon::join(|| hash.update(b), || whole.update(b));
            done += b.len() as u64;
            ctx.progress(done as f32 / total.max(1) as f32);
            ctx.check()
        })?;
        // Checked per part so the message can say which one to download again.
        if expected(&name_of(path)).is_some_and(|h| h != hash.finish()) {
            return Err(Error::corrupt(format!("`{}` is damaged", name_of(path))));
        }
    }
    w.flush()?;
    let verified = match expected(&base) {
        Some(h) if h != whole.finish() => return Err(Error::corrupt("the joined file does not match its checksum")),
        found => found.is_some(),
    };
    Ok(Outcome::file(out)
        .with_note(Note::new(if verified { "joined_verified" } else { "joined_unverified" }).arg("count", parts.len())))
}
