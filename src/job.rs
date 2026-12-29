//! Builds one package for one target.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::contents::{self, Entry, Part};
use crate::docker::{Docker, Run};
use crate::fetch;
use crate::manifest::{BuildSteps, Capability, Files, Manifest, Overrides, PACKAGE, Permission, Runtime, RuntimeDep, Service};
use crate::sign::Signer;
use crate::target::Target;
use crate::util::{push_new, shell_quote, write_file};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BuildResult {
    pub target: String,
    /// The main package's file, relative to the build directory.
    pub package: String,
    pub build_deps: BTreeMap<String, String>,
    /// Every capability of the recipe, runtime ones included, and its package.
    #[serde(default)]
    pub names: BTreeMap<String, String>,
    pub requires: Vec<String>,
    pub recommends: Vec<String>,
    pub suggests: Vec<String>,
    /// ELF file -> sonames it links.
    pub needed: BTreeMap<String, Vec<String>>,
    /// Installed files, with the library directory normalised.
    pub files: Vec<String>,
    /// Every package made. Missing in builds from before packages could be split.
    #[serde(default)]
    pub outputs: Vec<Output>,
}

/// One package file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Output {
    pub name: String,
    pub file: String,
    pub requires: Vec<String>,
    pub recommends: Vec<String>,
    pub suggests: Vec<String>,
    /// Capabilities other recipes can use.
    #[serde(default)]
    pub provides: BTreeSet<String>,
    /// Packages from our own repository that it needs, also ones of the same recipe.
    #[serde(default)]
    pub own: Vec<String>,
}

impl BuildResult {
    pub fn outputs(&self, recipe: &str) -> Vec<Output> {
        if !self.outputs.is_empty() {
            return self.outputs.clone();
        }
        vec![Output {
            name: recipe.into(),
            file: self.package.clone(),
            requires: self.requires.clone(),
            recommends: self.recommends.clone(),
            suggests: self.suggests.clone(),
            ..Default::default()
        }]
    }
}

/// A package we published for this target, which other recipes may build on.
#[derive(Debug, Clone)]
pub struct OwnPackage {
    pub name: String,
    pub file: PathBuf,
    pub provides: BTreeSet<String>,
    pub needs: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Previous {
    pub files: Vec<PathBuf>,
    /// Our other packages that they need.
    pub own: BTreeSet<String>,
}

/// The packages with these names and everything of ours that they need in turn.
pub fn closure<'o>(own: &'o [OwnPackage], names: &BTreeSet<String>) -> Vec<&'o OwnPackage> {
    let mut seen = BTreeSet::new();
    let mut todo: Vec<&str> = names.iter().map(String::as_str).collect();
    while let Some(n) = todo.pop() {
        if let Some(p) = own.iter().find(|p| p.name == n)
            && seen.insert(p.name.as_str())
        {
            todo.extend(p.needs.iter().map(String::as_str));
        }
    }
    own.iter().filter(|p| seen.contains(p.name.as_str())).collect()
}

pub struct Job {
    pub manifest: Arc<Manifest>,
    pub overrides: Arc<Overrides>,
    pub files: Arc<Files>,
    pub own: Arc<Vec<OwnPackage>>,
    /// What this recipe has published for the target now, to test the upgrade from it.
    pub previous: Arc<Previous>,
    pub target: Target,
    pub source: PathBuf,
    /// How often this version was already published for the target.
    pub rebuild: u32,
    /// Shared between builds: sources and image digests.
    pub cache: PathBuf,
    /// Only this build: stage/<target> and dist/<target>.
    pub dir: PathBuf,
    pub docker: Docker,
    pub signer: Option<Arc<Signer>>,
    pub on_stage: Box<dyn Fn(&str) + Send + Sync>,
}

/// Prints what scripts need beyond their interpreter: "python<TAB>file<TAB>name" and
/// "perl<TAB><TAB>module" for each module in "$@" that plain Perl does not have.
const SCRIPT_SCAN: &str = r#"python3 - <<'PY'
import os
from packaging.requirements import Requirement
for d, _, files in os.walk('/stage/usr'):
    if d.endswith(('.dist-info', '.egg-info')):
        for n in ('METADATA', 'PKG-INFO'):
            if n in files:
                path = os.path.join(d, n)
                for line in open(path, encoding='utf-8').read().split('\n\n')[0].splitlines():
                    if line.startswith('Requires-Dist:'):
                        r = Requirement(line.split(':', 1)[1].strip())
                        if r.marker is None or r.marker.evaluate({'extra': ''}):
                            print('python', path[len('/stage'):], r.name, sep='\t')
                break
PY
for m; do perl "-M$m" -e 1 2> /dev/null || printf 'perl\t\t%s\n' "$m"; done"#;

/// What one package needs, collected from every source.
#[derive(Default)]
struct Needs {
    requires: Vec<String>,
    /// Other packages of the same recipe.
    siblings: BTreeSet<String>,
    own: BTreeSet<String>,
}

impl Job {
    fn stage(&self, name: &str) {
        self.docker.log.write(format!("\n=== {name} ===\n").as_bytes());
        (self.on_stage)(name);
    }

    fn stage_dir(&self) -> PathBuf {
        self.dir.join("stage").join(&self.target.id)
    }

