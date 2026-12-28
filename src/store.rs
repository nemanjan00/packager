//! The recipes people maintain: manifests, their files and the overrides, in a git
//! repository. Every save is a commit.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rust_embed::Embed;

use crate::git::{Commit, Git, HttpRequest, HttpResponse};
use crate::manifest::{FILE, Files, Manifest, NAME, parse_overrides};
use crate::util::{lock, write_file};

/// Author of what people save in the web UI.
const WEB: &str = "Web UI";

#[derive(Embed)]
#[folder = "."]
#[include = "packages/*/*"]
#[include = "packages/*/files/*"]
#[include = "overrides.yaml"]
struct Seed;

pub struct Store {
    dir: PathBuf,
    git: Git,
    /// Held while files change, so nobody reads or commits half a save.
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
    /// Opens the repository; an empty one starts with the bundled example packages.
    pub fn open(dir: &Path) -> Result<Self> {
        let git = Git::open(dir)?;
        if !dir.join("packages").exists() {
            for f in Seed::iter() {
                let data = Seed::get(&f).ok_or_else(|| anyhow!("missing bundled file {f}"))?;
                write_file(&dir.join(f.as_ref()), &data.data, 0o644)?;
            }
        }
        // Also picks up files that were edited on disk while the service was not running.
        git.commit("packager", "Files found at startup")?;
        Ok(Self { dir: dir.into(), git, write: Mutex::new(()) })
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

    /// A package's recipe, with the commit it comes from.
    pub fn recipe_at(&self, name: &str) -> Result<(Recipe, String)> {
        let _guard = lock(&self.write);
        Ok((self.recipe(name)?, self.git.head()?))
    }

    pub fn history(&self, name: &str) -> Result<Vec<Commit>> {
        let dir = self.package_dir(name)?;
        self.git.log(dir.strip_prefix(&self.dir)?.to_str().context("path is not UTF-8")?)
    }

    pub fn show_commit(&self, id: &str) -> Result<String> {
        self.git.show(id)
    }

    /// Serves git clients. A push changes files, so it waits its turn like any save.
    pub fn git_http(&self, r: HttpRequest) -> Result<HttpResponse> {
        let _guard = lock(&self.write);
        self.git.http(r)
    }

    /// Runs a change and commits it, or leaves everything as it was.
    fn commit(&self, author: &str, message: &str, change: impl FnOnce() -> Result<()>) -> Result<()> {
        change().and_then(|()| self.git.commit(author, message)).inspect_err(|_| {
            if let Err(e) = self.git.reset() {
                eprintln!("recipes: {e:#}");
            }
        })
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
        let verb = if content.is_some() { "save" } else { "delete" };
        self.commit(WEB, &format!("{package}: {verb} {file}"), || self.write_extra(package, file, content))
    }

    fn write_extra(&self, package: &str, file: &str, content: Option<&str>) -> Result<()> {
        if !FILE.is_match(file) {
            bail!("bad file name {file:?}: use letters, digits and . _ + -");
        }
        let path = self.package_dir(package)?.join("files").join(file);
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
        let message = if base.is_empty() { format!("{name}: new package") } else { format!("{name}: edit manifest") };
        self.apply(name, &with(base), &with(text), WEB, &message)
    }

    pub fn save_overrides(&self, base: &str, text: &str) -> Result<()> {
        parse_overrides(text)?;
        let _guard = lock(&self.write);
        let current = self.overrides()?;
        if current != base {
            return Err(Conflict.into());
        }
        self.commit(WEB, "Edit overrides", || write_file(&self.dir.join("overrides.yaml"), text.as_bytes(), 0o644))
    }

    /// Saves a recipe, unless someone else changed it since `base`.
    pub fn apply(&self, name: &str, base: &Recipe, new: &Recipe, author: &str, message: &str) -> Result<()> {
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
        self.commit(author, message, || {
            for (f, c) in new.files.iter().filter(|(f, c)| base.files.get(*f) != Some(c)) {
                self.write_extra(name, f, Some(c))?;
            }
            for f in base.files.keys().filter(|f| !new.files.contains_key(*f)) {
                self.write_extra(name, f, None)?;
            }
            write_file(&self.manifest_path(name)?, new.manifest.as_bytes(), 0o644)?;
            if touches_overrides {
                write_file(&self.dir.join("overrides.yaml"), new.overrides.as_bytes(), 0o644)?;
            }
            Ok(())
        })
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
        s.apply("tmux", &base, &new, "a", "first").unwrap();
        assert_eq!(s.recipe("tmux").unwrap(), new);
        assert!(s.apply("tmux", &base, &new, "a", "first").unwrap_err().is::<Conflict>());
        s.save_file("tmux", "a.patch", Some(&STANDARD.encode("x"))).unwrap();
        assert!(s.apply("tmux", &new, &new, "a", "x").unwrap_err().is::<Conflict>(), "a new file is a change too");
        let base = s.recipe("tmux").unwrap();
        s.apply("tmux", &base, &Recipe { files: Files::new(), ..base.clone() }, "agent", "tmux: tuned").unwrap();
        assert!(s.files("tmux").unwrap().is_empty());
        assert!(s.save_file("tmux", "../package.yaml", None).is_err());
        assert!(s.manifest("../../etc/passwd").is_err());
        assert!(s.save_manifest("htop", "", &new.manifest).is_err());
        let log = s.history("tmux").unwrap();
        assert_eq!((log[0].author.as_str(), log[0].subject.as_str()), ("agent", "tmux: tuned"));
        assert!(s.show_commit(&log[0].id).unwrap().contains("a.patch"));
        assert!(s.show_commit("--output=/tmp/x").is_err());
        assert_eq!(s.recipe_at("tmux").unwrap().1, log[0].id);
        assert_eq!(s.history("htop").unwrap().len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
