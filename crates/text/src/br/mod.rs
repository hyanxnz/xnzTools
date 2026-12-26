//! Brazilian documents and Pix.

pub mod documents;
mod pix;

pub fn register(r: &mut xnz_core::Registry) {
    documents::register(r);
    pix::register(r);
}
