//! Signed package repositories, one per distro release. Every publish builds a complete
//! new tree and swaps a symlink, so clients never see half-written metadata.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use walkdir::WalkDir;

use crate::docker::{Docker, Run};
use crate::manifest::Manifest;
use crate::sign::Signer;
use crate::target::{Target, prefer_native};
use crate::util::{link_or_copy, lock, random_id, write_file};

/// One package file in a repository.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Published {
    pub package: String,
    /// The recipe that made it; empty in old entries, where it is the package's name.
    #[serde(default)]
    pub recipe: String,
    pub target: String,
    pub version: String,
    pub release: u32,
    pub rebuild: u32,
    /// Relative to the repository root.
    pub file: String,
    pub build: String,
    pub published_at: DateTime<Utc>,
    #[serde(default)]
    pub checked_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub check_error: Option<String>,
}

impl Published {
    pub fn recipe(&self) -> &str {
        if self.recipe.is_empty() { &self.package } else { &self.recipe }
    }
}

type State = BTreeMap<String, Vec<Published>>;

pub struct Repo {
    dir: PathBuf,
    cache: PathBuf,
    signer: Arc<Signer>,
    targets: Arc<Vec<Target>>,
    state: Mutex<State>,
    publishing: tokio::sync::Mutex<()>,
}

impl Repo {
    pub fn open(dir: PathBuf, cache: PathBuf, signer: Arc<Signer>, targets: Arc<Vec<Target>>) -> Result<Self> {
        std::fs::create_dir_all(dir.join("live"))?;
        std::fs::create_dir_all(dir.join("trees"))?;
        let file = dir.join("state.json");
        let state = if file.exists() { serde_json::from_slice(&std::fs::read(file)?)? } else { State::new() };
        Ok(Self { dir, cache, signer, targets, state: Mutex::new(state), publishing: Default::default() })
    }

    pub fn live(&self) -> PathBuf {
        self.dir.join("live")
    }

    pub fn list(&self) -> State {
        lock(&self.state).clone()
    }

    /// The counter that makes a new build an upgrade over what is published.
    pub fn next_rebuild(&self, t: &Target, m: &Manifest) -> u32 {
        let state = lock(&self.state);
        let published = state.get(&t.release).and_then(|v| v.iter().find(|p| p.target == t.id && p.recipe() == m.name));
        match published {
            Some(p) if p.version == m.version => {
                if t.builder.rebuild.is_empty() {
                    (p.release + p.rebuild + 1).saturating_sub(m.release)
                } else if p.release == m.release {
                    p.rebuild + 1
                } else {
                    0
                }
            }
            _ => 0,
        }
    }

    pub fn set_check(&self, target: &str, recipe: &str, error: Option<String>) -> Result<()> {
        let mut state = lock(&self.state);
        for p in state.values_mut().flatten().filter(|p| p.target == target && p.recipe() == recipe) {
            p.checked_at = Some(Utc::now());
            p.check_error = error.clone();
        }
        self.save(&state)
    }

    fn save(&self, s: &State) -> Result<()> {
        write_file(&self.dir.join("state.json"), &serde_json::to_vec_pretty(s)?, 0o644)
    }

    /// Adds packages, given with their files, replacing older versions. All repositories
    /// are prepared first, and only then does any of them change.
    pub async fn publish(&self, add: Vec<(Published, PathBuf)>) -> Result<()> {
        let _one_at_a_time = self.publishing.lock().await;
        let old = self.list();
        let mut next = State::new();
        let mut files: BTreeMap<(String, String), PathBuf> = BTreeMap::new();
        // A new build replaces everything its recipe had there, also packages it no longer makes.
        for (p, _) in &add {
            let release = self.targets.iter().find(|t| t.id == p.target).map(|t| t.release.clone()).unwrap_or_default();
            let list = next.entry(release.clone()).or_insert_with(|| old.get(&release).cloned().unwrap_or_default());
            list.retain(|q| !(q.target == p.target && q.recipe() == p.recipe()));
        }
        for (p, _) in &add {
            if let Some(q) = next.values().flatten().find(|q| q.target == p.target && q.package == p.package) {
                bail!("{} already publishes a package called {}", q.recipe(), p.package);
            }
        }
        for (mut p, src) in add {
            let t = self.targets.iter().find(|t| t.id == p.target).ok_or_else(|| anyhow!("unknown target {}", p.target))?;
            let name = src.file_name().and_then(|n| n.to_str()).context("package file name")?;
            p.file = format!("{}/{name}", t.builder.repo_path.replace("{machine}", t.machine()));
            let list = next.entry(t.release.clone()).or_insert_with(|| old.get(&t.release).cloned().unwrap_or_default());
            files.insert((t.release.clone(), p.file.clone()), src);
            list.push(p);
        }
        let mut trees = Vec::new();
        for (release, list) in &next {
            trees.push((release, self.tree(release, list, &files).await.with_context(|| format!("index {release}"))?));
        }
        for (release, tree) in trees {
            self.swap(release, &tree)?;
        }
        let mut state = lock(&self.state);
        state.extend(next);
        self.save(&state)
    }

