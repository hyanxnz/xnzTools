use super::extract::extract;
use super::unpack::{LIMITS, Limits};
use crate::fsx;
use crate::legacy::to_cp850;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};
use xnz_core::registry::Runner;
use xnz_core::{Ctx, Env, ErrorCode, Outcome, Params, Registry, Result};

struct Lab {
    dir: tempfile::TempDir,
    env: Env,
}

impl Lab {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("out")).unwrap();
        Self { env: Env::at(dir.path().join("data")), dir }
    }
    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
    fn write(&self, name: &str, data: &[u8]) -> PathBuf {
        let p = self.at(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, data).unwrap();
        p
    }
    fn ctx(&self, name: &str) -> Ctx<'_> {
        // Every run gets its own folder, like the engine's staging folders.
        let n = fs::read_dir(self.at("out")).unwrap().count();
        let dir = self.at(&format!("out/{n}"));
        fs::create_dir(&dir).unwrap();
        Ctx::standalone(&self.env, &dir, name)
    }
    fn pack(&self, inputs: &[PathBuf], params: Value) -> Result<Outcome> {
        let mut r = Registry::default();
        super::register(&mut r);
        let tool = r.get("files.archive").unwrap();
        let p = Params::resolve(&tool.spec.params, params.as_object().unwrap())?;
        let Runner::Collect(run) = &tool.runner else { panic!() };
        let ctx = self.ctx(&xnz_core::output::collect_name(&inputs[0], "-archive"));
        run(&ctx, inputs, &p)
    }
    fn unpack(&self, archive: &Path, password: &str) -> Result<Outcome> {
        self.unpack_limited(archive, password, LIMITS)
    }
    fn unpack_limited(&self, archive: &Path, password: &str, limits: Limits) -> Result<Outcome> {
        extract(&self.ctx(&xnz_core::names::stem_of(archive)), archive, password, limits)
    }
    fn unpack_bytes(&self, name: &str, data: &[u8]) -> Result<Outcome> {
        self.unpack(&self.write(name, data), "")
    }
}

/// Everything under a folder: files with their content, folders with `None`.
fn tree(root: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    let mut out = BTreeMap::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(fsx::exact(&d)).unwrap() {
            let path = d.join(e.unwrap().file_name());
            let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            if fsx::lstat(&path).unwrap().is_dir() {
                out.insert(rel, None);
                todo.push(path);
            } else {
                out.insert(rel, Some(fs::read(fsx::exact(&path)).unwrap()));
            }
        }
    }
    out
}

fn names(root: &Path) -> Vec<String> {
    tree(root).into_keys().collect()
}

fn code(r: Result<Outcome>) -> ErrorCode {
    match r {
        Ok(o) => panic!("unexpected success: {:?}", o.outputs),
        Err(e) => e.code,
    }
}

fn sample(lab: &Lab) -> PathBuf {
    let noise: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    lab.write("Férias 🎉/praia/São João.txt", "olá\n".repeat(1000).as_bytes());
    lab.write("Férias 🎉/noise.jpg", &noise);
    lab.write("Férias 🎉/v1.2/zero.txt", b"");
    let deep = format!("Férias 🎉/{}", ["pasta bem comprida para passar do limite"; 6].join("/"));
    fs::create_dir_all(fsx::exact(&lab.at(&deep))).unwrap();
    fs::write(fsx::exact(&lab.at(&deep).join("fundo.txt")), "fundo").unwrap();
    fs::create_dir(lab.at("Férias 🎉/vazia")).unwrap();
    // Left behind by our own engine; must not be packed.
    lab.write("Férias 🎉/.xnz-stage-abc/junk.txt", b"junk");
    let when = UNIX_EPOCH + Duration::from_secs(1_500_000_001);
    fsx::set_times(&lab.at("Férias 🎉/noise.jpg"), Some(when), None).unwrap();
    fsx::set_times(&lab.at("Férias 🎉/vazia"), Some(when), None).unwrap();
    lab.at("Férias 🎉")
}

