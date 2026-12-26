//! Passwords, numbers in words, and codes that cameras read.

pub mod code;
mod password;
mod scan;
mod spell;

pub use scan::{Code, scan_luma};

pub fn register(r: &mut xnz_core::Registry) {
    password::register(r);
    spell::register(r);
    code::register(r);
    scan::register(r);
}
