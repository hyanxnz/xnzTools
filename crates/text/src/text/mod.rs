//! Everyday text tools.

mod case;
mod clean;
mod codes;
mod diff;
mod extract;
mod lines;
mod list;
mod lorem;
mod merge;
mod replace;
mod stats;
mod wrap;

use xnz_core::Registry;

pub fn register(r: &mut Registry) {
    stats::register(r);
    case::register(r);
    lines::register(r);
    replace::register(r);
    clean::register(r);
    extract::register(r);
    list::register(r);
    wrap::register(r);
    codes::register(r);
    lorem::register(r);
    merge::register(r);
    diff::register(r);
}
