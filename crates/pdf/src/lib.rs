//! PDF tools for xnzTools.
//!
//! `lopdf` reads, changes and writes the structure of documents; `hayro` draws pages and resolves
//! text and images.

mod assemble;
mod codec;
mod compress;
mod doc;
mod font;
mod from_images;
mod geometry;
mod meta;
mod nup;
mod outline;
mod pages;
mod security;
mod stamp;
mod text;
mod textlayer;
mod to_images;
mod view;

#[cfg(test)]
mod tests;

pub use textlayer::{TextSpan, add_text_layer};
pub use view::{page_count, page_sizes, render_page};

pub fn register(r: &mut xnz_core::Registry) {
    pages::register(r);
    compress::register(r);
    from_images::register(r);
    to_images::register(r);
    text::register(r);
    stamp::register(r);
    nup::register(r);
    security::register(r);
    meta::register(r);
}
