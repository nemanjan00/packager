//! The package manifest and the shared overrides, both written by people.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::LazyLock;

use anyhow::{Result, anyhow, bail};
use regex::Regex;
use serde::{Deserialize, Deserializer};

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    /// Left out for git sources, whose version comes from their history.
    #[serde(default, deserialize_with = "text")]
    pub version: String,
    #[serde(default = "one")]
    pub release: u32,
    pub summary: String,
    #[serde(default)]
    pub description: String,
    /// Debian archive section.
    #[serde(default = "misc")]
    pub section: String,
    #[serde(default)]
    pub homepage: String,
    pub license: String,
    pub maintainer: String,
    pub source: Source,
    /// More downloads the build needs, such as libraries that upstream fetches while building.
    #[serde(default)]
    pub extra_sources: Vec<ExtraSource>,
    #[serde(default)]
    pub update: UpdateSource,
    #[serde(default)]
    pub license_files: Vec<String>,
    #[serde(default)]
    pub docs: Vec<String>,
    /// Applied in order with `patch -p1` before the build.
    #[serde(default)]
    pub patches: Vec<PatchFile>,
    /// Files kept next to the manifest and installed as they are.
    #[serde(default)]
    pub files: Vec<ExtraFile>,
    #[serde(default)]
    pub build_requires: Vec<String>,
    #[serde(default)]
    pub runtime: Runtime,
    pub build: BuildSteps,
    /// Parts of the build that go into packages of their own.
    #[serde(default)]
    pub packages: Vec<SubPackage>,
    /// Packages this one stands in for, like htop for htop-git: it provides them and cannot
    /// be installed next to them.
    #[serde(default)]
    pub instead_of: Vec<String>,
    /// Also make one file that contains everything the program needs, such as an AppImage.
    #[serde(default)]
    pub bundle: Option<Bundle>,
    #[serde(default)]
    pub users: Vec<User>,
    /// Created at install time, for state and logs.
    #[serde(default)]
    pub directories: Vec<Directory>,
    #[serde(default)]
    pub services: Vec<Service>,
    /// Files with special modes or owners. Setuid files must be listed here.
    #[serde(default)]
    pub permissions: Vec<Permission>,
    #[serde(default)]
    pub scripts: Scripts,
    #[serde(default)]
    pub test: Vec<String>,
    #[serde(default)]
    pub compare: CompareRules,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub sha256: String,
    /// An OpenPGP signature of the file, and the public key it has to be made with: a file
    /// next to the manifest.
    pub signature: Option<String>,
    pub signed_by: Option<String>,
    /// Instead of url: a repository, built from the tip of a branch.
    pub git: Option<String>,
    pub branch: Option<String>,
    /// Stay at one commit.
    pub commit: Option<String>,
    /// Build and publish by itself whenever the branch has moved.
    #[serde(default)]
    pub nightly: bool,
}

/// The build finds it at $SOURCES/<name>.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtraSource {
    pub name: String,
    pub url: String,
    pub sha256: String,
    /// An archive becomes a directory, without its top level. False keeps the file as it is.
    #[serde(default = "yes")]
    pub unpack: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Bundle {
    /// The program in /usr/bin it starts, by default the one named like the package.
    pub command: Option<String>,
}

/// Where to look for new versions. GitHub sources need nothing here.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct UpdateSource {
    /// A page that lists versions, and a regular expression whose first group is one.
    pub url: Option<String>,
    pub pattern: Option<String>,
    pub ignore: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "system", rename_all = "lowercase", deny_unknown_fields)]
