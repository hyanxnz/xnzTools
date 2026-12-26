//! File and folder tools for xnzTools.
//!
//! Nothing here deletes for good: removals go to the recycle bin, and moves are planned, shown,
//! journaled and undoable (see [`moves`]).

mod archive;
mod base64_file;
mod checksum;
mod compare;
mod crypt;
mod duplicates;
mod empty;
mod encoding;
mod fsx;
mod hashing;
mod info;
mod legacy;
mod listing;
mod moves;
mod organize;
mod rename;
mod rules;
mod split;
mod timestamps;
mod usage;
mod walk;

pub use encoding::read_text;

use xnz_core::{Category, FileKind, Registry, ToolSpec};

pub fn register(r: &mut Registry) {
    let files = |id| ToolSpec::custom(id, Category::Files);
    let anything = &[FileKind::Any, FileKind::Folder];

    r.ui(files("files.rename").accepting(anything));
    r.call("files.rename_plan", rename::call_plan);
    r.call("files.rename_apply", rename::call_apply);
    r.call("files.undo_moves", moves::call_undo);
    r.call("files.journals", moves::call_journals);

    r.ui(files("files.duplicates").accepting(&[FileKind::Folder]));
    r.call("files.duplicates", duplicates::call);
    r.call("files.trash", duplicates::trash::call);

    r.ui(files("files.organize").accepting(&[FileKind::Folder]));
    r.call("files.organize_plan", organize::call_plan);
    r.call("files.organize_apply", organize::call_apply);

    archive::register(r);

    r.ui(files("files.disk_usage").accepting(&[FileKind::Folder]));
    r.call("files.disk_usage", usage::call);

    r.ui(files("files.compare_folders").accepting(&[FileKind::Folder]));
    r.call("files.compare_folders", compare::call_folders);
    r.ui(files("files.compare").accepting(&[FileKind::Any]));
    r.call("files.compare", compare::call_files);

    r.ui(files("files.checksum").accepting(anything));
    r.call("files.hash", checksum::call_hash);
    r.call("files.verify", checksum::call_verify);
    checksum::register(r);

    crypt::register(r);
    split::register(r);
    encoding::register(r);
    info::register(r);

    r.ui(files("files.empty").accepting(&[FileKind::Folder]));
    r.call("files.empty", empty::call);

    timestamps::register(r);
    listing::register(r);

    r.ui(ToolSpec::custom("dev.base64_file", Category::Dev).accepting(&[FileKind::Any]));
    r.call("files.to_base64", base64_file::call_encode);
    r.call("files.from_base64", base64_file::call_decode);
}