#[test]
fn every_format_round_trips() {
    let lab = Lab::new();
    let folder = sample(&lab);
    let mut expected = tree(&folder);
    expected.retain(|k, _| !k.starts_with(".xnz-stage-"));
    for format in ["zip", "7z", "tar.gz", "tar.zst", "tar.xz"] {
        for level in ["fast", "balanced", "best"] {
            // Slow in debug builds, and the encoders are the same.
            if level == "best" && matches!(format, "7z" | "tar.xz") {
                continue;
            }
            let packed = lab.pack(std::slice::from_ref(&folder), json!({ "format": format, "level": level })).unwrap();
            let archive = &packed.outputs[0];
            assert_eq!(archive.file_name().unwrap().to_str().unwrap(), format!("Férias 🎉.{format}"));
            let out = lab.unpack(archive, "").unwrap();
            // The archive holds one folder with its own name, which is not nested twice.
            assert_eq!(out.outputs[0].file_name().unwrap(), "Férias 🎉");
            assert_eq!(tree(&out.outputs[0]), expected, "{format} {level}");
            for name in ["noise.jpg", "vazia"] {
                let t = fsx::lstat(&out.outputs[0].join(name)).unwrap().modified().unwrap();
                assert_eq!(t.duration_since(UNIX_EPOCH).unwrap().as_secs(), 1_500_000_001, "{format} {name}");
            }
        }
    }
}

#[test]
fn passwords() {
    let lab = Lab::new();
    let folder = sample(&lab);
    let expected = tree(&folder.join("praia"));
    for format in ["zip", "7z"] {
        let packed = lab.pack(&[folder.join("praia")], json!({ "format": format, "password": "sênha 1" })).unwrap();
        let archive = &packed.outputs[0];
        assert_eq!(tree(&lab.unpack(archive, "sênha 1").unwrap().outputs[0]), expected);
        assert_eq!(code(lab.unpack(archive, "")), ErrorCode::PasswordRequired, "{format}");
        assert_eq!(code(lab.unpack(archive, "nope")), ErrorCode::WrongPassword, "{format}");
        let raw = fs::read(archive).unwrap();
        let visible = |needle: &[u8]| raw.windows(needle.len()).any(|w| w == needle);
        assert!(!visible("olá".as_bytes()), "{format}");
        if format == "7z" {
            let wide: Vec<u8> = "João".encode_utf16().flat_map(u16::to_le_bytes).collect();
            assert!(!visible(&wide), "7z must hide names as well");
        }
    }
    let e = lab.pack(&[folder], json!({ "format": "tar.gz", "password": "x" })).unwrap_err();
    assert_eq!((e.code, e.param.as_deref()), (ErrorCode::InvalidParam, Some("password")));
}

#[test]
fn several_inputs() {
    let lab = Lab::new();
    let inputs = [lab.write("proj/a.txt", b"1"), lab.write("proj/other/a.txt", b"2"), lab.write("proj/other/b.txt", b"3")];
    let packed = lab.pack(&inputs, json!({})).unwrap();
    assert_eq!(packed.outputs[0].file_name().unwrap(), "proj.zip");
    let out = lab.unpack(&packed.outputs[0], "").unwrap();
    assert_eq!(names(&out.outputs[0]), ["a (2).txt", "a.txt", "b.txt"]);
    assert_eq!(code(lab.pack(&[lab.at("missing")], json!({}))), ErrorCode::NotFound);
    // A dropped `report.zip` must not become its own archive's name.
    let packed = lab.pack(&[lab.write("report.zip", b"x")], json!({})).unwrap();
    assert_eq!(packed.outputs[0].file_name().unwrap(), "report-archive.zip");
}

#[test]
fn cancelling_stops_both_ways() {
    let lab = Lab::new();
    let folder = sample(&lab);
    let packed = lab.pack(std::slice::from_ref(&folder), json!({})).unwrap();
    for format in ["zip", "7z", "tar.xz"] {
        let ctx = lab.ctx("x");
        ctx.cancel.cancel();
        let mut r = Registry::default();
        super::register(&mut r);
        let p = Params::resolve(&r.get("files.archive").unwrap().spec.params, json!({ "format": format }).as_object().unwrap())
            .unwrap();
        assert!(super::create::run(&ctx, std::slice::from_ref(&folder), &p).unwrap_err().is_cancelled(), "{format}");
    }
    let ctx = lab.ctx("x");
    ctx.cancel.cancel();
    assert!(extract(&ctx, &packed.outputs[0], "", LIMITS).unwrap_err().is_cancelled());
}

/// A zip written byte by byte, for what no decent library agrees to write.
#[derive(Default)]
struct RawZip {
    body: Vec<u8>,
    central: Vec<u8>,
    count: u16,
}

