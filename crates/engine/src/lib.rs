//! Every xnzTools domain in one registry, plus what sits on top of the tools: suggestions, presets,
//! workflow templates, preferences and history. Shared by the desktop app and the CLI.

mod app;
mod catalog;
pub mod i18n;
mod ocr;
pub mod presets;
pub mod store;
pub mod suggest;
pub mod visual;

pub use app::App;
pub use suggest::{Suggestion, suggest};
use xnz_core::Registry;

pub fn registry() -> Registry {
    let mut r = Registry::default();
    xnz_image::register(&mut r);
    xnz_media::register(&mut r);
    xnz_pdf::register(&mut r);
    xnz_files::register(&mut r);
    xnz_text::register(&mut r);
    xnz_system::register(&mut r);
    ocr::register(&mut r);
    catalog::register(&mut r);
    r
}
