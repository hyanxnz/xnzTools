//! Text, data and developer tools for xnzTools

mod br;
#[cfg(test)]
mod checks;
mod csv_tool;
mod data;
mod dev;
mod general;
mod json;
mod random;
mod rx;
#[cfg(test)]
mod testing;
mod text;
mod util;
mod xml;

pub use general::{Code, scan_luma};
use xnz_core::Registry;

pub fn register(r: &mut Registry) {
    json::register(r);
    data::register(r);
    xml::register(r);
    csv_tool::register(r);
    dev::register(r);
    text::register(r);
    general::register(r);
    br::register(r);
}