impl RawZip {
    fn add(mut self, name: &[u8], data: &[u8], password: Option<&[u8]>) -> Self {
        let crc = crc32fast::hash(data);
        let stored = password.map_or_else(|| data.to_vec(), |p| zip_crypto(data, p, crc));
        let offset = self.body.len() as u32;
        let mut common = vec![20, 0];
        common.extend(u16::from(password.is_some()).to_le_bytes());
        common.extend([0, 0]); // stored
        common.extend([0x00, 0x60, 0x21, 0x58]); // 2024-01-01 12:00
        common.extend(crc.to_le_bytes());
        common.extend((stored.len() as u32).to_le_bytes());
        common.extend((data.len() as u32).to_le_bytes());
        common.extend((name.len() as u16).to_le_bytes());
        common.extend([0, 0]);
        self.body.extend(b"PK\x03\x04");
        self.body.extend(&common);
        self.body.extend(name);
        self.body.extend(stored);
        self.central.extend(b"PK\x01\x02\x14\0");
        self.central.extend(&common);
        self.central.extend([0; 10]);
        self.central.extend(offset.to_le_bytes());
        self.central.extend(name);
        self.count += 1;
        self
    }
    fn finish(mut self) -> Vec<u8> {
        let (at, len) = (self.body.len() as u32, self.central.len() as u32);
        self.body.extend(&self.central);
        self.body.extend(b"PK\x05\x06\0\0\0\0");
        self.body.extend(self.count.to_le_bytes());
        self.body.extend(self.count.to_le_bytes());
        self.body.extend(len.to_le_bytes());
        self.body.extend(at.to_le_bytes());
        self.body.extend([0, 0]);
        self.body
    }
}

/// The original PKZIP cipher, which old archives still use.
fn zip_crypto(data: &[u8], password: &[u8], crc: u32) -> Vec<u8> {
    let step = |crc: u32, b: u8| {
        let mut x = (crc ^ u32::from(b)) & 0xff;
        for _ in 0..8 {
            x = if x & 1 == 1 { (x >> 1) ^ 0xedb8_8320 } else { x >> 1 };
        }
        x ^ (crc >> 8)
    };
    let mut k = [0x1234_5678u32, 0x2345_6789, 0x3456_7890];
    let update = |k: &mut [u32; 3], b: u8| {
        k[0] = step(k[0], b);
        k[1] = k[1].wrapping_add(k[0] & 0xff).wrapping_mul(134_775_813).wrapping_add(1);
        k[2] = step(k[2], (k[1] >> 24) as u8);
    };
    password.iter().for_each(|b| update(&mut k, *b));
    let mut header = [7u8; 12];
    header[11] = (crc >> 24) as u8;
    let encrypt = |b: &u8| {
        let t = (k[2] | 2) & 0xffff;
        let out = b ^ ((t.wrapping_mul(t ^ 1) >> 8) as u8);
        update(&mut k, *b);
        out
    };
    header.iter().chain(data).map(encrypt).collect()
}

#[test]
fn old_zip_encryption_and_names() {
    let lab = Lab::new();
    // Old Windows programs used the system's code page for both.
    let z = RawZip::default().add(&to_cp850("não.txt").unwrap(), b"segredo", Some(b"a\xe7\xe3o")).finish();
    let archive = lab.write("old.zip", &z);
    let out = lab.unpack(&archive, "ação").unwrap();
    assert_eq!(tree(&out.outputs[0]), BTreeMap::from([("não.txt".into(), Some(b"segredo".to_vec()))]));
    assert_eq!(code(lab.unpack(&archive, "")), ErrorCode::PasswordRequired);
    for wrong in ["errada", "x", "1234", "açãO"] {
        assert_eq!(code(lab.unpack(&archive, wrong)), ErrorCode::WrongPassword);
    }
}

