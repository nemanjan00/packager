//! The manifests and overrides people maintain. Replaced versions go to history/.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rust_embed::Embed;

use crate::manifest::{FILE, Files, Manifest, NAME, parse_overrides};
use crate::util::{lock, write_file};

#[derive(Embed)]
#[folder = "."]
#[include = "packages/*/*"]
#[include = "packages/*/files/*"]
#[include = "overrides.yaml"]
struct Seed;

pub struct Store {
    dir: PathBuf,
    write: Mutex<()>,
}

/// Everything a build depends on, as one consistent set.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recipe {
    pub manifest: String,
    pub overrides: String,
    pub files: Files,
}

/// Reads the `files` directory next to a manifest.
pub fn read_files(package: &Path) -> Result<Files> {
    let dir = package.join("files");
    let mut out = Files::new();
    if dir.exists() {
        for e in std::fs::read_dir(dir)? {
            let e = e?;
            let name = e.file_name().into_string().map_err(|n| anyhow!("file name is not UTF-8: {n:?}"))?;
            if e.file_type()?.is_file() && FILE.is_match(&name) {
                out.insert(name, STANDARD.encode(std::fs::read(e.path())?));
            }
        }
    }
    Ok(out)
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
        Ok(Recipe { manifest, overrides: self.overrides()?, files: self.files(name)? })
    }

    fn package_dir(&self, name: &str) -> Result<PathBuf> {
        Ok(self.manifest_path(name)?.with_file_name(""))
    }

    pub fn files(&self, name: &str) -> Result<Files> {
        read_files(&self.package_dir(name)?)
    }

    /// Writes or, without content, removes one file of a package.
    pub fn save_file(&self, package: &str, file: &str, content: Option<&str>) -> Result<()> {
        let _guard = lock(&self.write);
        if self.manifest(package)?.is_none() {
            bail!("no such package {package}");
        }
        self.write_extra(package, file, content)
    }

    fn write_extra(&self, package: &str, file: &str, content: Option<&str>) -> Result<()> {
        if !FILE.is_match(file) {
            bail!("bad file name {file:?}: use letters, digits and . _ + -");
        }
        let path = self.package_dir(package)?.join("files").join(file);
        if let Ok(old) = std::fs::read(&path) {
            self.keep(&path, &old)?;
        }
        match content {
            Some(c) => write_file(&path, &STANDARD.decode(c).context("content is not base64")?, 0o644),
            None => Ok(std::fs::remove_file(&path)?),
        }
    }

    /// Saves a manifest if it still equals `base` (empty for a new package).
    pub fn save_manifest(&self, name: &str, base: &str, text: &str) -> Result<()> {
        let overrides = self.overrides()?;
        let files = if base.is_empty() { Files::new() } else { self.files(name)? };
        let with = |m: &str| Recipe { manifest: m.into(), overrides: overrides.clone(), files: files.clone() };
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

    /// Saves a recipe, unless someone else changed it since `base`.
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
        if manifest != base.manifest || self.files(name)? != base.files || touches_overrides && overrides != base.overrides {
            return Err(Conflict.into());
        }
        for (f, c) in new.files.iter().filter(|(f, c)| base.files.get(*f) != Some(c)) {
            self.write_extra(name, f, Some(c))?;
        }
        for f in base.files.keys().filter(|f| !new.files.contains_key(*f)) {
            self.write_extra(name, f, None)?;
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
            self.keep(file, old.as_bytes())?;
        }
        write_file(file, new.as_bytes(), 0o644)
    }

    /// Puts a version that is about to be replaced into history/.
    fn keep(&self, file: &Path, old: &[u8]) -> Result<()> {
        let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S%.3f");
        let name = format!("{}.{stamp}", file.strip_prefix(&self.dir)?.display());
        write_file(&self.dir.join("history").join(name), old, 0o644)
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
        s.save_file("tmux", "a.patch", Some(&STANDARD.encode("x"))).unwrap();
        assert!(s.apply("tmux", &new, &new).unwrap_err().is::<Conflict>(), "a new file is a change too");
        let base = s.recipe("tmux").unwrap();
        s.apply("tmux", &base, &Recipe { files: Files::new(), ..base.clone() }).unwrap();
        assert!(s.files("tmux").unwrap().is_empty());
        assert!(s.save_file("tmux", "../package.yaml", None).is_err());
        assert!(s.manifest("../../etc/passwd").is_err());
        assert!(s.save_manifest("htop", "", &new.manifest).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
