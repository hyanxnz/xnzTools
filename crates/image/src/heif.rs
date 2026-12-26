//! The little of the HEIF container (HEIC, AVIF) we need to know: where transparency is. Windows decodes only
//! the main picture and says nothing about the separate gray picture that holds its alpha.

/// Boxes in `b`, as (kind, content offset, content end).
fn boxes(b: &[u8], start: usize, end: usize) -> impl Iterator<Item = (&[u8], usize, usize)> {
    let mut at = start;
    std::iter::from_fn(move || {
        let size = number(b, at, 4).filter(|_| at + 8 <= end)?;
        let (header, size) = match size {
            0 => (8, end - at),
            1 => (16, usize::try_from(number(b, at + 8, 8)?).ok()?),
            n => (8, n as usize),
        };
        let stop = at.checked_add(size).filter(|s| size >= header && *s <= end)?;
        let found = (b.get(at + 4..at + 8)?, at + header, stop);
        at = stop;
        Some(found)
    })
}

fn number(b: &[u8], at: usize, len: usize) -> Option<u64> {
    Some(b.get(at..at.checked_add(len)?)?.iter().fold(0, |n, v| n << 8 | u64::from(*v)))
}

fn find(b: &[u8], start: usize, end: usize, kind: &[u8; 4]) -> Option<(usize, usize)> {
    boxes(b, start, end).find(|x| x.0 == kind).map(|x| (x.1, x.2))
}

/// The same file with the alpha picture marked as the main one, or `None` when there is no transparency.
pub fn alpha_as_main(b: &[u8]) -> Option<Vec<u8>> {
    let (meta, meta_end) = find(b, 0, b.len(), b"meta")?;
    let inner = |kind| find(b, meta + 4, meta_end, kind);
    let (pitm, _) = inner(b"pitm")?;
    let id_len = |version_at: usize| b.get(version_at).map(|v| if *v == 0 { 2 } else { 4 });
    let main_len = id_len(pitm)?;
    let main = number(b, pitm + 4, main_len)?;

    let (iref, iref_end) = inner(b"iref")?;
    let len = id_len(iref)?;
    let helpers = boxes(b, iref + 4, iref_end).filter(|x| x.0 == b"auxl").filter_map(|(_, at, _)| {
        let count = number(b, at + len, 2)? as usize;
        let of_main = (0..count.min(1000)).any(|i| number(b, at + len + 2 + i * len, len) == Some(main));
        of_main.then(|| number(b, at, len)).flatten()
    });
    // Depth maps and HDR gain maps are attached the same way; only the type string tells them apart.
    let alpha = helpers.take(100).find(|id| is_alpha(b, meta, meta_end, *id).unwrap_or(false))?;

    let mut out = b.to_vec();
    let bytes = alpha.to_be_bytes();
    out.get_mut(pitm + 4..pitm + 4 + main_len)?.copy_from_slice(&bytes[8 - main_len..]);
    Some(out)
}

fn is_alpha(b: &[u8], meta: usize, meta_end: usize, item: u64) -> Option<bool> {
    let (iprp, iprp_end) = find(b, meta + 4, meta_end, b"iprp")?;
    let (ipco, ipco_end) = find(b, iprp, iprp_end, b"ipco")?;
    let kinds: Vec<bool> = boxes(b, ipco, ipco_end)
        .map(|(kind, at, end)| {
            let name = b.get(at + 4..end).unwrap_or_default();
            kind == b"auxC"
                && (name.starts_with(b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha")
                    || name.starts_with(b"urn:mpeg:hevc:2015:auxid:1"))
        })
        .collect();
    let (ipma, ipma_end) = find(b, iprp, iprp_end, b"ipma")?;
    let id_len = if *b.get(ipma)? == 0 { 2 } else { 4 };
    let wide = b.get(ipma + 3)? & 1 == 1;
    let mut at = ipma + 8;
    while at < ipma_end {
        let id = number(b, at, id_len)?;
        let count = usize::from(*b.get(at + id_len)?);
        at += id_len + 1;
        for _ in 0..count {
            // The top bit says "essential"; the rest is a 1-based index.
            let index = if wide { number(b, at, 2)? & 0x7fff } else { number(b, at, 1)? & 0x7f } as usize;
            at += if wide { 2 } else { 1 };
            if id == item && index > 0 && kinds.get(index - 1) == Some(&true) {
                return Some(true);
            }
        }
    }
    Some(false)
}
