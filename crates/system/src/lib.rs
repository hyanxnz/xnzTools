//! Network, system information and OS integration for xnzTools

pub mod clipboard;
mod components;
pub mod fonts;
mod info;
pub mod integration;
pub mod net;
mod ocr;
mod record;
pub mod shell;
#[cfg(windows)]
mod win;

pub use ocr::{OcrLanguage, OcrLine, OcrPage, OcrWord, ocr, ocr_languages};
use xnz_core::{Category, Registry, ToolSpec};

pub fn register(r: &mut Registry) {
    net::register(r);
    r.ui(ToolSpec::custom("system.info", Category::General));
    r.ui(ToolSpec::custom("audio.record", Category::Audio));
    r.ui(ToolSpec::custom("design.fonts", Category::Design));
    // The browser's own eye dropper does the work.
    r.ui(ToolSpec::custom("design.color_picker", Category::Design));
    r.call("system.info", info::call);
    r.call("fonts.list", fonts::call);
    r.call("ocr.languages", ocr::call_languages);
    record::register(r);
    shell::register(r);
    clipboard::register(r);
    integration::register(r);
    components::register(r);
}