    pub async fn build(&self) -> Result<BuildResult> {
        let (m, t) = (&self.manifest, &self.target);
        self.stage("toolchain");
        let (clean, base) = self.docker.toolchain(&self.cache, t).await?;

        self.stage("resolve");
        let subs: Vec<&Runtime> = t.subs(m).map(|p| &p.runtime).collect();
        let mut wants: Vec<Vec<String>> = m.build_requires.iter().map(|c| vec![c.clone()]).collect();
        wants.extend(std::iter::once(&m.runtime).chain(subs).flat_map(|r| r.all()).map(|d| d.needs.clone()));
        let (mut names, mut own) = self.resolve(&base, &wants).await?;
        let build_deps: BTreeMap<String, String> = m.build_requires.iter().map(|c| (c.clone(), names[c].clone())).collect();

        self.stage("install");
        let image = self.install(&base, &build_deps, &own).await?;
        self.verify(&image).await?;

        self.stage("build");
        self.compile(&image).await?;
        let root = self.stage_dir();
        let entries = contents::read(&root)?;
        self.check_permissions(&root, &entries)?;
        let mut res = BuildResult { target: t.id.clone(), build_deps, ..Default::default() };
        for e in &entries {
            if !e.needed.is_empty() {
                res.needed.insert(e.path.clone(), e.needed.clone());
            }
            // Files for some distros only are meant to differ, so not a sign of a lost feature.
            if !m.files.iter().any(|f| f.to == e.path && !f.only.is_empty()) {
                res.files.push(contents::normal(&e.path));
            }
        }
        let parts = contents::split(m, t, entries)?;
        for s in &m.services {
            let unit = format!("/usr/lib/systemd/system/{}", s.unit);
            if !parts.iter().any(|p| p.has(&unit)) {
                bail!("services: the build did not install {unit}");
            }
        }

        self.stage("scan");
        let mut found = self.scan_scripts(&base, &parts).await?;
        let optional = self.scan_shell(&base, &parts, &mut found).await?;
        let wants: Vec<Vec<String>> = found.iter().flatten().map(|c| vec![c.clone()]).collect();
        let offered: Vec<BTreeSet<String>> = parts.iter().map(|p| contents::provides(&p.entries)).collect();
        let wants: Vec<Vec<String>> = wants.into_iter().filter(|w| !offered.iter().any(|o| o.contains(&w[0]))).collect();
        let (more, more_own) = self
            .resolve(&base, &wants)
            .await
            .context("dependencies of installed scripts; list ones that are not needed under runtime: ignore")?;
        names.extend(more);
        own.extend(more_own);
        names.extend(optional.iter().flatten().map(|(c, p)| (c.clone(), p.clone())));
        // Libraries come in through devel packages, so everything of ours that is installed counts.
        own = closure(&self.own, &own).into_iter().map(|p| p.name.clone()).collect();
        let mut needs = Vec::new();
        for (part, auto) in parts.iter().zip(&found) {
            needs.push(self.needs(&image, part, &parts, &offered, auto, &names, &own).await?);
        }

        self.stage("pack");
        let version = format!("{}-{}", m.version, self.release());
        let trees = self.lay_out(&root, &parts)?;
        for (i, part) in parts.iter().enumerate() {
            let n = &needs[i];
            let mut requires = n.requires.clone();
            for s in &n.siblings {
                push_new(&mut requires, t.builder.exact.replace("{name}", s).replace("{version}", &version));
            }
            let runtime = part.sub.map_or(&m.runtime, |s| &s.runtime);
            let mut recommends = relations(&runtime.recommends, &names);
            for p in optional[i].values().filter(|p| !requires.contains(p)) {
                if !recommends.iter().any(|(n, _)| n == p) {
                    recommends.push((p.clone(), "used by some scripts".into()));
                }
            }
            let suggests = relations(&runtime.suggests, &names);
            let mut image = base.clone();
            if t.builder.bundle {
                // What would be dependencies elsewhere has to be there to be copied.
                let name = |d: &String| d.split([' ', '|', '(']).next().unwrap_or_default().to_string();
                let all = requires.iter().chain(recommends.iter().map(|(n, _)| n)).map(name).map(|n| (n.clone(), n));
                image = self.install(&base, &all.collect(), &BTreeSet::new()).await?;
            }
            let file = self.pack(&image, part, &trees[i], &requires, &recommends, &suggests).await?;
            res.outputs.push(Output {
                name: part.name.clone(),
                file,
                requires,
                recommends: recommends.into_iter().map(|(n, _)| n).collect(),
                suggests: suggests.into_iter().map(|(n, _)| n).collect(),
                provides: offered[i].clone(),
                own: n.own.union(&n.siblings).cloned().collect(),
            });
        }
        let main = res.outputs[0].clone();
        (res.package, res.requires, res.recommends, res.suggests) = (main.file, main.requires, main.recommends, main.suggests);
        res.names = names;

        self.stage("test");
        let files: Vec<PathBuf> = res.outputs.iter().map(|o| self.dir.join(&o.file)).collect();
        let own = res.outputs.iter().flat_map(|o| o.own.clone()).collect();
        self.test(&clean, &files, &own).await?;
        self.test_upgrade(&clean, &files, &own).await?;
        Ok(res)
    }