    /// Signs metadata again before it gets old. apt refuses it after two weeks, so that
    /// nobody can keep serving users an outdated repository.
    pub async fn refresh(&self) -> Result<()> {
        let _one_at_a_time = self.publishing.lock().await;
        for (release, list) in self.list().into_iter().filter(|(_, l)| !l.is_empty()) {
            let made = std::fs::read_link(self.live().join(&release)).ok();
            let made = made.as_deref().and_then(|p| p.file_name()?.to_str()?.split_once('@')?.1.get(..8).map(String::from));
            let limit = (Utc::now() - chrono::Duration::days(3)).format("%Y%m%d").to_string();
            if made.is_none_or(|m| m < limit) && self.targets.iter().any(|t| t.release == release) {
                let tree = self.tree(&release, &list, &BTreeMap::new()).await.with_context(|| format!("index {release}"))?;
                self.swap(&release, &tree)?;
            }
        }
        Ok(())
    }

    async fn tree(&self, release: &str, list: &[Published], files: &BTreeMap<(String, String), PathBuf>) -> Result<PathBuf> {
        let targets: Vec<&Target> = self.targets.iter().filter(|t| t.release == release).collect();
        let t = prefer_native(targets.iter().copied()).context("release without targets")?;
        let stamp = Utc::now().format("%Y%m%d%H%M%S");
        let dir = self.dir.join("trees").join(format!("{release}@{stamp}-{}", random_id(4)));
        std::fs::create_dir_all(&dir)?;
        for p in list {
            let live = self.live().join(release).join(&p.file);
            link_or_copy(files.get(&(release.into(), p.file.clone())).unwrap_or(&live), &dir.join(&p.file))?;
        }
        let join = |f: fn(&Target) -> &str| targets.iter().map(|t| f(t)).collect::<Vec<_>>().join(" ");
        let docker = Docker::quiet(&CancellationToken::new());
        let (_, base) = docker.toolchain(&self.cache, t).await?;
        let meta = dir.with_extension("meta");
        docker
            .run(
                t,
                Run {
                    image: &base,
                    script: &format!("mkdir -p /out\n{}", t.builder.index),
                    opts: [
                        "--network",
                        "none",
                        "-e",
                        &format!("ARCHES={}", join(Target::debian_arch)),
                        "-e",
                        &format!("MACHINES={}", join(Target::machine)),
                    ]
                    .map(String::from)
                    .into(),
                    copy_in: vec![(dir.clone(), "/repo".into())],
                    copy_out: vec![("/out".into(), meta.clone())],
                    ..Default::default()
                },
            )
            .await?;
        merge(&meta, &dir)?;
        let (signer, root, rules) = (self.signer.clone(), dir.clone(), t.builder.sign.clone());
        tokio::task::spawn_blocking(move || signer.sign_tree(&root, &rules)).await??;
        Ok(dir)
    }

    /// Points the live symlink at a new tree and keeps only the previous one besides it.
    fn swap(&self, release: &str, tree: &Path) -> Result<()> {
        let link = self.live().join(release);
        let tmp = self.dir.join(format!(".link-{}", random_id(6)));
        std::os::unix::fs::symlink(Path::new("../trees").join(tree.file_name().context("tree name")?), &tmp)?;
        std::fs::rename(&tmp, &link)?;
        let mut old: Vec<PathBuf> = std::fs::read_dir(self.dir.join("trees"))?
            .map(|e| Ok(e?.path()))
            .collect::<std::io::Result<Vec<_>>>()?
            .into_iter()
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&format!("{release}@"))))
            .collect();
        old.sort();
        for p in &old[..old.len().saturating_sub(2)] {
            std::fs::remove_dir_all(p)?;
        }
        Ok(())
    }
}

fn merge(from: &Path, to: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    for e in WalkDir::new(from) {
        let e = e?;
        let dest = to.join(e.path().strip_prefix(from)?);
        if e.file_type().is_dir() {
            std::fs::create_dir_all(&dest)?;
        } else {
            std::fs::rename(e.path(), &dest)?;
            std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o644))?;
        }
    }
    std::fs::remove_dir_all(from)?;
    Ok(())
}
