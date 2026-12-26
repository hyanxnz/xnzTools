//! Smart Drop: what a person probably wants to do with the files they just dropped.

use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use xnz_core::kind::ext_of;
use xnz_core::{FileKind, Registry};

const MAX: usize = 9;
/// Entries looked at inside a dropped folder. Enough to tell what it holds, quick on any disk.
const PEEK: usize = 3000;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Suggestion {
    pub tool: &'static str,
    pub params: Value,
    /// Translation key saying why this comes first, e.g. `suggest.heic`.
    pub reason: Option<&'static str>,
}

/// What was dropped, reduced to what the rules look at.
#[derive(Default)]
struct Scene {
    kinds: HashMap<FileKind, usize>,
    exts: HashMap<String, usize>,
    largest: HashMap<FileKind, u64>,
    folders: usize,
    files: usize,
}

impl Scene {
    fn look(paths: &[PathBuf]) -> Self {
        let mut s = Self::default();
        for p in paths {
            if p.is_dir() {
                s.folders += 1;
                for e in
                    walkdir::WalkDir::new(p).max_depth(6).into_iter().flatten().take(PEEK).filter(|e| e.file_type().is_file())
                {
                    s.add(e.path(), e.metadata().map_or(0, |m| m.len()), true);
                }
            } else {
                s.add(p, std::fs::metadata(p).map_or(0, |m| m.len()), false);
                s.files += 1;
            }
        }
        s
    }
    /// Inside folders the extension is trusted; reading thousands of headers would be slow.
    fn add(&mut self, p: &Path, size: u64, by_name: bool) {
        let ext = ext_of(p);
        let kind = if by_name { FileKind::from_ext(&ext) } else { FileKind::detect(p) };
        *self.kinds.entry(kind).or_default() += 1;
        *self.exts.entry(ext).or_default() += 1;
        let top = self.largest.entry(kind).or_default();
        *top = size.max(*top);
    }
    fn count(&self, k: FileKind) -> usize {
        self.kinds.get(&k).copied().unwrap_or(0)
    }
    fn has(&self, exts: &[&str]) -> bool {
        exts.iter().any(|e| self.exts.contains_key(*e))
    }
    fn big(&self, k: FileKind, over: u64) -> bool {
        self.largest.get(&k).is_some_and(|s| *s > over)
    }
}

#[derive(Default)]
struct Ideas(Vec<(i32, Suggestion)>);

impl Ideas {
    fn add(&mut self, score: i32, tool: &'static str) {
        self.with(score, tool, json!({}), None);
    }
    fn why(&mut self, score: i32, tool: &'static str, params: Value, reason: &'static str) {
        self.with(score, tool, params, Some(reason));
    }
    fn with(&mut self, score: i32, tool: &'static str, params: Value, reason: Option<&'static str>) {
        self.0.push((score, Suggestion { tool, params, reason }));
    }
}

/// Ranks tools for these files. `recents` nudges what this person actually uses towards the top.
pub fn suggest(registry: &Registry, paths: &[PathBuf], recents: &[String]) -> Vec<Suggestion> {
    let s = Scene::look(paths);
    let mut out = Ideas::default();
    images(&s, &mut out);
    media(&s, &mut out);
    documents(&s, &mut out);
    files(&s, paths, &mut out);

    let mut list = out.0;
    for (score, idea) in &mut list {
        if let Some(i) = recents.iter().position(|r| r == idea.tool) {
            *score += 12 - i as i32;
        }
    }
    list.sort_by_key(|(score, _)| -score);
    let mut seen = std::collections::HashSet::new();
    list.into_iter().map(|(_, i)| i).filter(|i| registry.find(i.tool).is_some() && seen.insert(i.tool)).take(MAX).collect()
}

fn images(s: &Scene, out: &mut Ideas) {
    use FileKind::{Image, Svg};
    let n = s.count(Image);
    if n > 0 {
        if s.has(&["heic", "heif"]) {
            out.why(100, "image.convert", json!({"format": "jpg"}), "suggest.heic");
        } else if s.has(&["bmp", "tiff", "tif"]) {
            out.why(90, "image.convert", json!({"format": "png"}), "suggest.heavy_format");
        }
        if s.big(Image, 1_000_000) {
            out.why(85, "image.compress", json!({"mode": "max_size", "max_size": 1_000_000}), "suggest.big_image");
        }
        out.add(80, "image.compress");
        out.add(76, "image.convert");
        out.add(74, "image.resize");
        out.add(58, "image.platform");
        out.add(50, "image.strip");
        if n == 1 && s.files == 1 {
            out.add(64, "image.crop");
            out.add(62, "image.ocr");
            out.add(40, "general.scan");
            out.add(38, "image.palette");
        } else {
            out.add(66, "pdf.from_images");
            out.add(44, "image.sheet");
        }
        if n == 2 && s.files == 2 {
            out.add(68, "image.compare");
        }
    }
    if s.count(Svg) > 0 {
        out.add(82, "svg.optimize");
        out.add(80, "svg.render");
    }
}