    /// Finds a package for each want: a list of alternatives, keyed by joining them with "|".
    /// The distro comes first; our own packages fill in what it does not have. The second
    /// value names those.
    async fn resolve(&self, base: &str, wants: &[Vec<String>]) -> Result<(BTreeMap<String, String>, BTreeSet<String>)> {
        let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut ask = Vec::new();
        for c in wants.iter().flatten() {
            match self.target.lookup(&self.overrides, &Capability::parse(c)?) {
                Some(p) => {
                    found.insert(c.clone(), vec![p.into()]);
                }
                None => push_new(&mut ask, c.clone()),
            }
        }
        if !ask.is_empty() {
            found.extend(find_packages(&self.docker, &self.target, base, ask.clone()).await?);
        }
        let mut ours = BTreeSet::new();
        for want in wants {
            if want.iter().any(|c| found.contains_key(c)) {
                continue;
            }
            let hit = want.iter().find_map(|c| Some((c, self.own.iter().find(|p| p.provides.contains(c))?)));
            if let Some((c, p)) = hit {
                found.insert(c.clone(), vec![p.name.clone()]);
                ours.insert(p.name.clone());
            }
        }
        Ok((pick(wants, &found)?, ours))
    }

    /// Makes the image to build in: the toolchain plus the build dependencies.
    async fn install(&self, base: &str, build_deps: &BTreeMap<String, String>, own: &BTreeSet<String>) -> Result<String> {
        let t = &self.target;
        let mut image = base.to_string();
        let ours = closure(&self.own, own);
        if !ours.is_empty() {
            // Installed as files, so the build does not depend on our own web server.
            let mut files = vec![];
            for p in &ours {
                let name = p.file.file_name().and_then(|n| n.to_str()).context("package file name")?;
                files.push((format!("own/{name}"), p.file.clone()));
            }
            let script = self.dir.join("stage").join(format!("{}.install", t.id));
            write_file(&script, format!("{}\n{}", t.builder.download, t.builder.test).as_bytes(), 0o644)?;
            files.push(("own/install.sh".into(), script));
            let list: Vec<String> = files.iter().filter(|(n, _)| !n.ends_with(".sh")).map(|(n, _)| format!("/{n}")).collect();
            let dockerfile =
                format!("FROM {image}\nCOPY own/ /own/\nRUN bash -euo pipefail /own/install.sh {}\n", list.join(" "));
            image = self.docker.image(t, &dockerfile, &files).await?;
        }
        let packages: BTreeSet<&str> = build_deps.values().map(String::as_str).filter(|p| !own.contains(*p)).collect();
        if !packages.is_empty() {
            let packages: Vec<&str> = packages.into_iter().collect();
            let run = format!("FROM {image}\nRUN set -- {} && {}\n", packages.join(" "), t.builder.install.trim());
            image = self.docker.image(t, &run, &[]).await?;
        }
        Ok(image)
    }

    /// Setuid files have to be listed, and what is listed has to exist.
    fn check_permissions(&self, root: &Path, entries: &[Entry]) -> Result<()> {
        let special = root.join(".setuid");
        for path in std::fs::read_to_string(&special)?.lines() {
            if !self.manifest.permissions.iter().any(|p| p.path == path && p.mode.len() == 4) {
                bail!("{path} is setuid or setgid; if that is right, list it under permissions with its mode, such as 4755");
            }
        }
        std::fs::remove_file(special)?;
        for p in &self.manifest.permissions {
            if !entries.iter().any(|e| e.path == p.path && e.link.is_none()) {
                bail!("permissions: the build did not install {}", p.path);
            }
        }
        Ok(())
    }

