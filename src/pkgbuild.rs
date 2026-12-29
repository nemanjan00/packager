//! Turns an Arch Linux PKGBUILD into the draft of a recipe. The metadata comes from .SRCINFO,
//! so nothing is ever run to read it; the PKGBUILD's functions only run in the build's sandbox.
//! Everything here is untrusted: anyone can publish in the AUR.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use regex::Regex;
use reqwest::Url;
use serde_json::Value;
use serde_yaml_ng::{Mapping, Value as Yaml};

use crate::docker::{Docker, Run};
use crate::fetch;
use crate::manifest::{Capability, FILE, Files, Manifest, NAME};
use crate::target::Target;
use crate::util::{sha256, shell_quote, write_file};

const MAX_FILE: usize = 1 << 20;
const MAX_FILES: usize = 40;

/// The recipe as Arch keeps it.
#[derive(Debug)]
pub struct Recipe {
    pub origin: String,
    pub pkgbuild: String,
    pub info: Info,
    /// The files next to it that it uses, such as patches.
    pub files: BTreeMap<String, Vec<u8>>,
}

#[derive(Debug)]
pub struct Draft {
    pub manifest: String,
    pub files: Files,
    /// What a person or the agent still has to look at.
    pub notes: Vec<String>,
}

/// .SRCINFO: what the PKGBUILD's variables come to.
#[derive(Debug, Default)]
pub struct Info {
    all: BTreeMap<String, Vec<String>>,
    /// Name, and what it sets for itself.
    packages: Vec<(String, BTreeMap<String, Vec<String>>)>,
}

impl Info {
    fn parse(text: &str) -> Self {
        let mut info = Self::default();
        for (k, v) in text.lines().filter_map(|l| l.trim().split_once('=')).map(|(k, v)| (k.trim(), v.trim())) {
            if k == "pkgname" {
                info.packages.push((v.into(), BTreeMap::new()));
                continue;
            }
            let into = info.packages.last_mut().map_or(&mut info.all, |(_, p)| p);
            into.entry(k.into()).or_default().push(v.into());
        }
        info
    }

    fn one(&self, key: &str) -> &str {
        self.all.get(key).and_then(|v| v.first()).map_or("", String::as_str)
    }

    fn list(&self, key: &str) -> &[String] {
        self.all.get(key).map_or(&[], Vec::as_slice)
    }

    /// Values for the whole recipe and for each package in it, without versions and repeats.
    fn names(&self, key: &str) -> Vec<String> {
        let mut out = Vec::new();
        for v in self.list(key).iter().chain(self.packages.iter().filter_map(|(_, p)| p.get(key)).flatten()) {
            let name = v.split(['<', '>', '=', ':']).next().unwrap_or_default().trim().to_string();
            if !name.is_empty() && !out.contains(&name) {
                out.push(name);
            }
        }
        out
    }

    fn sources(&self) -> Vec<SourceLine> {
        let list = |key: &str| self.list(key).iter().map(|s| SourceLine::parse(s));
        let mut out: Vec<SourceLine> = list("source").collect();
        for (s, sum) in out.iter_mut().zip(self.list("sha256sums")) {
            s.sha256 = Some(sum.clone()).filter(|s| s != "SKIP");
        }
        out
    }
}

/// `name::url`, `git+url#tag=v1` or the name of a file next to the PKGBUILD.
#[derive(Debug, Clone, PartialEq)]
struct SourceLine {
    file: String,
    url: Option<String>,
    /// The part after #, for git: ("tag", "v1").
    git: Option<Option<(String, String)>>,
    sha256: Option<String>,
}

