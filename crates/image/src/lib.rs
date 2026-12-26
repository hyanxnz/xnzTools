//! Image tools: conversion, compression, geometry, metadata, icons, palettes and SVG.

mod adjust;
mod anim;
mod color;
mod compare;
mod convert;
mod decode;
mod encode;
mod exifdata;
mod format;
mod geometry;
#[cfg(windows)]
mod heif;
mod icon;
mod info;
mod metadata;
mod palette;
mod platform;
mod quant;
mod resize;
mod save;
mod sheet;
mod svg;
mod svgmin;
mod watermark;
#[cfg(windows)]
mod wic;

pub use info::{ImageInfo, decode_rgba, probe, thumbnail};

use xnz_core::Registry;

pub fn register(r: &mut Registry) {
    convert::register(r);
    geometry::register(r);
    adjust::register(r);
    watermark::register(r);
    metadata::register(r);
    icon::register(r);
    platform::register(r);
    sheet::register(r);
    compare::register(r);
    palette::register(r);
    svg::register(r);
    svgmin::register(r);
}

#[cfg(test)]
mod tests;