fn media(s: &Scene, out: &mut Ideas) {
    use FileKind::{Audio, Video};
    let n = s.count(Video);
    if n > 0 {
        if s.big(Video, 20_000_000) {
            out.why(88, "video.platform", json!({"platform": "discord_free"}), "suggest.big_video");
        }
        out.add(82, "video.compress");
        out.add(if s.has(&["mkv", "avi", "wmv", "flv", "mov", "ts"]) { 86 } else { 70 }, "video.convert");
        out.add(68, "video.audio");
        out.add(50, "video.platform");
        if n == 1 {
            out.add(74, "video.trim");
            out.add(60, "video.gif");
        } else {
            out.add(76, "video.join");
        }
    }
    let n = s.count(Audio);
    if n > 0 {
        if s.has(&["wav", "flac", "aiff"]) {
            out.why(86, "audio.convert", json!({"format": "mp3"}), "suggest.lossless_audio");
        }
        out.add(80, "audio.convert");
        out.add(70, "audio.normalize");
        out.add(52, "audio.tags");
        out.add(if n == 1 { 76 } else { 40 }, "audio.trim");
        if n > 1 {
            out.add(74, "audio.join");
        }
    }
}

fn documents(s: &Scene, out: &mut Ideas) {
    use FileKind::{Pdf, Text};
    let n = s.count(Pdf);
    if n > 0 {
        if n > 1 {
            out.add(92, "pdf.merge");
        }
        out.add(if s.big(Pdf, 2_000_000) { 88 } else { 60 }, "pdf.compress");
        out.add(70, "pdf.to_images");
        out.add(66, "pdf.text");
        if n == 1 {
            out.add(84, "pdf.organize");
            out.add(78, "pdf.split");
            out.add(48, "pdf.ocr");
        }
        out.add(46, "pdf.protect");
    }
    let n = s.count(Text);
    if n > 0 && s.folders == 0 {
        if n == 2 && s.files == 2 {
            out.add(90, "files.compare");
        }
        if n == 1 {
            for (exts, tool) in [
                (&["json"][..], "dev.json"),
                (&["csv", "tsv"], "dev.csv"),
                (&["md", "markdown"], "dev.markdown"),
                (&["xml", "html", "htm"], "dev.xml"),
                (&["sql"], "dev.sql"),
                (&["yaml", "yml", "toml"], "dev.data"),
            ] {
                if s.has(exts) {
                    out.add(88, tool);
                }
            }
            out.add(50, "text.stats");
        }
        out.add(56, "files.encoding");
    }
}

fn files(s: &Scene, paths: &[PathBuf], out: &mut Ideas) {
    if s.count(FileKind::Archive) > 0 {
        out.add(94, "files.extract");
    }
    if s.folders > 0 {
        if s.folders == 2 && paths.len() == 2 {
            out.add(98, "files.compare_folders");
        }
        out.add(72, "files.disk_usage");
        out.add(69, "files.duplicates");
        out.add(67, "files.organize");
        out.add(64, "files.rename");
        out.add(63, "files.archive");
        out.add(42, "files.empty");
    }
    if s.files > 1 {
        out.add(65, "files.rename");
        out.add(55, "files.archive");
    }
    if s.files > 0 {
        out.add(30, "files.archive");
        out.add(28, "files.checksum");
        out.add(26, "files.encrypt");
        out.add(20, "files.info");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn top(names: &[&str]) -> Vec<&'static str> {
        let d = tempfile::tempdir().unwrap();
        let paths: Vec<_> = names
            .iter()
            .map(|n| {
                let p = d.path().join(n);
                if n.ends_with('/') {
                    std::fs::create_dir(&p).unwrap()
                } else {
                    std::fs::write(&p, b"x").unwrap()
                }
                p
            })
            .collect();
        suggest(&crate::registry(), &paths, &[]).into_iter().map(|s| s.tool).collect()
    }

    #[test]
    fn puts_the_obvious_tool_first() {
        assert_eq!(top(&["a.pdf", "b.pdf"])[0], "pdf.merge");
        assert_eq!(top(&["pacote.zip"])[0], "files.extract");
        assert_eq!(top(&["IMG_01.heic"])[0], "image.convert");
        assert_eq!(top(&["a.png"])[0], "image.compress");
        assert_eq!(top(&["dados.json"])[0], "dev.json");
        assert_eq!(top(&["a/", "b/"])[0], "files.compare_folders");
        assert!(!top(&["desconhecido.xyz"]).is_empty());
    }

    #[test]
    fn habits_break_ties_and_every_tool_exists() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.png");
        std::fs::write(&p, b"x").unwrap();
        let r = crate::registry();
        let paths = [p];
        let used = suggest(&r, &paths, &["image.resize".into()]);
        assert_eq!(used[0].tool, "image.resize");
        for s in suggest(&r, &paths, &[]) {
            let params = s.params.as_object().unwrap();
            assert!(xnz_core::Params::resolve(&r.get(s.tool).unwrap().spec.params, params).is_ok(), "{}", s.tool);
        }
    }

    /// A typo in a rule would silently drop the suggestion.
    #[test]
    fn rules_only_name_real_tools() {
        let r = crate::registry();
        for line in include_str!("suggest.rs").lines().take_while(|l| !l.contains("mod tests")) {
            for word in line.split('"').skip(1).step_by(2).filter(|w| w.contains('.') && !w.starts_with("suggest.")) {
                assert!(r.find(word).is_some(), "unknown tool `{word}`");
            }
        }
    }
}