#[test]
fn hostile_paths_stay_inside() {
    let lab = Lab::new();
    for bad in ["../evil.txt", "a/../../evil.txt", "..\\evil.txt", "a/.. /evil.txt", "a/.../b"] {
        let r = lab.unpack_bytes("bad.zip", &RawZip::default().add(bad.as_bytes(), b"x", None).finish());
        assert_eq!(code(r), ErrorCode::Corrupt, "{bad}");
    }
    let odd =
        ["/abs.txt", "C:\\Windows\\sys.dll", "\\\\server\\share\\x.txt", "doc.txt:hidden", "nul", "com1.txt", "fim. ", "a\u{1}b"];
    let z = odd.iter().fold(RawZip::default(), |z, n| z.add(n.as_bytes(), n.as_bytes(), None));
    let out = lab.unpack_bytes("odd.zip", &z.finish()).unwrap();
    let got = names(&out.outputs[0]);
    let expected = [
        "C_",
        "C_/Windows",
        "C_/Windows/sys.dll",
        "_com1.txt",
        "_nul",
        "a_b",
        "abs.txt",
        "doc.txt_hidden",
        "fim",
        "server",
        "server/share",
        "server/share/x.txt",
    ];
    assert_eq!(got, expected);
    assert_eq!(out.note.unwrap().code, "extracted_renamed");
    assert!(!lab.at("evil.txt").exists() && !lab.at("out/evil.txt").exists());

    // The same through the other formats.
    let mut a = sevenz_rust2::ArchiveWriter::new(Cursor::new(vec![])).unwrap();
    a.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file("../evil.txt"), Some(&b"x"[..])).unwrap();
    assert_eq!(code(lab.unpack_bytes("bad.7z", &a.finish().unwrap().into_inner())), ErrorCode::Corrupt);
    let evil = raw_tar(&[("../evil.txt", tar::EntryType::Regular, "", b"x")]);
    assert_eq!(code(lab.unpack_bytes("bad.tar", &evil)), ErrorCode::Corrupt);
}

#[test]
fn names_that_collide_on_windows() {
    let lab = Lab::new();
    let z = RawZip::default().add(b"Foto.jpg", b"1", None).add(b"foto.JPG", b"2", None).add(b"x", b"file", None).add(
        b"x/in.txt",
        b"3",
        None,
    );
    let out = lab.unpack_bytes("c.zip", &z.finish()).unwrap();
    let t = tree(&out.outputs[0]);
    assert_eq!(t.values().flatten().count(), 4, "{t:?}");
    assert_eq!(t["Foto.jpg"].as_deref(), Some(&b"1"[..]));
    assert!(t.contains_key("x") && t.contains_key("x (2)/in.txt"), "{t:?}");
}

fn raw_tar(entries: &[(&str, tar::EntryType, &str, &[u8])]) -> Vec<u8> {
    let mut b = tar::Builder::new(vec![]);
    for (name, kind, link, data) in entries {
        let mut h = tar::Header::new_gnu();
        h.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        h.as_old_mut().linkname[..link.len()].copy_from_slice(link.as_bytes());
        h.set_entry_type(*kind);
        h.set_size(data.len() as u64);
        h.set_mode(0o644);
        h.set_mtime(1_600_000_000);
        h.set_cksum();
        b.append(&h, *data).unwrap();
    }
    b.into_inner().unwrap()
}

#[test]
fn links_in_tar() {
    use tar::EntryType as T;
    let lab = Lab::new();
    lab.write("secret.txt", b"secret");
    let data = raw_tar(&[
        ("real.txt", T::Regular, "", b"data"),
        ("hard.txt", T::Link, "real.txt", b""),
        ("outside", T::Symlink, "../../..", b""),
        ("outside/planted.txt", T::Regular, "", b"trapped"),
        ("pipe", T::Fifo, "", b""),
    ]);
    let out = lab.unpack_bytes("l.tar", &data).unwrap();
    let t = tree(&out.outputs[0]);
    let keys: Vec<&str> = t.keys().map(String::as_str).collect();
    assert_eq!(keys, ["hard.txt", "outside", "outside/planted.txt", "real.txt"]);
    assert_eq!(t["hard.txt"].as_deref(), Some(&b"data"[..]));
    let note = out.note.unwrap();
    assert_eq!((note.code, note.args["links"].as_str()), ("extracted_without_links", "2"));
    let bad = raw_tar(&[("h", T::Link, "../../secret.txt", b"")]);
    assert_eq!(code(lab.unpack_bytes("h.tar", &bad)), ErrorCode::Corrupt);
}

