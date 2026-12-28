//! The repository's OpenPGP key.

use std::path::Path;

use anyhow::{Context, Result, bail};
use pgp::composed::{
    ArmorOptions, CleartextSignedMessage, Deserializable, DetachedSignature, EncryptionCaps, KeyType, SecretKeyParamsBuilder,
    SignedSecretKey,
};
use pgp::crypto::hash::HashAlgorithm;
use pgp::ser::Serialize;
use pgp::types::{KeyDetails, Password};
use rand::rngs::OsRng;

use crate::target::{SignMode, SignRule};
use crate::util::{hex, write_file};

pub struct Signer {
    key: SignedSecretKey,
    secret: String,
    pub public: String,
    pub fingerprint: String,
}

impl Signer {
    /// Reads the private key, creating one on first use. If this file is lost, every user
    /// has to trust a new key, so it belongs in backups.
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            write_file(path, generate()?.as_bytes(), 0o600)?;
        }
        Self::parse(&std::fs::read_to_string(path)?).with_context(|| path.display().to_string())
    }

    fn parse(secret: &str) -> Result<Self> {
        let (key, _) = SignedSecretKey::from_string(secret)?;
        key.verify_bindings()?;
        let public = key.to_public_key().to_armored_string(ArmorOptions::default())?;
        let fingerprint = hex(key.primary_key.fingerprint().as_bytes()).to_uppercase();
        let s = Self { key, secret: secret.into(), public, fingerprint };
        // Fails now, not at the first publish, if the key is locked with a passphrase.
        s.sign(SignMode::Binary, b"test").context("the key cannot sign; it must not have a passphrase")?;
        Ok(s)
    }

    pub fn sign(&self, mode: SignMode, data: &[u8]) -> Result<Vec<u8>> {
        let pw = Password::empty();
        if mode == SignMode::Clearsign {
            let m = CleartextSignedMessage::sign(OsRng, std::str::from_utf8(data)?, &self.key.primary_key, &pw)?;
            return Ok(m.to_armored_string(ArmorOptions::default())?.into_bytes());
        }
        let sig = DetachedSignature::sign_binary_data(OsRng, &self.key.primary_key, &pw, HashAlgorithm::Sha256, data)?;
        Ok(match mode {
            SignMode::Armor => sig.to_armored_string(ArmorOptions::default())?.into_bytes(),
            _ => sig.to_bytes()?,
        })
    }

    pub fn sign_rpm(&self, file: &Path) -> Result<()> {
        let mut p = rpm::Package::open(file)?;
        p.sign(rpm::signature::pgp::Signer::from_asc(&self.secret)?)?;
        let mut b = Vec::new();
        p.write(&mut b)?;
        write_file(file, &b, 0o644)
    }

    /// Applies a builder's rules to a repository tree.
    pub fn sign_tree(&self, root: &Path, rules: &[SignRule]) -> Result<()> {
        let root = glob::Pattern::escape(root.to_str().context("path is not UTF-8")?);
        for r in rules {
            for f in glob::glob(&format!("{root}/{}", r.glob))? {
                let f = f?;
                let name = f.file_name().and_then(|n| n.to_str()).context("file name")?;
                let sig = self.sign(r.mode, &std::fs::read(&f)?)?;
                write_file(&f.with_file_name(r.to.replace("{name}", name)), &sig, 0o644)?;
            }
        }
        Ok(())
    }
}

/// RSA-4096 with SHA-256 is accepted by every apt, dnf and pacman we target.
fn generate() -> Result<String> {
    let params = SecretKeyParamsBuilder::default()
        .key_type(KeyType::Rsa(4096))
        .can_certify(true)
        .can_sign(true)
        .can_encrypt(EncryptionCaps::None)
        .primary_user_id("Packager repository <packager@localhost>".into())
        .build();
    let Ok(params) = params else { bail!("key parameters were rejected") };
    Ok(params.generate(OsRng)?.to_armored_string(ArmorOptions::default())?)
}
