//! EXIF blocks: rewriting them for changed pixels, and the minimal block that only says "this way up".

use exif::experimental::Writer;
use exif::{In, Tag, Value};
use std::collections::HashSet;

/// Rewrites a block for an image whose pixels were re-encoded upright. Leaves out what is no longer true
/// (orientation, dimensions), the embedded thumbnail, which would still show the picture before cropping,
/// and the maker note, whose internal offsets do not survive a move.
pub fn for_new_pixels(raw: &[u8]) -> Option<Vec<u8>> {
    const STALE: &[Tag] = &[
        Tag::Orientation,
        Tag::ImageWidth,
        Tag::ImageLength,
        Tag::PixelXDimension,
        Tag::PixelYDimension,
        Tag::MakerNote,
        Tag::Compression,
        Tag::PhotometricInterpretation,
        Tag::BitsPerSample,
        Tag::SamplesPerPixel,
        Tag::RowsPerStrip,
        Tag::PlanarConfiguration,
    ];
    let exif = parse(raw)?;
    let mut seen = HashSet::new();
    let keep: Vec<_> = exif
        .fields()
        .filter(|f| f.ifd_num == In::PRIMARY && !STALE.contains(&f.tag) && !matches!(f.value, Value::Unknown(..)))
        .filter(|f| seen.insert(f.tag))
        .collect();
    if keep.is_empty() {
        return None;
    }
    let mut w = Writer::new();
    keep.into_iter().for_each(|f| w.push_field(f));
    let mut out = std::io::Cursor::new(vec![]);
    w.write(&mut out, exif.little_endian()).ok()?;
    Some(out.into_inner())
}

pub fn parse(raw: &[u8]) -> Option<exif::Exif> {
    let raw = raw.strip_prefix(b"Exif\0\0".as_slice()).unwrap_or(raw);
    // Damaged entries are common in edited photos; keep whatever still reads.
    exif::Reader::new().continue_on_error(true).read_raw(raw.to_vec()).or_else(|e| e.distill_partial_result(|_| ())).ok()
}

pub fn orientation(raw: &[u8]) -> u16 {
    let value = parse(raw).and_then(|e| e.get_field(Tag::Orientation, In::PRIMARY)?.value.get_uint(0));
    value.filter(|v| (1..=8).contains(v)).unwrap_or(1) as u16
}

/// A TIFF structure holding nothing but the orientation tag.
pub fn only_orientation(value: u16) -> Vec<u8> {
    let mut b = b"II\x2a\x00\x08\x00\x00\x00\x01\x00".to_vec();
    b.extend_from_slice(&0x0112u16.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes());
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&u32::from(value).to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_block_reads_back() {
        for v in 1..=8 {
            assert_eq!(orientation(&only_orientation(v)), v);
        }
        assert_eq!(orientation(b"garbage"), 1);
    }
}
