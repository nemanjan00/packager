//! Runs builds, keeps their history and publishes them.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, Utc};
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::compare;
use crate::docker::{Docker, Log};
use crate::fetch;
use crate::job::{BuildResult, Job, Output, OwnPackage, Previous};
use crate::known::Known;
use crate::manifest::{Files, Manifest, parse_overrides};
use crate::repo::{Published, Repo};
use crate::sign::Signer;
use crate::store::Recipe;
use crate::target::Target;
use crate::util::{link_or_copy, lock, random_id, write_file};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Queued,
    Running,
    Passed,
    Failed,
    /// Every target passed, but the packages differ between them.
    Inconsistent,
    Canceled,
}

impl Status {
    pub fn done(self) -> bool {
        !matches!(self, Self::Queued | Self::Running)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetState {
    pub id: String,
    pub status: Status,
    pub stage: String,
    pub error: Option<String>,
    pub started: Option<DateTime<Utc>>,
    pub finished: Option<DateTime<Utc>>,
    pub rebuild: u32,
    pub result: Option<BuildResult>,
    /// The build this result was carried over from.
    pub kept_from: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Build {
    pub id: String,
    pub package: String,
    pub version: String,
    pub status: Status,
    pub reason: String,
    /// Set for drafts, which cannot be published.
    pub session: Option<String>,
    pub created: DateTime<Utc>,
    pub finished: Option<DateTime<Utc>>,
    pub auto_publish: bool,
    pub published_at: Option<DateTime<Utc>>,
    pub error: Option<String>,
    pub differences: Vec<String>,
    pub targets: Vec<TargetState>,
    pub manifest: String,
    pub overrides: String,
    #[serde(default)]
    pub files: Files,
    /// Builds of packages that are not published yet, which this one may use.
    #[serde(default)]
    pub with: Vec<String>,
    /// Commit of the recipe, unless it is a draft.
    #[serde(default)]
    pub commit: Option<String>,
    /// Commit of the software itself, for git sources.
    #[serde(default)]
    pub source_commit: Option<String>,
}

impl Build {
    /// The recipe as it was built, with the version of its git source.
    pub fn parsed(&self) -> Result<Manifest> {
        Ok(Manifest::parse(&self.manifest)?.with_version(&self.version))
    }

    pub fn recipe(&self) -> Recipe {
        Recipe { manifest: self.manifest.clone(), overrides: self.overrides.clone(), files: self.files.clone() }
    }
}

pub struct Request {
    pub recipe: Recipe,
    pub commit: Option<String>,
    /// Build this commit of a git source instead of the newest.
    pub source_commit: Option<String>,
    pub targets: Vec<Target>,
    pub reason: String,
    pub session: Option<String>,
    /// Builds of unpublished packages to use, newest first. Only for drafts.
    pub with: Vec<String>,
    pub publish: bool,
    /// Carry over the targets that passed in this build.
    pub keep: Option<Build>,
}

pub struct Builds {
    dir: PathBuf,
    pub cache: PathBuf,
    /// What this service builds for.
    pub targets: Arc<Vec<Target>>,
    /// Also the targets it does not build for, which recipes may mention.
    pub scopes: BTreeSet<String>,
    repo: Arc<Repo>,
    signer: Arc<Signer>,
    pub known: Arc<Known>,
    all: Mutex<BTreeMap<String, Build>>,
    running: Mutex<HashMap<String, Running>>,
    slots: Semaphore,
    cpus: usize,
    memory: u64,
    /// Names of recipes that were just published, so packages that use them get checked.
    pub published: tokio::sync::broadcast::Sender<String>,
}

#[derive(Clone)]
struct Running {
    cancel: CancellationToken,
    /// Cancelled when the build has finished.
    done: CancellationToken,
}

impl Builds {
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        dir: PathBuf,
        cache: PathBuf,
        targets: Arc<Vec<Target>>,
        emulate: bool,
        repo: Arc<Repo>,
        signer: Arc<Signer>,
        known: Arc<Known>,
        parallel: usize,
        memory: u64,
    ) -> Result<Arc<Self>> {
        std::fs::create_dir_all(&dir)?;
        let scopes = targets.iter().flat_map(|t| t.scopes()).map(String::from).collect();
        let targets: Arc<Vec<Target>> = Arc::new(targets.iter().filter(|t| emulate || !t.is_emulated()).cloned().collect());
        let mut all = BTreeMap::new();
        for e in std::fs::read_dir(&dir)? {
            let file = e?.path().join("build.json");
            if !file.exists() {
                continue;
            }
            let mut b: Build = serde_json::from_slice(&std::fs::read(&file)?).with_context(|| file.display().to_string())?;
            if !b.status.done() {
                b.status = Status::Canceled;
                b.error = Some("the service restarted during this build".into());
                b.finished = Some(Utc::now());
                b.targets.iter_mut().filter(|t| !t.status.done()).for_each(|t| t.status = Status::Canceled);
                write_file(&file, &serde_json::to_vec_pretty(&b)?, 0o644)?;
            }
            all.insert(b.id.clone(), b);
        }
        // Builds from before this was recorded still have something to teach.
        for b in all.values() {
            for s in &b.targets {
                learn(&known, &targets, s);
            }
        }
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        Ok(Arc::new(Self {
            dir,
            cache,
            targets,
            scopes,
            repo,
            signer,
            known,
            all: Mutex::new(all),
            running: Default::default(),
            slots: Semaphore::new(parallel),
            cpus: (cores / parallel).max(1),
            memory,
            published: tokio::sync::broadcast::channel(64).0,
        }))
    }

    pub fn get(&self, id: &str) -> Option<Build> {
        lock(&self.all).get(id).cloned()
    }

    /// Newest first, without the bulky parts.
    pub fn list(&self, package: Option<&str>) -> Vec<Build> {
        let all = lock(&self.all);
        all.values()
            .rev()
            .filter(|b| package.is_none_or(|p| b.package == p))
            .map(|b| {
                let mut b = b.clone();
                b.manifest.clear();
                b.overrides.clear();
                b.files.clear();
                b.targets.iter_mut().for_each(|t| t.result = None);
                b
            })
            .collect()
    }

    pub fn log_path(&self, build: &str, target: &str) -> PathBuf {
        self.dir.join(build).join("logs").join(format!("{target}.log"))
    }

    fn save(&self, b: &Build) -> Result<()> {
        write_file(&self.dir.join(&b.id).join("build.json"), &serde_json::to_vec_pretty(b)?, 0o644)
    }

    fn update(&self, id: &str, f: impl FnOnce(&mut Build)) {
        let mut all = lock(&self.all);
        if let Some(b) = all.get_mut(id) {
            f(b);
            if let Err(e) = self.save(b) {
                eprintln!("save build {id}: {e:#}");
            }
        }
    }

    fn update_target(&self, id: &str, target: &str, f: impl FnOnce(&mut TargetState)) {
        self.update(id, |b| b.targets.iter_mut().filter(|t| t.id == target).take(1).for_each(f_once(f)));
    }

    /// Queues a build and returns at once.
    pub fn start(self: &Arc<Self>, mut r: Request) -> Result<Build> {
        let manifest = Arc::new(Manifest::parse(&r.recipe.manifest)?);
        let overrides = Arc::new(parse_overrides(&r.recipe.overrides)?);
        let scopes: Vec<&str> = self.scopes.iter().map(String::as_str).collect();
        manifest.check_files(&r.recipe.files, &scopes)?;
        if r.targets.is_empty() {
            bail!("no targets selected");
        }
        r.targets.retain(|t| t.takes(&manifest));
        if r.targets.is_empty() {
            bail!("the recipe needs bundle: to be built for these targets");
        }
        let now = Utc::now();
        let id = format!("{}-{}", now.format("%Y%m%d-%H%M%S"), random_id(3));
        let mut targets = Vec::new();
        for t in &r.targets {
            let kept =
                r.keep.as_ref().and_then(|k| Some((k, k.targets.iter().find(|s| s.id == t.id && s.status == Status::Passed)?)));
            targets.push(match kept {
                Some((k, s)) => {
                    let mut s = s.clone();
                    s.kept_from.get_or_insert_with(|| k.id.clone());
                    for o in s.result.as_ref().context("passed target without a result")?.outputs(&manifest.name) {
                        link_or_copy(&self.dir.join(&k.id).join(&o.file), &self.dir.join(&id).join(&o.file))?;
                    }
                    link_or_copy(&self.log_path(&k.id, &t.id), &self.log_path(&id, &t.id))?;
                    s
                }
                None => TargetState {
                    id: t.id.clone(),
                    status: Status::Queued,
                    stage: String::new(),
                    error: None,
                    started: None,
                    finished: None,
                    rebuild: self.repo.next_rebuild(t, &manifest),
                    result: None,
                    kept_from: None,
                },
            });
        }
        let b = Build {
            id: id.clone(),
            package: manifest.name.clone(),
            version: manifest.version.clone(),
            status: Status::Queued,
            reason: r.reason,
            auto_publish: r.publish && r.session.is_none(),
            session: r.session,
            created: now,
            finished: None,
            published_at: None,
            error: None,
            differences: vec![],
            targets,
            manifest: r.recipe.manifest,
            overrides: r.recipe.overrides,
            files: r.recipe.files,
            with: r.with,
            commit: r.commit,
            source_commit: r.source_commit,
        };
        self.save(&b)?;
        lock(&self.all).insert(id.clone(), b.clone());
        let run = Running { cancel: CancellationToken::new(), done: CancellationToken::new() };
        lock(&self.running).insert(id.clone(), run.clone());
        let this = self.clone();
        tokio::spawn(async move {
            // A second task, so that even a panic ends in a finished build.
            let inner = {
                let (this, id, cancel) = (this.clone(), id.clone(), run.cancel.clone());
                tokio::spawn(async move { this.run(&id, manifest, overrides, r.targets, cancel).await })
            };
            let (status, error) = match inner.await {
                Ok(r) => r,
                Err(e) => (Status::Failed, Some(format!("internal error: {e}"))),
            };
            this.update(&id, |b| {
                b.status = status;
                b.error = error;
                b.finished = Some(Utc::now());
            });
            lock(&this.running).remove(&id);
            run.done.cancel();
        });
        Ok(b)
    }

    async fn run(
        self: &Arc<Self>,
        id: &str,
        manifest: Arc<Manifest>,
        overrides: Arc<crate::manifest::Overrides>,
        targets: Vec<Target>,
        cancel: CancellationToken,
    ) -> (Status, Option<String>) {
        self.update(id, |b| b.status = Status::Running);
        let pinned = self.get(id).and_then(|b| b.source_commit);
        let source = tokio::select! {
            r = self.source(id, &manifest, pinned.as_deref()) => r,
            _ = cancel.cancelled() => Err(anyhow!("canceled")),
        };
        let source = match source {
            Ok(s) => s,
            Err(e) => {
                let status = if cancel.is_cancelled() { Status::Canceled } else { Status::Failed };
                let msg = format!("source: {e:#}");
                self.update(id, |b| {
                    for t in b.targets.iter_mut().filter(|t| !t.status.done()) {
                        t.status = status;
                        t.error = Some(msg.clone());
                    }
                });
                return (status, Some(msg));
            }
        };
        let mut manifest = manifest;
        if let Some((commit, version)) = &source.git {
            manifest = Arc::new(Manifest::clone(&manifest).with_version(version));
            self.update(id, |b| {
                b.version = version.clone();
                b.source_commit = Some(commit.clone());
                for s in b.targets.iter_mut().filter(|s| !s.status.done()) {
                    if let Some(t) = targets.iter().find(|t| t.id == s.id) {
                        s.rebuild = self.repo.next_rebuild(t, &manifest);
                    }
                }
            });
        }
        let source = source.path;
        let kept: Vec<String> = self
            .get(id)
            .map(|b| b.targets.into_iter().filter(|t| t.status == Status::Passed).map(|t| t.id).collect())
            .unwrap_or_default();
        join_all(targets.iter().filter(|t| !kept.contains(&t.id)).map(|t| {
            let (manifest, overrides, source, cancel) = (manifest.clone(), overrides.clone(), source.clone(), cancel.clone());
            self.run_target(id, t, manifest, overrides, source, cancel)
        }))
        .await;
        // The staged trees are large, and packed by now.
        tokio::fs::remove_dir_all(self.dir.join(id).join("stage")).await.ok();

        let Some(b) = self.get(id) else { return (Status::Failed, Some("the build disappeared".into())) };
        let results: Vec<&BuildResult> = b.targets.iter().filter_map(|t| t.result.as_ref()).collect();
        let differences = compare::differences(&manifest.compare, &results);
        self.update(id, |b| b.differences = differences.clone());
        let bad = b.targets.iter().filter(|t| t.status != Status::Passed).count();
        if cancel.is_cancelled() {
            (Status::Canceled, Some("canceled".into()))
        } else if bad > 0 {
            (Status::Failed, Some(format!("{bad} of {} targets failed", b.targets.len())))
        } else if !differences.is_empty() {
            (Status::Inconsistent, Some("the packages differ between targets".into()))
        } else if b.auto_publish
            && let Err(e) = self.release(&b).await
        {
            (Status::Passed, Some(format!("not published: {e:#}")))
        } else {
            (Status::Passed, None)
        }
    }

    async fn run_target(
        self: &Arc<Self>,
        id: &str,
        t: &Target,
        manifest: Arc<Manifest>,
        overrides: Arc<crate::manifest::Overrides>,
        source: PathBuf,
        cancel: CancellationToken,
    ) {
        let slot = tokio::select! {
            s = self.slots.acquire() => s,
            _ = cancel.cancelled() => {
                self.update_target(id, &t.id, |s| s.status = Status::Canceled);
                return;
            }
        };
        let Some(b) = self.get(id) else { return };
        let rebuild = b.targets.iter().find(|s| s.id == t.id).map_or(0, |s| s.rebuild);
        let files = b.files;
        self.update_target(id, &t.id, |s| {
            s.status = Status::Running;
            s.started = Some(Utc::now());
        });
        let result = async {
            let log = Log::create(&self.log_path(id, &t.id))?;
            let (this, build, target) = (self.clone(), id.to_string(), t.id.clone());
            let job = Job {
                manifest,
                overrides,
                files: Arc::new(files),
                own: Arc::new(self.own_packages(t, &b.package, &b.with)),
                previous: Arc::new(self.previous(t, &b.package)),
                target: t.clone(),
                source,
                rebuild,
                cache: self.cache.clone(),
                dir: self.dir.join(id),
                docker: Docker { log: log.clone(), cancel: cancel.clone(), cpus: self.cpus, memory: self.memory },
                signer: Some(self.signer.clone()),
                on_stage: Box::new(move |stage| this.update_target(&build, &target, |s| s.stage = stage.into())),
            };
            let r = job.build().await;
            match &r {
                Ok(r) => {
                    let files: String = r.outputs(&b.package).iter().map(|o| format!("{}\n", o.file)).collect();
                    log.write(format!("\n=== passed ===\n{files}").as_bytes());
                }
                Err(e) => log.write(format!("\n=== failed ===\n{e:#}\n").as_bytes()),
            }
            r
        }
        .await;
        drop(slot);
        self.update_target(id, &t.id, |s| {
            s.finished = Some(Utc::now());
            match result {
                Ok(r) => {
                    s.status = Status::Passed;
                    s.result = Some(r);
                }
                Err(e) => {
                    s.status = if cancel.is_cancelled() { Status::Canceled } else { Status::Failed };
                    s.error = Some(format!("{e:#}"));
                }
            }
        });
        if let Some(s) = self.get(id).and_then(|b| b.targets.into_iter().find(|s| s.id == t.id)) {
            learn(&self.known, &self.targets, &s);
        }
    }

    /// Waits until a build is finished.
    pub async fn wait(&self, id: &str) -> Result<Build> {
        let done = lock(&self.running).get(id).map(|r| r.done.clone());
        if let Some(d) = done {
            d.cancelled().await;
        }
        self.get(id).ok_or_else(|| anyhow!("no build {id}"))
    }

    pub fn cancel(&self, id: &str) -> bool {
        lock(&self.running).get(id).inspect(|r| r.cancel.cancel()).is_some()
    }

    /// Publishes a finished build. Only complete, consistent, non-draft builds qualify.
    pub async fn publish(&self, id: &str) -> Result<()> {
        let b = self.get(id).ok_or_else(|| anyhow!("no build {id}"))?;
        if b.session.is_some() {
            bail!("this is a draft build; apply the draft and build again");
        }
        if b.status != Status::Passed {
            bail!("only a passed build can be published");
        }
        self.release(&b).await?;
        self.update(id, |b| b.error = None);
        Ok(())
    }

    async fn release(&self, b: &Build) -> Result<()> {
        if b.published_at.is_some() {
            bail!("already published");
        }
        let m = b.parsed()?;
        let now = Utc::now();
        let mut add = Vec::new();
        for s in &b.targets {
            let t = self.targets.iter().find(|t| t.id == s.id).ok_or_else(|| anyhow!("target {} no longer exists", s.id))?;
            // A published file name must never come back with different content.
            if s.rebuild < self.repo.next_rebuild(t, &m) {
                bail!("{}: a newer build of this version is already published, build again", s.id);
            }
            for o in s.result.as_ref().context("target without a result")?.outputs(&m.name) {
                let p = Published {
                    package: o.name,
                    recipe: m.name.clone(),
                    target: s.id.clone(),
                    version: m.version.clone(),
                    release: m.release,
                    rebuild: s.rebuild,
                    file: String::new(),
                    build: b.id.clone(),
                    published_at: now,
                    checked_at: None,
                    check_error: None,
                };
                add.push((p, self.dir.join(&b.id).join(o.file)));
            }
        }
        self.repo.publish(add).await?;
        self.update(&b.id, |b| b.published_at = Some(now));
        let _ = self.published.send(m.name.clone());
        Ok(())
    }

    /// What we published for a target, except by one recipe, for others to build on. Builds
    /// in `with` add recipes that are not published for it.
    pub fn own_packages(&self, t: &Target, except: &str, with: &[String]) -> Vec<OwnPackage> {
        let mut out = Vec::new();
        let mut have = BTreeSet::from([except.to_string()]);
        for p in self.repo.list().remove(&t.release).unwrap_or_default() {
            if p.target != t.id || p.recipe() == except {
                continue;
            }
            let Some(o) = self.output(&p) else { continue };
            let file = self.repo.live().join(&t.release).join(&p.file);
            have.insert(p.recipe().into());
            out.push(OwnPackage { name: p.package, file, provides: o.provides, needs: o.own });
        }
        for b in with.iter().filter_map(|id| self.get(id)) {
            let passed = b.targets.iter().find(|s| s.id == t.id && s.status == Status::Passed);
            let Some(r) = passed.and_then(|s| s.result.as_ref()).filter(|_| !have.contains(&b.package)) else { continue };
            for o in r.outputs(&b.package) {
                let file = self.dir.join(&b.id).join(&o.file);
                out.push(OwnPackage { name: o.name, file, provides: o.provides, needs: o.own });
            }
            have.insert(b.package);
        }
        out
    }

    fn previous(&self, t: &Target, recipe: &str) -> Previous {
        let mut out = Previous::default();
        for p in self.repo.list().remove(&t.release).unwrap_or_default() {
            if p.target == t.id && p.recipe() == recipe {
                out.files.push(self.repo.live().join(&t.release).join(&p.file));
                out.own.extend(self.output(&p).map(|o| o.own).unwrap_or_default());
            }
        }
        out
    }

    /// The commit of a git source that is published now.
    pub fn published_commit(&self, recipe: &str) -> Option<String> {
        let latest = self.repo.list().into_values().flatten().filter(|p| p.recipe() == recipe).max_by_key(|p| p.published_at)?;
        self.get(&latest.build)?.source_commit
    }

    pub fn published_targets(&self, recipe: &str) -> BTreeSet<String> {
        self.repo.list().into_values().flatten().filter(|p| p.recipe() == recipe).map(|p| p.target).collect()
    }

    /// What the build recorded about a published package.
    pub fn output(&self, p: &Published) -> Option<Output> {
        let all = lock(&self.all);
        let r = all.get(&p.build)?.targets.iter().find(|s| s.id == p.target)?.result.as_ref()?;
        r.outputs(p.recipe()).into_iter().find(|o| o.name == p.package)
    }

    /// Reinstalls published packages in today's distro images: all of them, or those that
    /// need what a recipe just published. Packages that stopped working are rebuilt, and
    /// published if they pass.
    pub async fn recheck(self: &Arc<Self>, users_of: Option<&str>) -> Result<()> {
        // All packages of a recipe are installed together, as they were when it was built.
        let mut groups: BTreeMap<(String, String), Vec<Published>> = BTreeMap::new();
        let all: Vec<Published> = self.repo.list().into_values().flatten().collect();
        for p in &all {
            groups.entry((p.recipe().into(), p.target.clone())).or_default().push(p.clone());
        }
        if let Some(recipe) = users_of {
            let changed: BTreeSet<&str> = all.iter().filter(|p| p.recipe() == recipe).map(|p| p.package.as_str()).collect();
            let uses = |p: &Published| self.output(p).is_some_and(|o| o.own.iter().any(|n| changed.contains(n.as_str())));
            groups.retain(|(r, _), v| r != recipe && v.iter().any(uses));
        }
        let checks = groups.iter().map(|((recipe, target), v)| async move {
            let _slot = self.slots.acquire().await?;
            let (Some(t), Some(b)) = (self.targets.iter().find(|t| t.id == *target), self.get(&v[0].build)) else {
                return Ok(None);
            };
            let error = self.retest(t, &b, v).await.err().map(|e| format!("{e:#}"));
            self.repo.set_check(target, recipe, error.clone())?;
            Ok::<_, anyhow::Error>(error.map(|_| (b, t.clone())))
        });
        let mut broken: BTreeMap<String, (Build, Vec<Target>)> = BTreeMap::new();
        for r in join_all(checks).await {
            if let Some((b, t)) = r? {
                broken.entry(b.id.clone()).or_insert_with(|| (b, vec![])).1.push(t);
            }
        }
        for (_, (b, targets)) in broken {
            self.start(Request {
                recipe: b.recipe(),
                commit: b.commit,
                source_commit: b.source_commit,
                targets,
                reason: "the published package stopped working".into(),
                session: None,
                with: vec![],
                publish: true,
                keep: None,
            })?;
        }
        Ok(())
    }

    async fn source(&self, id: &str, m: &Manifest, commit: Option<&str>) -> Result<fetch::Fetched> {
        let source = fetch::source(&self.cache, &m.source, commit).await?;
        fetch::extra(&self.cache, &m.extra_sources).await?;
        let files = self.get(id).map(|b| b.files).unwrap_or_default();
        fetch::check_signature(&self.cache, &m.source, &source.path, &files).await?;
        Ok(source)
    }

    async fn retest(&self, t: &Target, b: &Build, packages: &[Published]) -> Result<()> {
        let docker = Docker { cpus: self.cpus, memory: self.memory, ..Docker::quiet(&CancellationToken::new()) };
        let (clean, _) = docker.toolchain(&self.cache, t).await?;
        let files: Vec<PathBuf> = packages.iter().map(|p| self.repo.live().join(&t.release).join(&p.file)).collect();
        let own = packages.iter().filter_map(|p| self.output(p)).flat_map(|o| o.own).collect();
        let job = Job {
            manifest: Arc::new(b.parsed()?),
            overrides: Default::default(),
            files: Default::default(),
            own: Arc::new(self.own_packages(t, &b.package, &[])),
            previous: Default::default(),
            target: t.clone(),
            source: PathBuf::new(),
            rebuild: 0,
            cache: self.cache.clone(),
            dir: PathBuf::new(),
            docker,
            signer: None,
            on_stage: Box::new(|_| {}),
        };
        job.test(&clean, &files, &own).await
    }
}

/// Remembers which packages a passed target used.
fn learn(known: &Known, targets: &[Target], s: &TargetState) {
    let (Some(r), Some(t)) = (&s.result, targets.iter().find(|t| t.id == s.id)) else { return };
    if t.builder.bundle {
        return; // the names are those of the distro it is made on
    }
    let names = if r.names.is_empty() { &r.build_deps } else { &r.names };
    known.proven(&t.release, names, s.finished.unwrap_or_default());
}

/// Adapts a FnOnce for `for_each` on an iterator of at most one item.
fn f_once<T>(f: impl FnOnce(&mut T)) -> impl FnMut(&mut T) {
    let mut f = Some(f);
    move |t| {
        if let Some(f) = f.take() {
            f(t);
        }
    }
}