impl SourceLine {
    fn parse(s: &str) -> Self {
        let (name, url) = s.split_once("::").map_or((None, s), |(n, u)| (Some(n), u));
        if !url.contains("://") {
            return Self { file: url.into(), url: None, git: None, sha256: None };
        }
        let last = |u: &str| u.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string();
        let is_git = url.starts_with("git+") || url.starts_with("git://");
        if !is_git {
            return Self { file: name.map_or_else(|| last(url), Into::into), url: Some(url.into()), git: None, sha256: None };
        }
        let url = url.trim_start_matches("git+").replacen("git://", "https://", 1);
        let (url, fragment) = url.split_once('#').map_or((url.as_str(), None), |(u, f)| (u, Some(f)));
        let url = url.split('?').next().unwrap_or_default();
        let fragment = fragment.and_then(|f| f.split('?').next()).and_then(|f| f.split_once('='));
        let file = name.map_or_else(|| last(url).trim_end_matches(".git").to_string(), Into::into);
        Self { file, url: Some(url.into()), git: Some(fragment.map(|(k, v)| (k.into(), v.into()))), sha256: None }
    }

    fn is_signature(&self) -> bool {
        [".sig", ".asc", ".sign"].iter().any(|e| self.file.ends_with(e))
    }

    fn is_archive(&self) -> bool {
        static ARCHIVE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\.(tar(\.[a-z0-9]+)?|t[gbx]z|tzst|crate|gem)$").expect("valid regex"));
        self.git.is_some() || ARCHIVE.is_match(&self.file) || self.url.as_deref().is_some_and(|u| u.contains("/tar.gz/"))
    }

    /// Where to download a git source that stays at one tag or commit.
    fn archive_url(&self) -> Option<String> {
        static HUB: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^https://github\.com/([^/]+/[^/]+?)(\.git)?/?$").expect("valid regex"));
        let url = self.url.as_deref()?;
        let Some(git) = &self.git else { return Some(url.into()) };
        let repo = HUB.captures(url)?[1].to_string();
        match git.as_ref().map(|(k, v)| (k.as_str(), v))? {
            ("tag", v) => Some(format!("https://github.com/{repo}/archive/refs/tags/{v}.tar.gz")),
            ("commit", v) => Some(format!("https://github.com/{repo}/archive/{v}.tar.gz")),
            _ => None,
        }
    }
}

/// Fetches a PKGBUILD, .SRCINFO and the files they name, from Arch or else the AUR.
pub async fn get(name: &str) -> Result<Recipe> {
    if !NAME.is_match(name) {
        bail!("bad package name {name:?}");
    }
    // GitLab writes a plus in project names as "plus".
    let official = |base: &str| {
        let base = base.replace('+', "plus");
        (format!("https://gitlab.archlinux.org/archlinux/packaging/packages/{base}/-/raw/main/"), String::new())
    };
    let aur = |base: &str| ("https://aur.archlinux.org/cgit/aur.git/plain/".to_string(), format!("?h={}", encode(base)));
    let search = |url: String| async move {
        let found: Value = serde_json::from_slice(&fetch_file(&url).await?)?;
        let base = found["results"].as_array().into_iter().flatten().find_map(|r| {
            let named = r["pkgname"] == name || r["Name"] == name;
            r["pkgbase"].as_str().or(r["PackageBase"].as_str()).filter(|b| named && NAME.is_match(b))
        });
        anyhow::Ok(base.map(String::from))
    };
    let q = encode(name);
    let (origin, (before, after)) =
        if let Some(base) = search(format!("https://archlinux.org/packages/search/json/?name={q}")).await? {
            ("Arch Linux's own repositories".to_string(), official(&base))
        } else if let Some(base) = search(format!("https://aur.archlinux.org/rpc/v5/info?arg[]={q}")).await? {
            ("the AUR, where anyone can publish".to_string(), aur(&base))
        } else {
            bail!("neither Arch Linux nor the AUR has a package called {name}");
        };
    let file = |f: &str| fetch_text(format!("{before}{}{after}", encode(f)));
    let pkgbuild = file("PKGBUILD").await?;
    let info = Info::parse(&file(".SRCINFO").await?);
    if info.packages.is_empty() {
        bail!("{name}: .SRCINFO names no package");
    }
    let local = info.sources().into_iter().filter(|s| s.url.is_none()).map(|s| s.file);
    let mut wanted: BTreeSet<String> = local.collect();
    wanted.extend(info.names("install"));
    let mut files = BTreeMap::new();
    for f in wanted.into_iter().filter(|f| FILE.is_match(f)).take(MAX_FILES) {
        let content = fetch_file(&format!("{before}{}{after}", encode(&f))).await?;
        files.insert(f, content);
    }
    Ok(Recipe { origin: format!("{origin}: {before}PKGBUILD{after}"), pkgbuild, info, files })
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).into() } else { format!("%{b:02X}") })
        .collect()
}