pub enum BuildSteps {
    Autotools {
        #[serde(default)]
        configure: Vec<String>,
    },
    Script {
        script: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CompareRules {
    pub equivalent_libs: Vec<Vec<String>>,
    pub ignore_files: Vec<String>,
}

/// What ELF scanning cannot see: dlopen'd libraries, commands, data.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Runtime {
    pub requires: Vec<RuntimeDep>,
    pub recommends: Vec<RuntimeDep>,
    pub suggests: Vec<RuntimeDep>,
    /// Dependencies found in scripts that are not really needed.
    pub ignore: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeDep {
    /// Alternatives; the first one the distro has wins.
    #[serde(deserialize_with = "one_or_many")]
    pub needs: Vec<String>,
    #[serde(default, rename = "for")]
    pub reason: String,
}

impl Runtime {
    pub fn all(&self) -> impl Iterator<Item = &RuntimeDep> {
        self.requires.iter().chain(&self.recommends).chain(&self.suggests)
    }
}

/// Takes files out of the main package. On distros outside `only` they stay in it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubPackage {
    pub name: String,
    /// Other names by distro, release or target: {debian: libx-dev, fedora: libx-devel}.
    #[serde(default)]
    pub names: BTreeMap<String, String>,
    pub summary: String,
    #[serde(default)]
    pub description: String,
    /// Patterns; $LIBDIR and $PYTHON stand for each distro's directories.
    pub files: Vec<String>,
    /// Names of other packages of this recipe, main one included. Most are found automatically.
    #[serde(default)]
    pub depends: Vec<String>,
    #[serde(default)]
    pub runtime: Runtime,
    #[serde(default)]
    pub instead_of: Vec<String>,
    #[serde(default)]
    pub only: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct User {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "slash")]
    pub home: String,
    #[serde(default)]
    pub groups: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Directory {
    pub path: String,
    #[serde(default = "root")]
    pub owner: String,
    /// The owner's group by default.
    #[serde(default)]
    pub group: String,
    #[serde(default = "mode755", deserialize_with = "octal")]
    pub mode: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub unit: String,
    #[serde(default)]
    pub enable: Enable,
    /// Restart it on upgrades, where the distro does that.
    #[serde(default = "yes")]
    pub restart: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Enable {
    /// What users of that distro expect: Debian enables and starts, the others do not.
    #[default]
    Distro,
    Always,
    Never,
}

impl Enable {
    pub fn name(self) -> &'static str {
        match self {
            Self::Distro => "distro",
            Self::Always => "always",
            Self::Never => "never",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Permission {
    pub path: String,
    #[serde(deserialize_with = "octal")]
    pub mode: String,
    #[serde(default = "root")]
    pub owner: String,
    #[serde(default = "root")]
    pub group: String,
}

/// Shell run as root on users' machines. The same five moments on every distro.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Scripts {
    pub pre_install: String,
    pub post_install: String,
    pub post_upgrade: String,
    pub pre_remove: String,
    pub post_remove: String,
}

impl Scripts {
    pub fn all(&self) -> [(&'static str, &str); 5] {
        [
            ("pre_install", &self.pre_install),
            ("post_install", &self.post_install),
            ("post_upgrade", &self.post_upgrade),
            ("pre_remove", &self.pre_remove),
            ("post_remove", &self.post_remove),
        ]
    }
}

/// `fix.patch`, or `{file: fix.patch, only: [debian-12]}`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "PatchForm")]
pub struct PatchFile {
    pub file: String,
    pub only: Vec<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PatchForm {
    Name(String),
    Scoped(ScopedPatch),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScopedPatch {
    file: String,
    #[serde(default)]
    only: Vec<String>,
}

impl From<PatchForm> for PatchFile {
    fn from(p: PatchForm) -> Self {
        match p {
            PatchForm::Name(file) => Self { file, only: vec![] },
            PatchForm::Scoped(p) => Self { file: p.file, only: p.only },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtraFile {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub executable: bool,
    /// Distros, releases or targets; empty means all.
    #[serde(default)]
    pub only: Vec<String>,
}

/// The files next to a manifest: name -> base64 content.
pub type Files = BTreeMap<String, String>;

pub const MAX_FILES: usize = 8 << 20;

/// Scope (distro, release or target) -> capability -> package name.
pub type Overrides = BTreeMap<String, BTreeMap<String, String>>;

fn one() -> u32 {
    1
}

fn yes() -> bool {
    true
}

fn slash() -> String {
    "/".into()
}

fn root() -> String {
    "root".into()
}

fn mode755() -> String {
    "755".into()
}

/// Accepts `mode: 4755` as well as `mode: "4755"`; both mean the octal digits.
fn octal<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let s = match serde_yaml_ng::Value::deserialize(d)? {
        serde_yaml_ng::Value::String(s) => s,
        serde_yaml_ng::Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let digits = s.trim_start_matches('0');
    if (3..=4).contains(&digits.len()) && digits.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
        return Ok(digits.into());
    }
    Err(serde::de::Error::custom("mode must be octal digits, such as 755 or 4755"))
}

fn misc() -> String {
    "misc".into()
}

/// Accepts `version: 3.5` as well as `version: "3.5"`.
fn text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    match serde_yaml_ng::Value::deserialize(d)? {
        serde_yaml_ng::Value::String(s) => Ok(s),
        // 1.10 would silently become 1.1.
        _ => Err(serde::de::Error::custom("version must be quoted when it looks like a number")),
    }
}

fn one_or_many<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        One(String),
        Many(Vec<String>),
    }
    Ok(match Either::deserialize(d)? {
        Either::One(s) => vec![s],
        Either::Many(v) => v,
    })
}

macro_rules! re {
    ($name:ident, $pattern:expr) => {
        pub static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).expect("valid regex"));
    };
}
re!(NAME, r"^[a-z0-9][a-z0-9+.-]*$");
re!(VERSION, r"^[0-9][A-Za-z0-9.+~]*$");
re!(SHA256, r"^[0-9a-f]{64}$");
re!(COMMIT, r"^[0-9a-f]{40}$");
re!(BRANCH, r"^[A-Za-z0-9_][A-Za-z0-9._/-]*$");
re!(PACKAGE, r"^[A-Za-z0-9][A-Za-z0-9+._-]*$");
re!(CAPABILITY, r"^(pkgconfig|cmd|header|soname|python|perl)\(([A-Za-z0-9][A-Za-z0-9+._/:-]*)\)$");
re!(FILE, r"^[A-Za-z0-9][A-Za-z0-9._+-]*$");
re!(INSTALL_PATH, r"^/(usr|etc)(/[A-Za-z0-9._+@-]+)+$");
re!(ACCOUNT, r"^[a-z_][a-z0-9_-]{0,30}$");
re!(UNIT, r"^[A-Za-z0-9][A-Za-z0-9._-]*@?\.(service|socket|timer|path)$");
re!(STATE_PATH, r"^/(var|etc|srv|run)(/[A-Za-z0-9._+@-]+)+$");
re!(FILE_PATTERN, r"^(/(usr|etc)|\$LIBDIR|\$PYTHON)/[A-Za-z0-9._+@*?\[\]/-]+$");
re!(SECTION, r"^[a-z0-9/-]+$");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capability {
    pub kind: String,
    pub name: String,
}

impl Capability {
    pub fn parse(s: &str) -> Result<Self> {
        let c = CAPABILITY.captures(s).ok_or_else(|| {
            anyhow!("bad capability {s:?}: want pkgconfig(x), cmd(x), header(x.h), python(x), perl(X::Y) or soname(x.so.1)")
        })?;
        Ok(Self { kind: c[1].into(), name: c[2].into() })
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}({})", self.kind, self.name)
    }
}

impl Manifest {
    pub fn parse(s: &str) -> Result<Self> {
        let m: Self = serde_yaml_ng::from_str(s).map_err(|e| anyhow!("manifest: {e}"))?;
        let mut errors = Vec::new();
        let mut check = |ok: bool, msg: String| {
            if !ok {
                errors.push(msg);
            }
        };
        check(NAME.is_match(&m.name), format!("bad name {:?}", m.name));
        check(m.release > 0, "release must be positive".into());
        check(SECTION.is_match(&m.section), format!("bad section {:?}", m.section));
        if let Some(git) = &m.source.git {
            check(git.starts_with("https://"), "source.git must be an https URL".into());
            check(m.version.is_empty(), "leave out version: git sources get theirs from the history".into());
            check(m.source.signature.is_none(), "source.signature is only for downloads".into());
            check(m.source.url.is_empty() && m.source.sha256.is_empty(), "source has either git or url and sha256".into());
            check(m.source.branch.as_deref().is_none_or(|b| BRANCH.is_match(b)), "bad branch name".into());
            check(m.source.commit.as_deref().is_none_or(|c| COMMIT.is_match(c)), "source.commit must be a full commit id".into());
        } else {
            check(VERSION.is_match(&m.version), format!("bad version {:?}", m.version));
            check(m.source.url.starts_with("https://"), "source.url must be an https URL".into());
            check(SHA256.is_match(&m.source.sha256), "source.sha256 must be 64 hex digits".into());
            let s = &m.source;
            check(s.signature.is_some() == s.signed_by.is_some(), "source needs both signature and signed_by".into());
            check(
                s.signature.as_deref().is_none_or(|u| u.starts_with("https://")),
                "source.signature must be an https URL".into(),
            );
            let git_only = m.source.branch.is_some() || m.source.commit.is_some() || m.source.nightly;
            check(!git_only, "branch, commit and nightly are only for git sources".into());
        }
        for (i, s) in m.extra_sources.iter().enumerate() {
            check(FILE.is_match(&s.name), format!("extra_sources: bad name {:?}", s.name));
            check(m.extra_sources[..i].iter().all(|o| o.name != s.name), format!("extra_sources: {} is there twice", s.name));
            check(s.url.starts_with("https://"), format!("extra_sources: {}: url must be an https URL", s.name));
            check(SHA256.is_match(&s.sha256), format!("extra_sources: {}: sha256 must be 64 hex digits", s.name));
        }
        if let Some(b) = &m.bundle {
            check(b.command.as_deref().is_none_or(|c| FILE.is_match(c)), "bundle.command must be the name of a program".into());
            let plain = m.services.is_empty()
                && m.users.is_empty()
                && m.directories.is_empty()
                && m.permissions.is_empty()
                && m.scripts.all().iter().all(|(_, s)| s.trim().is_empty());
            check(
                plain,
                "a bundle is not installed, so it cannot have services, users, directories, permissions or scripts".into(),
            );
        }
        for n in m.instead_of.iter().chain(m.packages.iter().flat_map(|p| &p.instead_of)) {
            check(NAME.is_match(n) && *n != m.name, format!("instead_of: bad package name {n:?}"));
        }
        check(!m.test.is_empty(), "at least one test is required".into());
        check(m.update.url.is_some() == m.update.pattern.is_some(), "update needs both url and pattern".into());
        check(m.update.url.as_deref().is_none_or(|u| u.starts_with("https://")), "update.url must be an https URL".into());
        let one_group = |p: &str| Regex::new(p).is_ok_and(|r| r.captures_len() == 2);
        check(
            m.update.pattern.as_deref().is_none_or(one_group),
            "update.pattern must be a regular expression with one group".into(),
        );
        // These end up in line-based package metadata.
        for (field, v) in [("summary", &m.summary), ("license", &m.license), ("maintainer", &m.maintainer)] {
            check(!v.trim().is_empty(), format!("{field} is required"));
        }
        for (field, v) in
            [("summary", &m.summary), ("license", &m.license), ("maintainer", &m.maintainer), ("homepage", &m.homepage)]
        {
            check(!v.contains(char::is_control), format!("{field} must be a single line"));
        }
        for f in m.patches.iter().map(|p| &p.file).chain(m.files.iter().map(|f| &f.from)) {
            check(FILE.is_match(f), format!("bad file name {f:?}"));
        }
        for f in &m.files {
            let fine = INSTALL_PATH.is_match(&f.to) && !f.to.split('/').any(|p| p == "." || p == "..");
            check(fine, format!("files must go to a full path under /usr or /etc, got {:?}", f.to));
        }
        if let BuildSteps::Script { script } = &m.build {
            check(!script.trim().is_empty(), "build.script is empty".into());
        }
        for r in &m.build_requires {
            match Capability::parse(r) {
                Ok(c) => check(c.kind != "soname", format!("{r}: soname() is only for runtime")),
                Err(e) => check(false, e.to_string()),
            }
        }
        let runtimes = || std::iter::once(&m.runtime).chain(m.packages.iter().map(|p| &p.runtime));
        for c in runtimes().flat_map(|r| &r.ignore) {
            if let Err(e) = Capability::parse(c) {
                check(false, e.to_string());
            }
        }
        for d in runtimes().flat_map(|r| r.all()) {
            check(!d.needs.is_empty(), "runtime dependency without needs".into());
            check(!d.reason.contains(char::is_control), "a runtime reason must be a single line".into());
            for n in &d.needs {
                if let Err(e) = Capability::parse(n) {
                    check(false, e.to_string());
                }
            }
        }
        m.check_system(&mut check);
        for g in &m.compare.ignore_files {
            check(glob::Pattern::new(g).is_ok(), format!("bad pattern {g:?}"));
        }
        if errors.is_empty() { Ok(m) } else { bail!("manifest: {}", errors.join("; ")) }
    }
}

impl Manifest {
    /// The same recipe with the version its git source has right now.
    pub fn with_version(mut self, version: &str) -> Self {
        if self.source.git.is_some() {
            self.version = version.into();
        }
        self
    }

    fn check_system(&self, check: &mut impl FnMut(bool, String)) {
        let plain = |p: &str| !p.split('/').any(|c| c == "." || c == "..");
        let mut names = vec![self.name.as_str()];
        for p in &self.packages {
            check(NAME.is_match(&p.name), format!("bad package name {:?}", p.name));
            check(p.names.values().all(|n| NAME.is_match(n)), format!("{}: bad name in names", p.name));
            check(!names.contains(&p.name.as_str()), format!("two packages are called {}", p.name));
            names.push(&p.name);
            check(
                !p.summary.trim().is_empty() && !p.summary.contains(char::is_control),
                format!("{}: summary must be one line", p.name),
            );
            check(!p.files.is_empty(), format!("{}: files is empty", p.name));
            for f in &p.files {
                check(FILE_PATTERN.is_match(f) && glob::Pattern::new(f).is_ok(), format!("{}: bad pattern {f:?}", p.name));
            }
        }
        for d in self.packages.iter().flat_map(|p| &p.depends) {
            check(names.contains(&d.as_str()), format!("depends: {d} is not a package of this recipe"));
        }
        for u in &self.users {
            check(ACCOUNT.is_match(&u.name) && u.name != "root", format!("bad user name {:?}", u.name));
            check(u.groups.iter().all(|g| ACCOUNT.is_match(g)), format!("{}: bad group name", u.name));
            check(u.home == "/" || STATE_PATH.is_match(&u.home) && plain(&u.home), format!("{}: bad home {:?}", u.name, u.home));
            check(
                !u.description.contains(|c: char| c.is_control() || c == '"' || c == ':'),
                format!("{}: bad description", u.name),
            );
        }
        for d in &self.directories {
            check(
                STATE_PATH.is_match(&d.path) && plain(&d.path),
                format!("directories must be under /var, /etc, /srv or /run, got {:?}", d.path),
            );
            check(
                ACCOUNT.is_match(&d.owner) && (d.group.is_empty() || ACCOUNT.is_match(&d.group)),
                format!("{}: bad owner", d.path),
            );
        }
        for s in &self.services {
            check(UNIT.is_match(&s.unit), format!("bad unit name {:?}", s.unit));
        }
        for p in &self.permissions {
            check(INSTALL_PATH.is_match(&p.path) && plain(&p.path), format!("permissions: bad path {:?}", p.path));
            check(ACCOUNT.is_match(&p.owner) && ACCOUNT.is_match(&p.group), format!("{}: bad owner", p.path));
        }
    }

    /// Checks what the manifest alone cannot know: that its files exist, and that every
    /// `only` names something real. A typo there would silently drop a patch.
    pub fn check_files(&self, files: &Files, scopes: &[&str]) -> Result<()> {
        let mut errors = Vec::new();
        let patches = self.patches.iter().map(|p| (&p.file, &p.only));
        for (p, scope) in self.packages.iter().flat_map(|p| p.only.iter().chain(p.names.keys()).map(move |s| (p, s))) {
            if !scopes.contains(&scope.as_str()) {
                errors.push(format!("{}: unknown distro or target {scope:?}", p.name));
            }
        }
        if let Some(key) = self.source.signed_by.as_ref().filter(|k| !files.contains_key(*k)) {
            errors.push(format!("the file {key} does not exist"));
        }
        for (name, only) in patches.chain(self.files.iter().map(|f| (&f.from, &f.only))) {
            if !files.contains_key(name) {
                errors.push(format!("the file {name} does not exist"));
            }
            errors.extend(
                only.iter().filter(|s| !scopes.contains(&s.as_str())).map(|s| format!("{name}: unknown distro or target {s:?}")),
            );
        }
        if files.values().map(|c| c.len() / 4 * 3).sum::<usize>() > MAX_FILES {
            errors.push("the extra files are larger than 8 MiB in total".into());
        }
        if errors.is_empty() { Ok(()) } else { bail!("manifest: {}", errors.join("; ")) }
    }
}

pub fn parse_overrides(s: &str) -> Result<Overrides> {
    let o: Option<Overrides> = serde_yaml_ng::from_str(s).map_err(|e| anyhow!("overrides: {e}"))?;
    let o = o.unwrap_or_default();
    for (scope, m) in &o {
        for (c, p) in m {
            Capability::parse(c).map_err(|e| anyhow!("overrides: {scope}: {e}"))?;
            if !PACKAGE.is_match(p) {
                bail!("overrides: {scope}: bad package name {p:?}");
            }
        }
    }
    Ok(o)
}

/// Changes one override in the YAML text, leaving comments and order alone.
/// `package: None` removes the entry.
pub fn edit_override(text: &str, scope: &str, capability: &str, package: Option<&str>) -> Result<String> {
    let mut want = parse_overrides(text)?;
    match package {
        Some(p) => {
            want.entry(scope.into()).or_default().insert(capability.into(), p.into());
        }
        None => {
            let gone = want.get_mut(scope).and_then(|m| m.remove(capability));
            if gone.is_none() {
                bail!("no override for {capability} in {scope}");
            }
            want.retain(|_, m| !m.is_empty());
        }
    }
    let mut lines: Vec<String> = text.lines().filter(|l| l.trim() != "{}").map(Into::into).collect();
    let top = |l: &str| !l.is_empty() && !l.starts_with([' ', '#']);
    let start = lines.iter().position(|l| l.trim_end() == format!("{scope}:"));
    let end = start.map(|s| (s + 1..lines.len()).find(|&i| top(&lines[i])).unwrap_or(lines.len()));
    let entry =
        start.zip(end).and_then(|(s, e)| (s + 1..e).find(|&i| lines[i].trim_start().starts_with(&format!("{capability}:"))));
    match (package, start, entry) {
        (Some(p), _, Some(i)) => lines[i] = format!("  {capability}: {p}"),
        (Some(p), Some(s), None) => lines.insert(s + 1, format!("  {capability}: {p}")),
        (Some(p), None, None) => lines.extend([format!("{scope}:"), format!("  {capability}: {p}")]),
        (None, Some(s), Some(i)) => {
            lines.remove(i);
            if !want.contains_key(scope) {
                lines.remove(s);
            }
        }
        (None, ..) => {}
    }
    if want.is_empty() {
        lines.push("{}".into());
    }
    let out = lines.join("\n") + "\n";
    // Hand-written YAML can take forms this line editor does not know.
    if parse_overrides(&out).ok().as_ref() != Some(&want) {
        bail!("overrides.yaml has an unusual layout, edit it by hand");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_manifests_parse() {
        for p in ["packages/tmux/package.yaml", "packages/htop/package.yaml"] {
            Manifest::parse(&std::fs::read_to_string(p).unwrap()).unwrap();
        }
        parse_overrides(&std::fs::read_to_string("overrides.yaml").unwrap()).unwrap();
    }

    #[test]
    fn system_integration() {
        let base = std::fs::read_to_string("packages/tmux/package.yaml").unwrap();
        let with = |s: &str| Manifest::parse(&format!("{base}\n{s}\n"));
        let m = with(
            "users: [{name: _x, home: /var/lib/x}]\ndirectories: [{path: /var/lib/x, owner: _x, mode: 0750}]\nservices: [{unit: x.service, enable: always}]\npermissions: [{path: /usr/bin/x, mode: 4755}]\npackages: [{name: libx, summary: s, files: ['$LIBDIR/libx.so.*'], names: {debian: libx1}}]",
        )
        .unwrap();
        assert_eq!((m.directories[0].mode.as_str(), m.permissions[0].mode.as_str()), ("750", "4755"));
        assert!(m.check_files(&Files::new(), &["debian"]).is_ok() && m.check_files(&Files::new(), &["fedora"]).is_err());
        for bad in [
            "users: [{name: root}]",
            "users: [{name: 'a b'}]",
            "directories: [{path: /home/x}]",
            "directories: [{path: /var/../root}]",
            "services: [{unit: 'x.service; id'}]",
            "services: [{unit: x.service, enable: sometimes}]",
            "permissions: [{path: /usr/bin/x, mode: 9999}]",
            "permissions: [{path: /usr/bin/x, mode: 'u+s'}]",
            "packages: [{name: tmux, summary: s, files: [/usr/bin/x]}]",
            "packages: [{name: x, summary: s, files: [bin/x]}]",
            "packages: [{name: x, summary: s, files: [/usr/bin/x], depends: [y]}]",
        ] {
            assert!(with(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn git_sources() {
        let good = "name: x-git\nsummary: s\nlicense: MIT\nmaintainer: a\nsource: {git: https://github.com/a/x, branch: main, nightly: true}\ninstead_of: [x]\nbuild: {system: autotools}\ntest: ['true']\n";
        let m = Manifest::parse(good).unwrap().with_version("1.0.r2.gabc");
        assert_eq!(m.version, "1.0.r2.gabc");
        for (from, to) in [
            ("https://github.com/a/x", "ssh://github.com/a/x"),
            ("branch: main", "branch: --upload-pack=id"),
            ("branch: main", "commit: abc"),
            ("nightly: true", "url: https://x"),
            ("instead_of: [x]", "instead_of: [x-git]"),
            ("name: x-git", "name: x-git\nversion: '1.0'"),
        ] {
            assert!(Manifest::parse(&good.replace(from, to)).is_err(), "{to}");
        }
    }

    #[test]
    fn patches_and_files() {
        let base = std::fs::read_to_string("packages/tmux/package.yaml").unwrap();
        let with = |s: &str| Manifest::parse(&format!("{base}\n{s}\n"));
        let m = with("patches: [a.patch, {file: b.patch, only: [debian-12]}]\nfiles: [{from: x.desktop, to: /usr/share/applications/x.desktop}]").unwrap();
        assert_eq!((m.patches[1].file.as_str(), m.patches[1].only.as_slice()), ("b.patch", &["debian-12".to_string()][..]));
        let files: Files = ["a.patch", "b.patch", "x.desktop"].map(|f| (f.to_string(), String::new())).into();
        m.check_files(&files, &["debian-12"]).unwrap();
        assert!(m.check_files(&files, &["debian-13"]).unwrap_err().to_string().contains("unknown distro"));
        assert!(m.check_files(&Files::new(), &["debian-12"]).unwrap_err().to_string().contains("does not exist"));
        for bad in [
            "patches: [../a.patch]",
            "files: [{from: x, to: /usr/../root/x}]",
            "files: [{from: x, to: /home/x}]",
            "files: [{from: x, to: '/usr/a b'}]",
            "patches: [{file: a, olny: [x]}]",
        ] {
            assert!(with(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn capabilities() {
        for s in [
            "perl(JSON::XS)",
            "python(ruamel.yaml)",
            "pkgconfig(gtk+-3.0)",
            "cmd(bison)",
            "header(sys/queue.h)",
            "soname(libx.so.1)",
        ] {
            assert_eq!(Capability::parse(s).unwrap().to_string(), s);
        }
        for s in ["libssl-dev", "cmd()", "cmd(a b)", "cmd($(id))", "cmd(-x)", "cmd(x);id", "cmd(x)\n"] {
            assert!(Capability::parse(s).is_err(), "{s:?}");
        }
    }

    #[test]
    fn rejects_metadata_injection_and_unsafe_sources() {
        let good = std::fs::read_to_string("packages/tmux/package.yaml").unwrap();
        for (from, to) in [
            ("summary: Terminal multiplexer", "summary: \"x\\nDepends: evil\""),
            ("https://github.com", "http://github.com"),
            ("- cmd(bison)", "- soname(libx.so.1)"),
            ("release: 1", "releese: 1"),
        ] {
            assert!(good.contains(from));
            assert!(Manifest::parse(&good.replace(from, to)).is_err(), "{to}");
        }
    }

    #[test]
    fn override_edits_keep_comments() {
        let text = "# top\ndebian:\n  cmd(a): a # why\n";
        let added = edit_override(text, "debian", "cmd(b)", Some("b")).unwrap();
        assert_eq!(added, "# top\ndebian:\n  cmd(b): b\n  cmd(a): a # why\n");
        assert_eq!(edit_override(&added, "debian", "cmd(b)", None).unwrap(), text);
        assert_eq!(edit_override("# top\n{}\n", "arch", "cmd(b)", Some("b")).unwrap(), "# top\narch:\n  cmd(b): b\n");
        assert_eq!(edit_override("arch:\n  cmd(b): b\n", "arch", "cmd(b)", None).unwrap(), "{}\n");
        assert!(edit_override(text, "debian", "cmd(zz)", None).is_err());
        assert!(edit_override(text, "debian", "cmd(b)", Some("b; id")).is_err());
    }
}
