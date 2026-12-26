//! Hashing files in bounded memory, several algorithms in one read.

use crate::fsx;
use rayon::prelude::*;
use serde::Deserialize;
use sha2::Digest;
use std::io::Read;
use std::path::Path;
use xnz_core::{Error, Result};

const BUFFER: usize = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Algorithm {
    Md5,
    Sha1,
    Sha256,
    Sha512,
    Blake3,
    Crc32,
}

impl Algorithm {
    pub const ALL: [Self; 6] = [Self::Md5, Self::Sha1, Self::Sha256, Self::Sha512, Self::Blake3, Self::Crc32];
    pub const NAMES: [&'static str; 6] = ["md5", "sha1", "sha256", "sha512", "blake3", "crc32"];

    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }
    pub fn by_name(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase().replace('-', "");
        Self::ALL.into_iter().find(|a| a.name() == name)
    }
}

pub enum Hasher {
    Md5(md5::Md5),
    Sha1(sha1::Sha1),
    Sha256(sha2::Sha256),
    Sha512(sha2::Sha512),
    Blake3(Box<blake3::Hasher>),
    Crc32(crc32fast::Hasher),
}

impl Hasher {
    pub fn new(a: Algorithm) -> Self {
        match a {
            Algorithm::Md5 => Self::Md5(Default::default()),
            Algorithm::Sha1 => Self::Sha1(Default::default()),
            Algorithm::Sha256 => Self::Sha256(Default::default()),
            Algorithm::Sha512 => Self::Sha512(Default::default()),
            Algorithm::Blake3 => Self::Blake3(Default::default()),
            Algorithm::Crc32 => Self::Crc32(Default::default()),
        }
    }
    pub fn update(&mut self, data: &[u8]) {
        match self {
            Self::Md5(h) => h.update(data),
            Self::Sha1(h) => h.update(data),
            Self::Sha256(h) => h.update(data),
            Self::Sha512(h) => h.update(data),
            Self::Blake3(h) => drop(h.update(data)),
            Self::Crc32(h) => h.update(data),
        }
    }
    /// Lowercase hexadecimal.
    pub fn finish(self) -> String {
        match self {
            Self::Md5(h) => hex(&h.finalize()),
            Self::Sha1(h) => hex(&h.finalize()),
            Self::Sha256(h) => hex(&h.finalize()),
            Self::Sha512(h) => hex(&h.finalize()),
            Self::Blake3(h) => h.finalize().to_hex().to_string(),
            Self::Crc32(h) => hex(&h.finalize().to_be_bytes()),
        }
    }
}

pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    bytes.iter().flat_map(|b| [DIGITS[usize::from(b >> 4)] as char, DIGITS[usize::from(b & 15)] as char]).collect()
}

/// Feeds `r` to `sink` in large blocks until it ends. Returns the number of bytes.
pub fn read_blocks(r: &mut dyn Read, mut sink: impl FnMut(&[u8]) -> Result<()>) -> Result<u64> {
    let mut buf = vec![0; BUFFER];
    let mut total = 0;
    loop {
        let n = match r.read(&mut buf) {
            Ok(0) => return Ok(total),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        total += n as u64;
        sink(&buf[..n])?;
    }
}

/// Hashes a file once with every algorithm. `on` receives the size of each block read.
pub fn hash_file(path: &Path, algorithms: &[Algorithm], mut on: impl FnMut(u64) -> Result<()>) -> Result<(u64, Vec<String>)> {
    let mut f = fsx::open_named(path)?;
    let mut hashers: Vec<Hasher> = algorithms.iter().map(|a| Hasher::new(*a)).collect();
    let size = read_blocks(&mut f, |block| {
        if hashers.len() > 1 {
            hashers.par_iter_mut().for_each(|h| h.update(block));
        } else {
            hashers.iter_mut().for_each(|h| h.update(block));
        }
        on(block.len() as u64)
    })
    .map_err(|mut e: Error| {
        if !e.is_cancelled() {
            e.detail = format!("{}: {}", path.display(), e.detail);
        }
        e
    })?;
    Ok((size, hashers.into_iter().map(Hasher::finish).collect()))
}

pub fn hash_one(path: &Path, algorithm: Algorithm, on: impl FnMut(u64) -> Result<()>) -> Result<(u64, String)> {
    hash_file(path, &[algorithm], on).map(|(n, mut h)| (n, h.swap_remove(0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_digests() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("olá.txt");
        std::fs::write(&p, "abc").unwrap();
        let (n, h) = hash_file(&p, &Algorithm::ALL, |_| Ok(())).unwrap();
        assert_eq!(n, 3);
        assert_eq!(h[0], "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(h[1], "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(h[2], "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(h[3].starts_with("ddaf35a193617abacc417349ae204131") && h[3].len() == 128);
        assert_eq!(h[4], "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85");
        assert_eq!(h[5], "352441c2");
    }
}