async fn fetch_text(url: String) -> Result<String> {
    Ok(String::from_utf8_lossy(&fetch_file(&url).await?).into_owned())
}

/// The AUR's web server is often too busy for a moment.
async fn fetch_file(url: &str) -> Result<Vec<u8>> {
    let mut tried = 0;
    loop {
        match fetch::get(url, MAX_FILE).await {
            Err(e) if tried < 3 && ["429", "502", "503", "504"].iter().any(|s| e.to_string().contains(&format!(": {s} "))) => {
                tried += 1;
                tokio::time::sleep(Duration::from_secs(tried)).await;
            }
            r => return r,
        }
    }
}

impl Recipe {
    /// The PKGBUILD and the text files next to it, for reading.
    pub fn text(&self) -> String {
        let mut out = format!("# {}\n{}", self.origin, self.pkgbuild);
        for (name, content) in &self.files {
            match std::str::from_utf8(content) {
                Ok(t) => write!(out, "\n# file: {name}\n{t}"),
                Err(_) => write!(out, "\n# file: {name}, binary, {} bytes\n", content.len()),
            }
            .ok();
        }
        out
    }

    /// Writes the first version of a recipe. It downloads the sources to pin them, and asks
    /// Arch's index what the dependencies contain, since only that means something elsewhere.
    pub async fn draft(&self, name: &str, maintainer: &str, cache: &Path, d: &Docker, arch: &Target) -> Result<Draft> {
        let info = &self.info;
        let mut notes = Vec::new();
        let mut m = Mapping::new();
        let mut set = |k: &str, v: Yaml| m.insert(k.into(), v);
        let text = |s: &str| Yaml::from(s.split_whitespace().collect::<Vec<_>>().join(" "));

        let (sources, skipped): (Vec<_>, Vec<_>) =
            info.sources().into_iter().filter(|s| s.url.is_some()).partition(|s| !s.is_signature());
        for s in skipped {
            notes.push(format!(
                "upstream signs its releases: {}. Add source.signature and signed_by with the key {}",
                s.url.unwrap_or_default(),
                info.names("validpgpkeys").join(", ")
            ));
        }
        let mut sources = sources.into_iter();
        let main = sources.next().context("the PKGBUILD downloads nothing, so there is no source to build")?;
        let follows = main.git.as_ref().is_some_and(|g| g.as_ref().is_none_or(|(k, _)| k == "branch"));

        let (epoch, version) = (info.one("epoch"), info.one("pkgver"));
        if !["", "0"].contains(&epoch) {
            notes.push(format!("the PKGBUILD has epoch {epoch}, which recipes do not have"));
        }
        set("name", name.into());
        if !follows {
            set("version", version.replace('_', ".").into());
        }
        set("summary", text(info.one("pkgdesc")));
        if info.one("url").starts_with("http") {
            set("homepage", info.one("url").into());
        }
        set("license", text(&info.list("license").join(" AND ")));
        set("maintainer", maintainer.into());

        let mut unpacked = Vec::new();
        let mut source = Mapping::new();
        if follows {
            source.insert("git".into(), main.url.clone().unwrap_or_default().into());
            if let Some(Some((_, branch))) = &main.git {
                source.insert("branch".into(), branch.clone().into());
            }
        } else {
            let (url, sum) = pin(&main, cache).await?;
            unpacked.push((main.clone(), "$PWD".to_string(), sum.clone()));
            source.insert("url".into(), url.into());
            source.insert("sha256".into(), sum.into());
        }
        set("source", source.into());
        let mut extra: Vec<Yaml> = Vec::new();
        let mut taken = BTreeSet::new();
        for s in sources {
            let mut short: String =
                s.file.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '-' }).collect();
            if s.is_archive() {
                // Without the version or commit, so that an update does not have to rename it.
                static TAIL: LazyLock<Regex> = LazyLock::new(|| {
                    Regex::new(r"([-_.]v?([0-9][0-9A-Za-z.]*|[0-9a-f]{7,40}))?(\.(tar(\.[a-z0-9]+)?|t[a-z]+|crate|gem))?$")
                        .expect("valid regex")
                });
                short = TAIL.replace(&short, "").into_owned();
            }
            if !FILE.is_match(&short) || !taken.insert(short.clone()) {
                short = format!("source{}", extra.len() + 2);
            }
            let (url, sum) = match pin(&s, cache).await {
                Ok(p) => p,
                Err(e) => {
                    notes.push(format!("the source {} is missing: {e:#}", s.file));
                    continue;
                }
            };
            let mut one = Mapping::new();
            one.insert("name".into(), short.clone().into());
            one.insert("url".into(), url.into());
            one.insert("sha256".into(), sum.clone().into());
            if !s.is_archive() {
                one.insert("unpack".into(), false.into());
            }
            extra.push(one.into());
            unpacked.push((s, format!("$SOURCES/{short}"), sum));
        }
        if !extra.is_empty() {
            set("extra_sources", extra.into());
        }
        let other_arches: Vec<&str> = info.all.keys().filter(|k| k.starts_with("source_")).map(String::as_str).collect();
        if !other_arches.is_empty() {
            notes.push(format!("left out sources for single architectures: {}", other_arches.join(", ")));
        }

        let (conflicts, provides) = (info.names("conflicts"), info.names("provides"));
        let instead: Vec<Yaml> = provides
            .iter()
            .filter(|p| conflicts.contains(p) && *p != name && NAME.is_match(p))
            .map(|p| p.as_str().into())
            .collect();
        if !instead.is_empty() {
            set("instead_of", instead.into());
        }

        // Where makepkg would have unpacked everything, and which licenses there are.
        let archives: Vec<&(SourceLine, String, String)> = unpacked.iter().filter(|(s, ..)| s.is_archive()).collect();
        let copies = archives.iter().enumerate().map(|(i, (.., sum))| (fetch::source_path(cache, sum), format!("/archive{i}")));
        let depends = info.names("depends");
        let mut asked: Vec<String> = info.names("makedepends");
        asked.extend(depends.iter().filter(|p| !info.names("makedepends").contains(p)).cloned());
        // Names like libcap.so come with the package they are from, and scanning finds them.
        asked.retain(|p| NAME.is_match(p) && !p.ends_with(".so"));
        let (_, base) = d.toolchain(cache, arch).await?;
        let opts = || ["--network", "none", "--cap-drop", "ALL"].map(String::from).to_vec();
        let list = "for f in /archive*; do [ -e \"$f\" ] || continue; echo \"$f\"; tar tf \"$f\" | sed 's|^\\./||' | awk -F/ 'NF && $1 != \"pax_global_header\" && NR <= 100000 && !seen[$1 \"/\" (NF > 1 ? $2 : \"\")]++ { print $1 \"/\" (NF > 2 || $2 == \"\" ? \"\" : $2) }'; done";
        let listed = d
            .run(arch, Run { image: &base, script: list, opts: opts(), copy_in: copies.collect(), ..Default::default() })
            .await?;
        let tops = tops(&listed);
        if let Some((_, files)) = tops.first().filter(|_| !follows) {
            static LICENSE: LazyLock<Regex> =
                LazyLock::new(|| Regex::new(r"(?i)^(licen[cs]e|copying|copyright)([._-].*)?$").expect("valid regex"));
            let found: Vec<Yaml> = files.iter().filter(|f| LICENSE.is_match(f)).map(|f| f.as_str().into()).collect();
            if !found.is_empty() {
                set("license_files", found.into());
            }
        }

        let script = &arch.builder.capabilities;
        let known = d.run(arch, Run { image: &base, script, opts: opts(), args: asked.clone(), ..Default::default() }).await?;
        let mut offers: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (p, c) in known.lines().filter_map(|l| l.split_once('\t')) {
            offers.entry(p).or_default().push(c);
        }
        let mut build_requires: BTreeSet<String> = BTreeSet::new();
        let mut runtime: Vec<Yaml> = Vec::new();
        for p in &asked {
            let caps = offers.get(p.as_str()).map_or(&[][..], Vec::as_slice);
            match translate(p, caps, depends.contains(p)) {
                Needs::Nothing => {}
                Needs::Build(c) => build_requires.extend(c),
                Needs::Run(c) => {
                    let mut need = Mapping::new();
                    need.insert("needs".into(), c.into());
                    need.insert("for".into(), format!("Arch's package depends on {p}").into());
                    runtime.push(need.into());
                }
                Needs::Unknown(why) => notes.push(format!("dependency {p}: {why}")),
            }
        }
        if !build_requires.is_empty() {
            set("build_requires", build_requires.into_iter().map(Yaml::from).collect::<Vec<_>>().into());
        }
        if !runtime.is_empty() {
            let mut r = Mapping::new();
            r.insert("requires".into(), runtime.into());
            set("runtime", r.into());
        }
        for o in info.list("optdepends").iter().chain(info.packages.iter().filter_map(|(_, p)| p.get("optdepends")).flatten()) {
            notes.push(format!("optional: {o}"));
        }
        if info.packages.len() > 1 {
            let names: Vec<&str> = info.packages.iter().map(|(n, _)| n.as_str()).collect();
            notes.push(format!("the PKGBUILD makes several packages, here they are one: {}. See packages:", names.join(", ")));
        }
        for f in info.names("install") {
            notes.push(format!(
                "{f} runs at install time on Arch: use users, directories, services or scripts for what is needed"
            ));
        }
        if self.pkgbuild.contains("/usr/share/licenses") {
            notes.push("the script installs licenses where Arch keeps them; license_files does that for every distro".into());
        }
        if self.pkgbuild.contains("/usr/lib/") {
            notes.push("the script names /usr/lib, which for libraries has to be $LIBDIR: it differs per distro".into());
        }

        let mut build = Mapping::new();
        build.insert("system".into(), "script".into());
        build.insert("script".into(), self.script(&unpacked, &tops, follows.then_some(main.file.as_str())).into());
        set("build", build.into());
        set("test", vec![Yaml::from("echo 'write a test that uses the program'; exit 1")].into());
        notes.push("the test is only a placeholder that fails".into());

        let mut manifest = format!("# Translated from {}\n", self.origin);
        for n in &notes {
            writeln!(manifest, "# TODO {}", n.split_whitespace().collect::<Vec<_>>().join(" "))?;
        }
        manifest += &serde_yaml_ng::to_string(&m)?;
        Manifest::parse(&manifest).with_context(|| format!("the PKGBUILD does not translate to a valid recipe:\n{manifest}"))?;
        let install = info.names("install");
        let files = self.files.iter().filter(|(n, _)| !install.contains(n));
        Ok(Draft { manifest, files: files.map(|(n, c)| (n.clone(), STANDARD.encode(c))).collect(), notes })
    }

    /// Runs the PKGBUILD's own functions, with the directories makepkg would have made.
    fn script(&self, unpacked: &[(SourceLine, String, String)], tops: &[(String, Vec<String>)], git: Option<&str>) -> String {
        let info = &self.info;
        let (body, functions) = functions(&self.pkgbuild);
        let mut out = String::from(
            "# The steps of the PKGBUILD, in the directories makepkg would have made\nsrcdir=/tmp/srcdir pkgdir=$DESTDIR startdir=$FILES\nmkdir $srcdir\n",
        );
        if let Some(name) = git {
            writeln!(out, "cp -a . \"$srcdir\"/{}", shell_quote(name)).ok();
        }
        let mut tops = tops.iter();
        for (s, from, _) in unpacked {
            let to = if s.is_archive() { tops.next().map_or(s.file.as_str(), |t| t.0.as_str()) } else { s.file.as_str() };
            // A clone is called like the repository, an archive of it also has the tag.
            let to = if s.git.is_some() { s.file.as_str() } else { to };
            writeln!(out, "cp -a \"{from}\" \"$srcdir\"/{}", shell_quote(to)).ok();
        }
        if self.files.keys().any(|f| !info.names("install").contains(f)) {
            out += "cp \"$FILES\"/* \"$srcdir\"/\n";
        }
        out += "set +u\n";
        for (var, value) in [
            ("pkgbase", info.one("pkgbase")),
            ("pkgname", info.packages.first().map_or("", |p| p.0.as_str())),
            ("pkgver", info.one("pkgver")),
            ("pkgrel", info.one("pkgrel")),
            ("url", info.one("url")),
        ] {
            if Regex::new(&format!(r"\$\{{?{var}\b")).is_ok_and(|r| r.is_match(&body)) {
                let version = var == "pkgver" && git.is_some();
                writeln!(out, "{var}={}", if version { "$VERSION".into() } else { shell_quote(value) }).ok();
            }
        }
        if body.contains("CARCH") {
            out += "CARCH=$(uname -m)\n";
        }
        out += body.trim_end();
        out.push('\n');
        let steps = ["prepare", "build", "package"].map(String::from).into_iter().filter(|s| functions.contains(s));
        let split = functions.iter().filter(|f| f.starts_with("package_")).cloned();
        for step in steps.chain(split) {
            writeln!(out, "(cd \"$srcdir\"; {step})").ok();
        }
        out
    }
}

