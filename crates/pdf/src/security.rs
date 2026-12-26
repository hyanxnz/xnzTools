//! Adding and removing password protection.

use crate::doc::Pdf;
use crate::meta::set_random_id;
use lopdf::encryption::crypt_filters::{Aes256CryptFilter, CryptFilter};
use lopdf::{EncryptionState, EncryptionVersion, Permissions};
use rand::RngExt as _;
use rand::distr::Alphanumeric;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use xnz_core::{Category, Ctx, Error, ErrorCode, FileKind, Outcome, Param, Params, Produces, Registry, Result, ToolSpec};

pub fn register(r: &mut Registry) {
    let each = |id| ToolSpec::each(id, Category::Pdf, &[FileKind::Pdf], Produces::Same);
    r.each(
        each("pdf.protect").suffix("-protected").params(vec![
            Param::password("password").required(),
            Param::bool("allow_print", true),
            Param::bool("allow_copy", true),
            Param::bool("allow_edit", true),
            Param::password("owner_password").advanced(),
        ]),
        protect,
    );
    r.each(each("pdf.unlock").suffix("-unlocked").params(vec![Param::password("password")]), unlock);
}

/// The key derivation ignores anything beyond this many bytes.
const MAX_PASSWORD: usize = 127;

fn protect(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let user = p.str("password");
    let owner = p.opt_str("owner_password").filter(|o| !o.is_empty());
    for (key, value) in [("password", user), ("owner_password", owner.unwrap_or_default())] {
        if value.len() > MAX_PASSWORD {
            return Err(Error::param(key, "too long"));
        }
    }
    if owner == Some(user) {
        return Err(Error::param("owner_password", "must differ from the password that opens the file"));
    }
    // Lets a file be protected again with the same password, for example to change what is allowed.
    let mut pdf = Pdf::open(input, Some(user)).map_err(|e| match e.code {
        ErrorCode::WrongPassword => Error::new(ErrorCode::PasswordRequired, "already protected; remove its password first"),
        _ => e,
    })?;
    ctx.step(1, 3)?;

    // Whoever holds the owner password can lift every restriction, so when none was chosen nobody does.
    let random: String;
    let owner = match owner {
        Some(owner) => owner,
        None => {
            random = rand::rng().sample_iter(Alphanumeric).take(40).map(char::from).collect();
            &random
        }
    };
    // Screen readers are always allowed.
    let mut permissions = Permissions::COPYABLE_FOR_ACCESSIBILITY;
    if p.bool("allow_print") {
        permissions |= Permissions::PRINTABLE | Permissions::PRINTABLE_IN_HIGH_QUALITY;
    }
    if p.bool("allow_copy") {
        permissions |= Permissions::COPYABLE;
    }
    if p.bool("allow_edit") {
        permissions |= Permissions::MODIFIABLE | Permissions::ANNOTABLE | Permissions::FILLABLE | Permissions::ASSEMBLABLE;
    }
    let mut key = [0u8; 32];
    rand::rng().fill(&mut key);
    let filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
    let version = EncryptionVersion::V5 {
        encrypt_metadata: true,
        crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]),
        file_encryption_key: &key,
        stream_filter: b"StdCF".to_vec(),
        string_filter: b"StdCF".to_vec(),
        owner_password: owner,
        user_password: user,
        permissions,
    };
    let state = EncryptionState::try_from(version).map_err(|e| Error::param("password", e.to_string()))?;
    pdf.doc.prune_objects();
    if !pdf.doc.trailer.has(b"ID") {
        set_random_id(&mut pdf.doc);
    }
    pdf.doc.encrypt(&state).map_err(Error::internal)?;
    ctx.step(2, 3)?;
    let out = ctx.output("pdf");
    pdf.save(&out)?;
    Ok(Outcome::file(out))
}

fn unlock(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let mut pdf = Pdf::input(ctx, input, p)?;
    if !pdf.doc.was_encrypted() {
        return Err(Error::new(ErrorCode::NothingToDo, "this PDF is not protected"));
    }
    let out = ctx.output("pdf");
    pdf.save(&out)?;
    Ok(Outcome::file(out))
}
