//! The manifests and overrides people maintain. Replaced versions go to history/.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Result, anyhow, bail};
use rust_embed::Embed;

use crate::manifest::{Manifest, NAME, parse_overrides};
use crate::util::{lock, write_file};

#[derive(Embed)]
#[folder = "."]
#[include = "packages/*/package.yaml"]
#[include = "overrides.yaml"]
struct Seed;

pub struct Store {
    dir: PathBuf,
    write: Mutex<()>,
}

/// A manifest and the overrides, as one consistent pair.
#[derive(Debug, Clone, PartialEq)]
pub struct Recipe {
    pub manifest: String,
    pub overrides: String,
}

#[derive(Debug)]
pub struct Conflict;

impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the files changed in the meantime; reload and try again")
    }
}

impl std::error::Error for Conflict {}

impl Store {
    /// Copies the bundled example packages into an empty data directory.
    pub fn open(dir: &Path) -> Result<Self> {
        if !dir.join("packages").exists() {
            for f in Seed::iter() {
                let data = Seed::get(&f).ok_or_else(|| anyhow!("missing bundled file {f}"))?;
                write_file(&dir.join(f.as_ref()), &data.data, 0o644)?;
            }
        }
        Ok(Self { dir: dir.into(), write: Mutex::new(()) })
    }

    fn manifest_path(&self, name: &str) -> Result<PathBuf> {
        if !NAME.is_match(name) {
            bail!("bad package name {name:?}");
        }
        Ok(self.dir.join("packages").join(name).join("package.yaml"))
    }

    pub fn names(&self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(self.dir.join("packages"))? {
            let e = e?;
            if e.path().join("package.yaml").exists() {
                out.extend(e.file_name().into_string());
            }
        }
        out.sort();
        Ok(out)
    }

    pub fn manifest(&self, name: &str) -> Result<Option<String>> {
        read(&self.manifest_path(name)?)
    }

    pub fn overrides(&self) -> Result<String> {
        Ok(read(&self.dir.join("overrides.yaml"))?.unwrap_or_else(|| "{}\n".into()))
    }

    pub fn recipe(&self, name: &str) -> Result<Recipe> {
        let manifest = self.manifest(name)?.ok_or_else(|| anyhow!("no such package {name}"))?;
        Ok(Recipe { manifest, overrides: self.overrides()? })
    }

    /// Saves a manifest if it still equals `base` (empty for a new package).
    pub fn save_manifest(&self, name: &str, base: &str, text: &str) -> Result<()> {
        let overrides = self.overrides()?;
        let with = |m: &str| Recipe { manifest: m.into(), overrides: overrides.clone() };
        self.apply(name, &with(base), &with(text))
    }

    pub fn save_overrides(&self, base: &str, text: &str) -> Result<()> {
        parse_overrides(text)?;
        let _guard = lock(&self.write);
        let current = self.overrides()?;
        if current != base {
            return Err(Conflict.into());
        }
        self.replace(&self.dir.join("overrides.yaml"), &current, text)
    }

    /// Saves both files, unless either was changed by someone else since `base`.
    pub fn apply(&self, name: &str, base: &Recipe, new: &Recipe) -> Result<()> {
        let m = Manifest::parse(&new.manifest)?;
        if m.name != name {
            bail!("the manifest is for {:?}, not {name:?}", m.name);
        }
        parse_overrides(&new.overrides)?;
        let _guard = lock(&self.write);
        let manifest = self.manifest(name)?.unwrap_or_default();
        let overrides = self.overrides()?;
        let touches_overrides = new.overrides != base.overrides;
        if manifest != base.manifest || touches_overrides && overrides != base.overrides {
            return Err(Conflict.into());
        }
        self.replace(&self.manifest_path(name)?, &manifest, &new.manifest)?;
        if touches_overrides {
            self.replace(&self.dir.join("overrides.yaml"), &overrides, &new.overrides)?;
        }
        Ok(())
    }

    fn replace(&self, file: &Path, old: &str, new: &str) -> Result<()> {
        if old == new {
            return Ok(());
        }
        if !old.is_empty() {
            let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S%.3f");
            let name = format!("{}.{stamp}", file.strip_prefix(&self.dir)?.display());
            write_file(&self.dir.join("history").join(name), old.as_bytes(), 0o644)?;
        }
        write_file(file, new.as_bytes(), 0o644)
    }
}

fn read(p: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(p) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_detects_conflicts() {
        let dir = std::env::temp_dir().join(format!("packager-test-{}", crate::util::random_id(6)));
        let s = Store::open(&dir).unwrap();
        assert_eq!(s.names().unwrap(), ["htop", "tmux"]);
        let base = s.recipe("tmux").unwrap();
        let mut new = base.clone();
        new.manifest = new.manifest.replace("release: 1", "release: 2");
        s.apply("tmux", &base, &new).unwrap();
        assert_eq!(s.recipe("tmux").unwrap(), new);
        assert!(s.apply("tmux", &base, &new).unwrap_err().is::<Conflict>());
        assert!(s.manifest("../../etc/passwd").is_err());
        assert!(s.save_manifest("htop", "", &new.manifest).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