impl Draft {
    pub fn text(&self) -> String {
        let names: Vec<&str> = self.files.keys().map(String::as_str).collect();
        format!("# package.yaml, translated by a program and not built yet\n{}\n# files: {}", self.manifest, names.join(", "))
    }

    pub fn write(&self, dir: &Path) -> Result<()> {
        if dir.exists() {
            bail!("{} already exists", dir.display());
        }
        for (name, content) in &self.files {
            write_file(&dir.join("files").join(name), &STANDARD.decode(content)?, 0o644)?;
        }
        write_file(&dir.join("package.yaml"), self.manifest.as_bytes(), 0o644)
    }
}

/// Downloads a source and returns its address and sha256, which must be what the PKGBUILD says.
async fn pin(s: &SourceLine, cache: &Path) -> Result<(String, String)> {
    let url = s.archive_url().with_context(|| format!("{} is not a pinned download", s.file))?;
    let url = Url::parse(&url).map(|u| if u.scheme() == "http" { url.replacen("http://", "https://", 1) } else { url })?;
    let content = fetch::get(&url, fetch::MAX_SOURCE).await?;
    let sum = sha256(&content);
    // The sum of a git source is that of the clone, not of the archive.
    if let Some(want) = s.sha256.as_ref().filter(|w| s.git.is_none() && **w != sum) {
        bail!("{url}: sha256 is {sum}, the PKGBUILD pins {want}");
    }
    write_file(&fetch::source_path(cache, &sum), &content, 0o644)?;
    Ok((url, sum))
}

