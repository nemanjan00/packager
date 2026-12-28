//! Small helpers without a better home.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use anyhow::{Context, Result};
use rand::RngCore;
use rand::rngs::OsRng;
use sha2::{Digest, Sha256};

pub fn random_id(bytes: usize) -> String {
    let mut b = vec![0; bytes];
    OsRng.fill_bytes(&mut b);
    hex(&b)
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256(b: &[u8]) -> String {
    hex(&Sha256::digest(b))
}

/// Replaces a file atomically.
pub fn write_file(path: &Path, data: &[u8], mode: u32) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let dir = path.parent().context("path without parent")?;
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_file_name(format!(".tmp-{}", random_id(6)));
    let write = || -> std::io::Result<()> {
        // The mode is set at creation, so a secret is never readable, not even briefly.
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp)?;
        f.write_all(data)?;
        std::fs::rename(&tmp, path)
    };
    write()
        .inspect_err(|_| {
            std::fs::remove_file(&tmp).ok();
        })
        .with_context(|| format!("write {}", path.display()))
}

pub fn link_or_copy(from: &Path, to: &Path) -> Result<()> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if std::fs::hard_link(from, to).is_err() {
        std::fs::copy(from, to).with_context(|| format!("copy {} to {}", from.display(), to.display()))?;
    }
    Ok(())
}

/// Locks even if another thread panicked while holding it: our critical sections only
/// assign plain fields, so the data is still usable.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Shortens text from the middle, keeping more of the end, where errors are.
pub fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.into();
    }
    let head = s.floor_char_boundary(max / 3);
    let tail = s.ceil_char_boundary(s.len() - max * 2 / 3);
    format!("{}\n[... {} bytes cut ...]\n{}", &s[..head], tail - head, &s[tail..])
}

pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

pub fn push_new(to: &mut Vec<String>, item: String) {
    if !to.contains(&item) {
        to.push(item);
    }
}