#[test]
fn bombs_are_stopped() {
    let lab = Lab::new();
    let zeros = vec![0u8; 4 << 20];
    let limits = Limits { total: 100 << 20, entries: 50, ratio: 20, ratio_from: 1 << 20 };
    let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::best());
    gz.write_all(&zeros).unwrap();
    let gz = lab.write("b.gz", &gz.finish().unwrap());
    assert_eq!(code(lab.unpack_limited(&gz, "", limits)), ErrorCode::TooLarge);

    let big = lab.write("zeros.bin", &zeros);
    for format in ["zip", "7z", "tar.zst"] {
        let a = lab.pack(std::slice::from_ref(&big), json!({ "format": format })).unwrap().outputs[0].clone();
        assert_eq!(code(lab.unpack_limited(&a, "", limits)), ErrorCode::TooLarge, "{format}");
        assert_eq!(code(lab.unpack_limited(&a, "", Limits { total: 1 << 20, ..LIMITS })), ErrorCode::TooLarge, "{format}");
        assert_eq!(tree(&lab.unpack(&a, "").unwrap().outputs[0])["zeros.bin"].as_ref().unwrap().len(), zeros.len());
    }
    let many = (0..60).fold(RawZip::default(), |z, i| z.add(format!("{i}").as_bytes(), b"", None)).finish();
    let many = lab.write("many.zip", &many);
    assert_eq!(code(lab.unpack_limited(&many, "", limits)), ErrorCode::TooLarge);
    let deep = RawZip::default().add("a/".repeat(500).as_bytes(), b"", None).finish();
    assert_eq!(code(lab.unpack_bytes("deep.zip", &deep)), ErrorCode::TooLarge);
}

#[test]
fn single_compressed_files() {
    let lab = Lab::new();
    let data = "conteúdo ".repeat(500);
    let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
    gz.write_all(data.as_bytes()).unwrap();
    let mut xz = liblzma::write::XzEncoder::new(vec![], 1);
    xz.write_all(data.as_bytes()).unwrap();
    let mut bz = bzip2::write::BzEncoder::new(vec![], bzip2::Compression::fast());
    bz.write_all(data.as_bytes()).unwrap();
    let all = [
        ("gz", gz.finish().unwrap()),
        ("xz", xz.finish().unwrap()),
        ("bz2", bz.finish().unwrap()),
        ("zst", zstd::encode_all(data.as_bytes(), 3).unwrap()),
    ];
    for (ext, bytes) in all {
        let out = lab.unpack_bytes(&format!("notas.txt.{ext}"), &bytes).unwrap();
        assert_eq!(out.outputs[0].file_name().unwrap(), "notas.txt", "{ext}");
        assert_eq!(fs::read_to_string(&out.outputs[0]).unwrap(), data);
        assert_eq!(fs::read_dir(out.outputs[0].parent().unwrap()).unwrap().count(), 1);
        let cut = lab.unpack_bytes(&format!("cut.txt.{ext}"), &bytes[..bytes.len() - 12]);
        assert_eq!(code(cut), ErrorCode::Corrupt, "{ext}");
    }
    // Zeros are not an empty tar unless the name says so.
    let zeros = zstd::encode_all(&[0u8; 4096][..], 3).unwrap();
    assert!(lab.unpack_bytes("disk.img.zst", &zeros).unwrap().outputs[0].is_file());
    assert!(lab.unpack_bytes("empty.tar.zst", &zeros).unwrap().outputs[0].is_dir());
}

#[test]
fn damaged_archives() {
    let lab = Lab::new();
    let folder = sample(&lab);
    for format in ["zip", "7z", "tar.gz", "tar.zst", "tar.xz"] {
        let a = lab.pack(std::slice::from_ref(&folder), json!({ "format": format, "level": "fast" })).unwrap().outputs[0].clone();
        let good = fs::read(&a).unwrap();
        let mut flipped = good.clone();
        let middle = good.len() / 2;
        flipped[middle] ^= 0x55;
        flipped[middle + 1] ^= 0xaa;
        assert_eq!(code(lab.unpack_bytes(&format!("f.{format}"), &flipped)), ErrorCode::Corrupt, "{format} flipped");
        assert_eq!(code(lab.unpack_bytes(&format!("c.{format}"), &good[..middle])), ErrorCode::Corrupt, "{format} cut");
    }
    for (name, data) in [
        ("a.zip", &b"not a zip"[..]),
        ("b.zip", b"PK\x03\x04garbage"),
        ("c.7z", b"7z\xbc\xaf\x27\x1c\0\x04rubbish-rubbish-rubbish-rubbish"),
    ] {
        assert_eq!(code(lab.unpack_bytes(name, data)), ErrorCode::Corrupt, "{name}");
    }
    for (name, data) in [("a.rar", &b"Rar!\x1a\x07\x01\0"[..]), ("b.tar", b"plain text"), ("empty.7z", b"")] {
        assert_eq!(code(lab.unpack_bytes(name, data)), ErrorCode::Unsupported, "{name}");
    }
}