/// The top directory of each archive with the files right in it.
fn tops(listed: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for l in listed.lines() {
        if l.starts_with("/archive") {
            out.push(Default::default());
        } else if let (Some(last), Some((top, file))) = (out.last_mut(), l.split_once('/')) {
            if last.0.is_empty() {
                last.0 = top.into();
            }
            if !file.is_empty() {
                last.1.push(file.into());
            }
        }
    }
    out
}

#[derive(Debug, PartialEq)]
enum Needs {
    /// Every toolchain has it.
    Nothing,
    Build(Vec<String>),
    Run(String),
    Unknown(String),
}

/// What a package is needed for, from what it contains.
fn translate(package: &str, caps: &[&str], at_runtime: bool) -> Needs {
    if caps == ["+"] {
        return Needs::Nothing;
    }
    if caps.is_empty() || caps == ["-"] {
        return Needs::Unknown("not a package of Arch's repositories. If it is from the AUR, port it first".into());
    }
    let plain = |s: &str| {
        let s: String = s.to_lowercase().chars().filter(char::is_ascii_alphanumeric).collect();
        s.strip_prefix("lib").map(String::from).unwrap_or(s)
    };
    let of = |kind: &str| {
        let all = caps.iter().filter_map(|c| Capability::parse(c).ok()).filter(|c| c.kind == kind);
        all.collect::<Vec<_>>()
    };
    let named = |all: &[Capability]| {
        let want = plain(package);
        let name = |c: &Capability| plain(c.name.rsplit('/').next().unwrap_or_default().trim_end_matches(".h"));
        all.iter().find(|c| name(c) == want).map(ToString::to_string)
    };
    let (pc, headers, commands, python) = (of("pkgconfig"), of("header"), of("cmd"), of("python"));
    if let Some(c) = named(&commands).filter(|_| !at_runtime) {
        return Needs::Build(vec![c]);
    }
    // The wide version is the one distros build everything against.
    if package == "ncurses" {
        return Needs::Build(vec!["pkgconfig(ncursesw)".into()]);
    }
    if let Some(c) = named(&pc) {
        return Needs::Build(vec![c]);
    }
    if let Some(p) = python.first() {
        return if at_runtime { Needs::Run(p.to_string()) } else { Needs::Build(vec![p.to_string()]) };
    }
    if (1..=3).contains(&pc.len()) {
        return Needs::Build(pc.iter().map(ToString::to_string).collect());
    }
    if pc.len() > 3 {
        let names: Vec<String> = pc.iter().take(40).map(ToString::to_string).collect();
        return Needs::Unknown(format!("pick what the source uses of {}", names.join(", ")));
    }
    if let Some(c) = named(&headers).or_else(|| headers.iter().min_by_key(|h| h.name.len()).map(ToString::to_string)) {
        return Needs::Build(vec![c]);
    }
    match named(&commands).or_else(|| commands.first().filter(|_| commands.len() == 1).map(ToString::to_string)) {
        Some(c) if at_runtime => Needs::Run(c),
        Some(c) => Needs::Build(vec![c]),
        None if commands.is_empty() => Needs::Unknown("has no library, header or command to look for in other distros".into()),
        None => {
            let names: Vec<String> = commands.iter().take(40).map(ToString::to_string).collect();
            Needs::Unknown(format!("pick what is used of {}", names.join(", ")))
        }
    }
}

