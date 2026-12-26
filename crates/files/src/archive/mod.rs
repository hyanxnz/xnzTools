//! Creating and extracting archives.

mod create;
mod extract;
#[cfg(test)]
mod tests;
mod unpack;

use xnz_core::{Category, FileKind, Param, Produces, Registry, ToolSpec};

const ARCHIVE_SUFFIX: &str = "-archive";

pub fn register(r: &mut Registry) {
    let c = Category::Files;
    let params = vec![
        Param::select("format", &["zip", "7z", "tar.gz", "tar.zst", "tar.xz"], "zip"),
        Param::select("level", &["fast", "balanced", "best"], "balanced"),
        Param::password("password").when("format", &["zip", "7z"]),
        Param::bool("skip_unreadable", false).advanced(),
    ];
    let kinds = &[FileKind::Any, FileKind::Folder];
    let spec = ToolSpec::collect("files.archive", c, kinds, Produces::Kind(FileKind::Archive)).suffix(ARCHIVE_SUFFIX);
    r.collect(spec.params(params), create::run);

    let spec = ToolSpec::each("files.extract", c, &[FileKind::Archive], Produces::Kind(FileKind::Folder)).suffix("-extracted");
    r.each(spec.params(vec![Param::password("password")]), extract::run);
}
