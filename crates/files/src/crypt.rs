//! Password protection in the age format, readable by the `age` and `rage` command-line tools.

use crate::fsx;
use crate::hashing::read_blocks;
use age::armor::ArmoredReader;
use age::secrecy::SecretString;
use age::{DecryptError, Decryptor, Encryptor, scrypt};
use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::iter::once;
use std::path::Path;
use xnz_core::kind::ext_of;
use xnz_core::{Category, Ctx, Error, ErrorCode, FileKind, Note, Outcome, Param, Params, Produces, Registry, Result, ToolSpec};

/// scrypt with N = 2^18, the default of the age CLI: about a second and 256 MB per guess.
const WORK: u8 = 18;
/// Highest cost accepted from a file: `rage` goes this far on fast machines. Beyond it lies denial of service.
const MAX_WORK: u8 = 21;

pub fn register(r: &mut Registry) {
    let c = Category::Files;
    let any = &[FileKind::Any];
    let params = vec![Param::password("password").required(), Param::password("confirm")];
    r.each(ToolSpec::each("files.encrypt", c, any, Produces::Kind(FileKind::Any)).params(params), encrypt);
    let params = vec![Param::password("password").required()];
    r.each(ToolSpec::each("files.decrypt", c, any, Produces::Kind(FileKind::Any)).suffix("-decrypted").params(params), decrypt);
}

fn encrypt(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let password = p.str("password");
    if !p.str("confirm").is_empty() && p.str("confirm") != password {
        return Err(Error::param("confirm", "the passwords are different"));
    }
    let ext = ext_of(input);
    let out = ctx.output(&if ext.is_empty() { "age".into() } else { format!("{ext}.age") });
    encrypt_to(ctx, input, &out, password, WORK)?;
    Ok(Outcome::file(out).with_note(Note::new("keep_password")))
}

fn encrypt_to(ctx: &Ctx, input: &Path, out: &Path, password: &str, work: u8) -> Result<()> {
    if password.is_empty() {
        return Err(Error::new(ErrorCode::PasswordRequired, "no password"));
    }
    let mut source = fsx::open_named(input)?;
    let size = source.metadata()?.len();
    let mut recipient = scrypt::Recipient::new(SecretString::from(password.to_owned()));
    recipient.set_work_factor(work);
    let room = ctx.reserve(1024 << work);
    let encryptor = Encryptor::with_recipients(once(&recipient as _)).map_err(Error::internal)?;
    let mut w = encryptor.wrap_output(BufWriter::new(File::create(out)?))?;
    drop(room);
    copy(ctx, &mut source, &mut w, size)?;
    w.finish()?.flush()?;
    Ok(())
}

fn copy(ctx: &Ctx, from: &mut dyn std::io::Read, to: &mut dyn Write, size: u64) -> Result<()> {
    let mut done = 0;
    read_blocks(from, |b| {
        to.write_all(b)?;
        done += b.len() as u64;
        ctx.progress(done as f32 / size.max(1) as f32);
        ctx.check()
    })?;
    Ok(())
}

fn decrypt(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let password = p.str("password");
    if password.is_empty() {
        return Err(Error::new(ErrorCode::PasswordRequired, "no password"));
    }
    let source = fsx::open_named(input)?;
    let size = source.metadata()?.len();
    let decryptor = Decryptor::new_buffered(BufReader::new(ArmoredReader::new(BufReader::new(source)))).map_err(typed)?;
    if !decryptor.is_scrypt() {
        return Err(Error::unsupported("this file was encrypted for a key, not with a password"));
    }
    let mut identity = scrypt::Identity::new(SecretString::from(password.to_owned()));
    identity.set_max_work_factor(MAX_WORK);
    // The real cost is inside the file and usually equals ours.
    let room = ctx.reserve(1024 << WORK);
    let mut r = decryptor.decrypt(once(&identity as _)).map_err(typed)?;
    drop(room);
    // `photo.png.age` arrives here as `photo.png`.
    let out = ctx.output_named(ctx.name());
    let mut w = BufWriter::new(File::create(&out)?);
    copy(ctx, &mut r, &mut w, size).map_err(|e| match e.code {
        ErrorCode::Corrupt | ErrorCode::Internal => Error::corrupt(format!("damaged or cut short: {}", e.detail)),
        _ => e,
    })?;
    w.flush()?;
    Ok(Outcome::file(out))
}

fn typed(e: DecryptError) -> Error {
    match e {
        DecryptError::DecryptionFailed | DecryptError::KeyDecryptionFailed | DecryptError::NoMatchingKeys => {
            Error::new(ErrorCode::WrongPassword, "wrong password")
        }
        DecryptError::ExcessiveWork { required, .. } => {
            Error::new(ErrorCode::TooLarge, format!("the password check in this file is too expensive (2^{required})"))
        }
        DecryptError::UnknownFormat | DecryptError::InvalidHeader => Error::unsupported("not a file encrypted with age"),
        DecryptError::InvalidMac => Error::corrupt("the header was altered"),
        // A file too short to hold a header ends up here as well.
        DecryptError::Io(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
            Error::unsupported("not a file encrypted with age")
        }
        DecryptError::Io(e) => e.into(),
        e => Error::unsupported(e.to_string()),
    }
}