/// Everything of a PKGBUILD but its metadata, and the names of its functions. It relies on
/// how PKGBUILDs are written: a function ends with a brace at the start of a line.
fn functions(pkgbuild: &str) -> (String, Vec<String>) {
    static FUNCTION: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:function\s+)?([A-Za-z_][A-Za-z0-9_+.@-]*)\s*\(\s*\)").expect("valid regex"));
    static FIELD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^(pkgbase|pkgname|pkgver|pkgrel|epoch|pkgdesc|arch|url|license|groups|backup|options|install|changelog|noextract|validpgpkeys|(depends|makedepends|checkdepends|optdepends|provides|conflicts|replaces|source|(ck|md5|sha1|sha224|sha256|sha384|sha512|b2)sums)(_[a-z0-9_]+)?)\+?=",
        )
        .expect("valid regex")
    });
    const DROPPED: &[&str] = &["pkgver", "check", "verify"];
    let mut out = String::new();
    let mut names = Vec::new();
    let mut lines = pkgbuild.lines();
    while let Some(l) = lines.next() {
        if let Some(c) = FUNCTION.captures(l) {
            let name = c[1].to_string();
            let mut whole = format!("{l}\n");
            if !l.trim_end().ends_with('}') {
                for l in lines.by_ref() {
                    whole += l;
                    whole.push('\n');
                    if l.starts_with('}') || l.starts_with(')') {
                        break;
                    }
                }
            }
            if !DROPPED.contains(&name.as_str()) {
                out += &whole;
                names.push(name);
            }
        } else if FIELD.is_match(l) {
            let value = l.split_once('=').map_or("", |(_, v)| v);
            if value.starts_with('(') && !closes(value) {
                for l in lines.by_ref() {
                    if closes(l) {
                        break;
                    }
                }
            }
        } else if !l.trim().is_empty() && !l.starts_with('#') {
            out += l;
            out.push('\n');
        }
    }
    (out, names)
}