    /// Capabilities each package needs because of its scripts and pkg-config files.
    async fn scan_scripts(&self, base: &str, parts: &[Part<'_>]) -> Result<Vec<BTreeSet<String>>> {
        let all = || parts.iter().flat_map(|p| &p.entries);
        let modules: BTreeSet<&String> = all().flat_map(|e| &e.perl_modules).collect();
        let mut missing: BTreeSet<String> = BTreeSet::new();
        let mut python: Vec<(String, String)> = Vec::new();
        if !modules.is_empty() || all().any(|e| e.path.ends_with("-info/METADATA") || e.path.ends_with("-info/PKG-INFO")) {
            let out = self
                .docker
                .run(
                    &self.target,
                    Run {
                        image: base,
                        script: SCRIPT_SCAN,
                        opts: vec!["--network".into(), "none".into()],
                        copy_in: vec![(self.stage_dir(), "/stage".into())],
                        args: modules.into_iter().cloned().collect(),
                        ..Default::default()
                    },
                )
                .await?;
            for l in out.lines() {
                match l.split('\t').collect::<Vec<_>>()[..] {
                    ["python", file, name] => python.push((file.into(), contents::python_name(name))),
                    ["perl", _, module] => {
                        missing.insert(module.into());
                    }
                    _ => bail!("unexpected scan output {l:?}"),
                }
            }
        }
        let runtimes = std::iter::once(&self.manifest.runtime).chain(self.manifest.packages.iter().map(|p| &p.runtime));
        let ignore: BTreeSet<&String> = runtimes.flat_map(|r| &r.ignore).collect();
        let mut out = Vec::new();
        for p in parts {
            let mut caps = BTreeSet::new();
            for e in &p.entries {
                // Every system has a POSIX shell.
                caps.extend(e.interpreter.iter().filter(|i| *i != "sh").map(|i| format!("cmd({i})")));
                caps.extend(e.perl_modules.iter().filter(|m| missing.contains(*m)).map(|m| format!("perl({m})")));
                caps.extend(e.pkgconfig.iter().map(|n| format!("pkgconfig({n})")));
                caps.extend(python.iter().filter(|(f, _)| *f == e.path).map(|(_, n)| format!("python({n})")));
            }
            caps.retain(|c| !ignore.contains(c));
            out.push(caps);
        }
        Ok(out)
    }

    /// Commands that shell scripts run. Those that always run are added to `found`; the others
    /// are returned with their packages, per part. A script can name commands of other
    /// systems, so what this distro does not have is only mentioned in the log.
    async fn scan_shell(
        &self,
        base: &str,
        parts: &[Part<'_>],
        found: &mut [BTreeSet<String>],
    ) -> Result<Vec<BTreeMap<String, String>>> {
        let note = |text: String| self.docker.log.write(format!("{text}\n").as_bytes());
        let mut scripts = Vec::new();
        let mut functions = BTreeSet::new();
        for (i, part) in parts.iter().enumerate() {
            for e in &part.entries {
                let runs = matches!(e.interpreter.as_deref(), Some("sh" | "bash" | "dash" | "ksh"));
                let sourced =
                    e.interpreter.is_none() && e.link.is_none() && (e.path.ends_with(".sh") || e.path.ends_with(".bash"));
                if !(runs || sourced) || e.path.starts_with("/usr/share/doc/") {
                    continue;
                }
                let text = std::fs::read(self.stage_dir().join(e.path.trim_start_matches('/')))?;
                match crate::shell::scan(&text).await {
                    Ok(c) => {
                        functions.extend(c.functions.iter().cloned());
                        scripts.push((i, e.path.clone(), c));
                    }
                    Err(e2) => note(format!("{}: {e2:#}; list the commands it needs under runtime", e.path)),
                }
            }
        }
        // What the recipe says about a command counts more than what the script looks like.
        let runtimes = std::iter::once(&self.manifest.runtime).chain(self.manifest.packages.iter().map(|p| &p.runtime));
        let mut settled: BTreeSet<String> = BTreeSet::new();
        for r in runtimes {
            settled.extend(r.ignore.iter().cloned());
            settled.extend(r.all().flat_map(|d| d.needs.iter().cloned()));
        }
        for p in parts {
            settled.extend(contents::provides(&p.entries).into_iter().filter(|c| c.starts_with("cmd(")));
        }
        let mut wanted: BTreeMap<String, Vec<(usize, bool, String)>> = BTreeMap::new();
        for (i, path, c) in &scripts {
            for (name, always) in c.external(&functions) {
                let cap = format!("cmd({name})");
                if !settled.contains(&cap) && Capability::parse(&cap).is_ok() {
                    wanted.entry(cap).or_default().push((*i, always, path.clone()));
                }
            }
        }
        let mut optional = vec![BTreeMap::new(); parts.len()];
        let ask: Vec<String> = wanted
            .keys()
            .filter(|c| Capability::parse(c).is_ok_and(|c| self.target.lookup(&self.overrides, &c).is_none()))
            .cloned()
            .collect();
        let have = if ask.is_empty() { BTreeMap::new() } else { find_packages(&self.docker, &self.target, base, ask).await? };
        for (cap, uses) in wanted {
            let paths: BTreeSet<&str> = uses.iter().map(|(_, _, p)| p.as_str()).collect();
            let paths = paths.into_iter().collect::<Vec<_>>().join(", ");
            let known = Capability::parse(&cap)?;
            let one = match (self.target.lookup(&self.overrides, &known), have.get(&cap).map(Vec::as_slice)) {
                (Some(p), _) => Some(p.to_string()),
                (None, Some([p])) => Some(p.clone()),
                (None, None) if !self.own.iter().any(|p| p.provides.contains(&cap)) => {
                    note(format!("{paths}: no package here has {cap}, so it is not a dependency"));
                    continue;
                }
                _ => None,
            };
            if self.target.builder.bundle {
                note(format!("{paths}: {cap} has to be there on the machine"));
                continue;
            }
            for (i, always, _) in uses {
                match &one {
                    _ if always => drop(found[i].insert(cap.clone())),
                    Some(p) => drop(optional[i].insert(cap.clone(), p.clone())),
                    None => note(format!("{paths}: {cap} is optional and several packages have it; list one under runtime")),
                }
            }
        }
        for (o, f) in optional.iter_mut().zip(found) {
            o.retain(|c, _| !f.contains(c));
        }
        Ok(optional)
    }

    #[allow(clippy::too_many_arguments)]
    async fn needs(
        &self,
        image: &str,
        part: &Part<'_>,
        parts: &[Part<'_>],
        offered: &[BTreeSet<String>],
        auto: &BTreeSet<String>,
        names: &BTreeMap<String, String>,
        own: &BTreeSet<String>,
    ) -> Result<Needs> {
        let (m, t) = (&self.manifest, &self.target);
        let mut n = Needs::default();
        let sibling = |cap: &str| parts.iter().zip(offered).find(|(_, o)| o.contains(cap)).map(|(p, _)| p.name.clone());
        let sonames: BTreeSet<String> = part.entries.iter().flat_map(|e| &e.needed).map(|s| format!("soname({s})")).collect();
        // Libraries are linked by name; -l names and headers of a devel package lead to them by link.
        for cap in sonames.iter().chain(auto) {
            match sibling(cap) {
                Some(s) => {
                    n.siblings.insert(s);
                }
                None if cap.starts_with("soname(") => {
                    n.own.extend(
                        self.own.iter().find(|p| own.contains(&p.name) && p.provides.contains(cap)).map(|p| p.name.clone()),
                    );
                }
                None => push_new(&mut n.requires, names[cap].clone()),
            }
        }
        for target in part.entries.iter().filter_map(contents::link_target) {
            n.siblings.extend(parts.iter().find(|p| p.has(&target)).map(|p| p.name.clone()));
        }
        let wanted = part.sub.map(|s| s.depends.as_slice()).unwrap_or_default();
        for p in parts {
            let id = p.sub.map_or(&m.name, |s| &s.name);
            if wanted.contains(id) {
                n.siblings.insert(p.name.clone());
            }
        }
        // The main package creates the users and directories a service runs with.
        let unit = |s: &Service| part.has(&format!("/usr/lib/systemd/system/{}", s.unit));
        let shared_owner = |p: &Permission| p.owner != "root" && part.has(&p.path);
        if (m.services.iter().any(unit) && !(m.users.is_empty() && m.directories.is_empty()))
            || m.permissions.iter().any(shared_owner)
        {
            n.siblings.insert(m.name.clone());
        }
        n.siblings.remove(&part.name);

        let elfs: Vec<String> =
            part.entries.iter().filter(|e| !e.needed.is_empty()).map(|e| format!("/stage{}", e.path)).collect();
        if !elfs.is_empty() {
            let out = self
                .docker
                .run(
                    t,
                    Run {
                        image,
                        script: &t.builder.scan,
                        opts: vec!["--network".into(), "none".into()],
                        copy_in: vec![(self.stage_dir(), "/stage".into())],
                        args: elfs,
                        ..Default::default()
                    },
                )
                .await?;
            let linked: Vec<String> = out.lines().map(str::trim).filter(|l| !l.is_empty()).map(Into::into).collect();
            if linked.is_empty() && !sonames.iter().all(|c| sibling(c).is_some()) {
                bail!("{}: dynamic ELF files, but no runtime dependencies found", part.name);
            }
            linked.into_iter().for_each(|d| push_new(&mut n.requires, d));
        }
        for d in &part.sub.map_or(&m.runtime, |s| &s.runtime).requires {
            push_new(&mut n.requires, names[&d.needs.join("|")].clone());
        }
        if let Some(v) = contents::python_minor(&part.entries) {
            for d in &t.builder.python_abi {
                push_new(&mut n.requires, d.replace("{v}", &format!("3.{v}")).replace("{next}", &format!("3.{}", v + 1)));
            }
        }
        n.own.extend(n.requires.iter().filter(|r| own.contains(*r)).cloned());
        Ok(n)
    }

    /// Moves each package's files into a tree of its own and adds licenses, docs and the
    /// files that describe users and directories.
    fn lay_out(&self, root: &Path, parts: &[Part<'_>]) -> Result<Vec<PathBuf>> {
        let (m, t) = (&self.manifest, &self.target);
        let mut trees = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            let tree = self.dir.join("stage").join(format!("{}.tree-{i}", t.id));
            if tree.exists() {
                std::fs::remove_dir_all(&tree)?;
            }
            let into = |path: &str| -> Result<PathBuf> {
                let to = tree.join(path.trim_start_matches('/'));
                std::fs::create_dir_all(to.parent().context("path has a parent")?)?;
                Ok(to)
            };
            for e in &part.entries {
                std::fs::rename(root.join(e.path.trim_start_matches('/')), into(&e.path)?)?;
            }
            let mut texts = vec![(".licenses", t.builder.license_dir.as_str())];
            if part.is_main() {
                texts.push((".docs", "/usr/share/doc"));
                if !m.users.is_empty() {
                    let lines = m.users.iter().map(|u| {
                        let groups: String = u.groups.iter().map(|g| format!("m {} {g}\n", u.name)).collect();
                        format!("u {} - \"{}\" {}\n{groups}", u.name, u.description, u.home)
                    });
                    let file = into(&format!("/usr/lib/sysusers.d/{}.conf", m.name))?;
                    write_file(&file, lines.collect::<String>().as_bytes(), 0o644)?;
                }
                if !m.directories.is_empty() {
                    let lines = m.directories.iter().map(|d| {
                        let group = if d.group.is_empty() { &d.owner } else { &d.group };
                        format!("d {} {} {} {group} - -\n", d.path, d.mode, d.owner)
                    });
                    let file = into(&format!("/usr/lib/tmpfiles.d/{}.conf", m.name))?;
                    write_file(&file, lines.collect::<String>().as_bytes(), 0o644)?;
                }
            }
            for (from, dir) in texts {
                for f in std::fs::read_dir(root.join(from))? {
                    let f = f?;
                    let name = f.file_name().into_string().map_err(|_| anyhow!("file name is not UTF-8"))?;
                    write_file(&into(&format!("{dir}/{}/{name}", part.name))?, &std::fs::read(f.path())?, 0o644)?;
                }
            }
            trees.push(tree);
        }
        Ok(trees)
    }

    /// Proves every capability is really present, so a wrong override cannot pass.
    async fn verify(&self, image: &str) -> Result<()> {
        let script = r##"rc=0
for cap; do
  n=${cap#*(}; n=${n%)}
  case $cap in
    pkgconfig*) pkg-config --exists --print-errors "$n";;
    cmd*) command -v "$n" >/dev/null;;
    header*) echo "#include <$n>" | cc -E - >/dev/null;;
    python*) python3 -c 'import importlib.metadata, sys; importlib.metadata.distribution(sys.argv[1])' "$n";;
    perl*) perl "-M$n" -e 1;;
  esac || { echo "the installed packages do not provide $cap"; rc=1; }
done
exit $rc"##;
        self.docker
            .run(
                &self.target,
                Run {
                    image,
                    script,
                    opts: vec!["--network".into(), "none".into()],
                    args: self.manifest.build_requires.clone(),
                    ..Default::default()
                },
            )
            .await
            .map(drop)
    }

    async fn compile(&self, image: &str) -> Result<()> {
        let stage = self.stage_dir();
        if stage.exists() {
            std::fs::remove_dir_all(&stage)?;
        }
        std::fs::create_dir_all(stage.parent().context("stage has a parent")?)?;
        let m = &self.manifest;
        let t = &self.target;
        let files = self.dir.join("stage").join(format!("{}.files", t.id));
        std::fs::create_dir_all(&files)?;
        for (name, content) in self.files.iter() {
            let content = base64::engine::general_purpose::STANDARD.decode(content).with_context(|| name.clone())?;
            write_file(&files.join(name), &content, 0o644)?;
        }
        let mut script = String::from(
            "mkdir /tmp/build /tmp/stage && cd /tmp/build && tar xf /source --strip-components=1\nexport HOME=/tmp DESTDIR=/tmp/stage FILES=/files SOURCES=/tmp/sources\nmkdir /tmp/sources\n",
        );
        script += &fetch::unpack_extra(&m.extra_sources);
        for p in m.patches.iter().filter(|p| t.is_in(&p.only)) {
            script += &format!("echo {0}\npatch -p1 --no-backup-if-mismatch < /files/{0}\n", p.file);
        }
        script += "set +u\n";
        script += &self.target.builder.env;
        // Not every distro sets all of these, and a build script may use any.
        script += "\nset -u\nexport CPPFLAGS=\"${CPPFLAGS-}\" CFLAGS=\"${CFLAGS-}\" CXXFLAGS=\"${CXXFLAGS-}\" LDFLAGS=\"${LDFLAGS-}\"\n";
        let mut args = Vec::new();
        match &m.build {
            BuildSteps::Autotools { configure } => {
                script += "if [ ! -e configure ] && [ -e configure.ac ]; then autoreconf -fi; fi\n";
                script += r#"./configure --prefix=/usr --libdir="$LIBDIR" --sysconfdir=/etc --localstatedir=/var --mandir=/usr/share/man "$@" 2>&1 | tee /tmp/configure.out
if grep 'unrecognized options' /tmp/configure.out; then echo 'configure ignored an option'; exit 1; fi
make -j"$JOBS"
make install
"#;
                args = configure.clone();
            }
            // In a subshell, so it cannot change directory or options for what follows.
            BuildSteps::Script { script: s } => script += &format!("(\n{s}\n)\n"),
        }
        for f in m.files.iter().filter(|f| t.is_in(&f.only)) {
            let mode = if f.executable { "755" } else { "644" };
            script += &format!("install -Dm{mode} /files/{} /tmp/stage{}\n", f.from, f.to);
        }
        // Compiled on the user's machine if at all; it only fits one Python version.
        script += "find /tmp/stage -name __pycache__ -type d -prune -exec rm -r {} +\n";
        script += "mkdir -p /tmp/stage/.licenses /tmp/stage/.docs\n";
        for (files, dir) in [(&m.license_files, ".licenses"), (&m.docs, ".docs")] {
            for f in files {
                script += &format!("cp -- {} /tmp/stage/{dir}/\n", shell_quote(f));
            }
        }
        script += r#"find /tmp/stage -type f -exec sh -c 'for f; do if file -b "$f" | grep -q "^ELF.*\(executable\|shared object\)"; then strip --strip-unneeded "$f"; fi; done' sh {} +
# Copying files out of the container may drop these bits, so they are written down.
find /tmp/stage -type f -perm /6000 -printf '/%P\n' > /tmp/.setuid && mv /tmp/.setuid /tmp/stage/.setuid
chmod -R u-s,g-s,u+rwX /tmp/stage"#;
        let mut opts: Vec<String> =
            ["--network", "none", "--user", "1000:1000", "--cap-drop", "ALL", "--security-opt", "no-new-privileges"]
                .map(String::from)
                .into();
        for (k, v) in [
            ("JOBS", self.docker.cpus.to_string()),
            ("NAME", m.name.clone()),
            ("VERSION", m.version.clone()),
            ("RELEASE", self.release()),
        ] {
            opts.extend(["-e".into(), format!("{k}={v}")]);
        }
        let mut copy_in = vec![(self.source.clone(), "/source".into()), (files, "/files".into())];
        copy_in.extend(fetch::extra_copies(&self.cache, &m.extra_sources));
        self.docker
            .run(
                &self.target,
                Run { image, download: None, script: &script, opts, copy_in, copy_out: vec![("/tmp/stage".into(), stage)], args },
            )
            .await
            .map(drop)
    }

    fn release(&self) -> String {
        self.target.package_release(self.manifest.release, self.rebuild)
    }

    /// Writes the files in /meta that tell a builder's pack script what to do.
    fn meta(
        &self,
        dir: &Path,
        part: &Part<'_>,
        requires: &[String],
        recommends: &[(String, String)],
        suggests: &[(String, String)],
    ) -> Result<()> {
        let (m, t) = (&self.manifest, &self.target);
        if dir.exists() {
            std::fs::remove_dir_all(dir)?;
        }
        std::fs::create_dir_all(dir)?;
        let write =
            |name: &str, text: String| if text.is_empty() { Ok(()) } else { write_file(&dir.join(name), text.as_bytes(), 0o644) };
        let lines = |v: &[(String, String)]| v.iter().map(|(n, why)| format!("{n}\t{why}\n")).collect::<String>();
        write("requires", requires.iter().map(|r| format!("{r}\t\n")).collect())?;
        write("recommends", lines(recommends))?;
        write("suggests", lines(suggests))?;
        write("siblings", part.siblings.iter().map(|n| format!("{n}\n")).collect())?;
        let instead_of = part.sub.map_or(&m.instead_of, |s| &s.instead_of);
        write("instead_of", instead_of.iter().map(|n| format!("{n}\n")).collect())?;
        let units = m.services.iter().filter(|s| part.has(&format!("/usr/lib/systemd/system/{}", s.unit)));
        let services: String = units.map(|s| format!("{}\t{}\t{}\n", s.unit, s.enable.name(), u8::from(s.restart))).collect();
        let owned = m.permissions.iter().filter(|p| part.has(&p.path));
        let owners: String = owned.map(|p| format!("{}\t{}\t{}\t{}\n", p.mode, p.owner, p.group, p.path)).collect();
        let minimum = t.builder.minimum.replace("{name}", &part.name).replace("{version}", &m.version);
        write("shlibs", contents::shlibs(&part.entries, &minimum))?;
        let mut hooks = !services.is_empty() || owners.lines().any(|l| !l.contains("\troot\troot\t"));
        write("services", services)?;
        write("owners", owners)?;
        if part.is_main() {
            for (file, wanted) in [("users", !m.users.is_empty()), ("tmpfiles", !m.directories.is_empty())] {
                if wanted {
                    write(file, "yes\n".into())?;
                    hooks = true;
                }
            }
            for (name, text) in m.scripts.all().into_iter().filter(|(_, s)| !s.trim().is_empty()) {
                write(&format!("scripts/{name}"), format!("{}\n", text.trim_end()))?;
                hooks = true;
            }
        }
        if hooks { write("hooks", "yes\n".into()) } else { Ok(()) }
    }

    async fn pack(
        &self,
        base: &str,
        part: &Part<'_>,
        tree: &Path,
        requires: &[String],
        recommends: &[(String, String)],
        suggests: &[(String, String)],
    ) -> Result<String> {
        let (m, t) = (&self.manifest, &self.target);
        let meta = tree.with_extension(format!("meta-{}", part.name));
        self.meta(&meta, part, requires, recommends, suggests)?;
        let out = tree.with_extension(format!("out-{}", part.name));
        if out.exists() {
            std::fs::remove_dir_all(&out)?;
        }
        let (summary, description) = part.sub.map_or((&m.summary, &m.description), |s| (&s.summary, &s.description));
        let mut opts: Vec<String> = vec!["--network".into(), "none".into()];
        for (k, v) in [
            ("NAME", part.name.as_str()),
            ("BASE", &m.name),
            ("VERSION", &m.version),
            ("RELEASE", &self.release()),
            ("SUMMARY", summary),
            ("DESCRIPTION", description.trim()),
            ("SECTION", &m.section),
            ("HOMEPAGE", &m.homepage),
            ("LICENSE", &m.license),
            ("MAINTAINER", &m.maintainer),
            ("MACHINE", t.machine()),
            ("COMMAND", m.bundle.as_ref().and_then(|b| b.command.as_ref()).unwrap_or(&m.name)),
        ] {
            opts.extend(["-e".into(), format!("{k}={v}")]);
        }
        self.docker
            .run(
                t,
                Run {
                    image: base,
                    // docker cp keeps the numeric owner in some versions; packages must own files as root.
                    script: &format!("mkdir -p /out\nchown -R 0:0 /stage\n{}", t.builder.pack),
                    opts,
                    copy_in: vec![(tree.into(), "/stage".into()), (meta, "/meta".into())],
                    copy_out: vec![("/out".into(), out.clone())],
                    ..Default::default()
                },
            )
            .await?;
        let files: Vec<PathBuf> = std::fs::read_dir(&out)?.map(|f| Ok(f?.path())).collect::<Result<_>>()?;
        let [file] = files.as_slice() else { bail!("pack made {} files, want 1", files.len()) };
        if t.builder.format == "rpm"
            && let Some(s) = &self.signer
        {
            let (s, file) = (s.clone(), file.clone());
            tokio::task::spawn_blocking(move || s.sign_rpm(&file)).await??;
        }
        let name = file.file_name().and_then(|n| n.to_str()).context("package name is not UTF-8")?;
        let rel = format!("dist/{}/{name}", t.id);
        let to = self.dir.join(&rel);
        std::fs::create_dir_all(to.parent().context("dist has a parent")?)?;
        std::fs::rename(file, to)?;
        Ok(rel)
    }

    /// Installs what is published now and then the new packages over it, as users will.
    async fn test_upgrade(&self, clean: &str, files: &[PathBuf], own: &BTreeSet<String>) -> Result<()> {
        if self.previous.files.is_empty() {
            return Ok(());
        }
        let mut copy_in = Vec::new();
        let sets = [("old", &self.previous.files, &self.previous.own), ("new", &files.to_vec(), own)];
        for (dir, files, own) in sets {
            for f in files.iter().chain(closure(&self.own, own).into_iter().map(|p| &p.file)) {
                let name = f.file_name().and_then(|n| n.to_str()).context("package file name")?;
                // docker cp needs the directory, so the file name says which set it is in.
                copy_in.push((f.clone(), format!("/tmp/{dir}:{name}")));
            }
        }
        let download = format!(
            r#"mkdir /tmp/old /tmp/new
for f in /tmp/old:* /tmp/new:*; do mv "$f" "/tmp/$(basename "$f" | sed 's|:|/|')"; done
download() {{
{}
}}
download /tmp/old/* || echo 'the published version cannot be installed any more'
download /tmp/new/*"#,
            self.target.builder.download
        );
        let script = format!(
            r#"install_files() {{
{}
}}
echo 'upgrade from the published version'
if ! install_files /tmp/old/* > /tmp/old.log 2>&1; then
  tail -5 /tmp/old.log
  echo 'the published version does not install any more, so there is no upgrade to test'
  exit 0
fi
install_files /tmp/new/*"#,
            self.target.builder.test
        );
        self.docker
            .run(&self.target, Run { image: clean, download: Some(&download), script: &script, copy_in, ..Default::default() })
            .await
            .map(drop)
    }

    /// Installs packages, and those of ours they need, into the clean image and runs the
    /// manifest's tests. Both run code from the package as root, so without a network.
    pub async fn test(&self, clean: &str, files: &[PathBuf], own: &BTreeSet<String>) -> Result<()> {
        let mut copy_in = Vec::new();
        for f in files.iter().chain(closure(&self.own, own).into_iter().map(|p| &p.file)) {
            let name = f.file_name().and_then(|n| n.to_str()).context("package file name")?;
            copy_in.push((f.clone(), format!("/tmp/{name}")));
        }
        let mut script = format!(
            "{}\nexport ROOT=\"${{ROOT-}}\" LC_ALL=C.UTF-8 EMULATED={}\n",
            self.target.builder.test,
            u8::from(self.target.is_emulated())
        );
        // Each test gets its own shell, so exit codes and options stay separate.
        for t in &self.manifest.test {
            script += &format!("echo {}\nbash -euo pipefail -c {}\n", shell_quote(&format!("+ {t}")), shell_quote(t));
        }
        let args = copy_in.iter().map(|(_, to)| to.clone()).collect();
        self.docker
            .run(
                &self.target,
                Run {
                    image: clean,
                    download: Some(&self.target.builder.download),
                    script: &script,
                    copy_in,
                    args,
                    ..Default::default()
                },
            )
            .await
            .map(drop)
    }
}

/// Asks the distro which packages provide each capability.
pub async fn find_packages(d: &Docker, t: &Target, base: &str, caps: Vec<String>) -> Result<BTreeMap<String, Vec<String>>> {
    let out = d.run(t, Run { image: base, script: &t.builder.resolve, args: caps, ..Default::default() }).await?;
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for l in out.lines().filter(|l| !l.trim().is_empty()) {
        let (cap, package) =
            l.split_once('\t').filter(|(_, p)| PACKAGE.is_match(p)).ok_or_else(|| anyhow!("unexpected resolver output {l:?}"))?;
        found.entry(cap.into()).or_default().push(package.into());
    }
    Ok(found)
}

fn pick(wants: &[Vec<String>], found: &BTreeMap<String, Vec<String>>) -> Result<BTreeMap<String, String>> {
    let mut names = BTreeMap::new();
    let mut problems = Vec::new();
    for want in wants {
        let key = want.join("|");
        match want.iter().find_map(|c| found.get(c).map(|p| (c, p))) {
            None => problems.push(format!("{key}: no package provides it")),
            Some((_, p)) if p.len() == 1 => {
                names.insert(key, p[0].clone());
            }
            Some((c, p)) => problems.push(format!("{c}: ambiguous, pick one in overrides: {}", p.join(", "))),
        }
    }
    if problems.is_empty() { Ok(names) } else { bail!("{}", problems.join("\n")) }
}

fn relations(deps: &[RuntimeDep], names: &BTreeMap<String, String>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for d in deps {
        let name = &names[&d.needs.join("|")];
        if !out.iter().any(|(n, _)| n == name) {
            out.push((name.clone(), d.reason.clone()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_packages_bring_what_they_need() {
        let p = |name: &str, needs: &[&str]| OwnPackage {
            name: name.into(),
            file: PathBuf::new(),
            provides: BTreeSet::new(),
            needs: needs.iter().map(|s| s.to_string()).collect(),
        };
        let own = [p("a", &["b"]), p("b", &["c", "a"]), p("c", &[]), p("d", &[])];
        let names: Vec<&str> = closure(&own, &["a".to_string()].into()).iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["a", "b", "c"]);
    }

    #[test]
    fn alternatives_and_ambiguity() {
        let wants = [vec!["soname(a.so.5)".to_string(), "soname(a.so.4)".to_string()]];
        let found = |c: &str, p: &[&str]| BTreeMap::from([(c.to_string(), p.iter().map(|s| s.to_string()).collect())]);
        let got = pick(&wants, &found("soname(a.so.4)", &["a-libs"])).unwrap();
        assert_eq!(got["soname(a.so.5)|soname(a.so.4)"], "a-libs");
        assert!(pick(&wants, &BTreeMap::new()).is_err());
        assert!(pick(&wants, &found("soname(a.so.5)", &["x", "y"])).unwrap_err().to_string().contains("ambiguous"));
    }
}