/// Whether an array ends on this line; parentheses in quotes, as in optdepends, do not count.
fn closes(line: &str) -> bool {
    let mut quote = None;
    for c in line.chars() {
        match (quote, c) {
            (None, '#') => return false,
            (None, ')') => return true,
            (None, '\'' | '"') => quote = Some(c),
            (Some(q), _) if q == c => quote = None,
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_srcinfo() {
        let i = Info::parse(
            "pkgbase = a\n\tpkgver = 1.0\n\tdepends = b>=2\n\tdepends = b<3\n\tsource = a-1.0.tar.gz::https://x.org/1.0.tar.gz\n\tsource = fix.patch\n\tsha256sums = 12\n\tsha256sums = SKIP\n\npkgname = a\n\npkgname = a-libs\n\tdepends = c\n",
        );
        assert_eq!(i.names("depends"), ["b", "c"]);
        assert_eq!(i.packages.len(), 2);
        let s = i.sources();
        assert_eq!((s[0].file.as_str(), s[0].sha256.as_deref()), ("a-1.0.tar.gz", Some("12")));
        assert_eq!((s[1].url.as_deref(), s[1].sha256.as_deref()), (None, None));
    }

    #[test]
    fn git_sources() {
        let url = |s: &str| SourceLine::parse(s).archive_url();
        let hub = "https://github.com/a/b/archive";
        assert_eq!(url("b::git+https://github.com/a/b.git#tag=v1?signed"), Some(format!("{hub}/refs/tags/v1.tar.gz")));
        assert_eq!(url("git+https://github.com/a/b#commit=12ab"), Some(format!("{hub}/12ab.tar.gz")));
        assert_eq!(url("git+https://github.com/a/b.git"), None);
        assert_eq!(SourceLine::parse("git+https://github.com/a/b.git").file, "b");
    }

    #[test]
    fn dependencies_become_capabilities() {
        let build = |c: &[&str]| Needs::Build(c.iter().map(|s| s.to_string()).collect());
        assert_eq!(translate("rtl-sdr", &["cmd(rtl_test)", "pkgconfig(librtlsdr)"], true), build(&["pkgconfig(librtlsdr)"]));
        assert_eq!(translate("cmake", &["cmd(ccmake)", "cmd(cmake)"], false), build(&["cmd(cmake)"]));
        assert_eq!(translate("curl", &["cmd(curl)", "pkgconfig(libcurl)"], true), build(&["pkgconfig(libcurl)"]));
        assert_eq!(
            translate("lm_sensors", &["cmd(sensors)", "header(sensors/sensors.h)"], true),
            build(&["header(sensors/sensors.h)"])
        );
        assert_eq!(
            translate("xdg-utils", &["cmd(xdg-open)", "cmd(xdg-mime)"], true),
            Needs::Unknown("pick what is used of cmd(xdg-open), cmd(xdg-mime)".into())
        );
        assert_eq!(translate("jq", &["cmd(jq)"], true), Needs::Run("cmd(jq)".into()));
        assert_eq!(translate("glibc", &["+"], true), Needs::Nothing);
        assert!(matches!(translate("x", &["-"], true), Needs::Unknown(_)));
    }

    #[test]
    fn keeps_functions_and_own_variables() {
        let (body, names) = functions(
            "# Maintainer: x\npkgname=a\n_sha=12\noptdepends=('b: does (things)'\n  'c: more')\nsource=(\"x\")\nsource+=(\"y\"\n)\npkgver() {\n  git describe\n}\n\nbuild() {\n  if true; then\n    make\n  fi\n}\npackage() { make install; }\n",
        );
        assert_eq!(body, "_sha=12\nbuild() {\n  if true; then\n    make\n  fi\n}\npackage() { make install; }\n");
        assert_eq!(names, ["build", "package"]);
    }
}
