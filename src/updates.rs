//! Notices new upstream releases and moves a recipe to one. No LLM is involved here.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::fetch;
use crate::manifest::{Manifest, VERSION};
use crate::util::{lock, write_file};
use crate::vcs;

/// What the last look upstream found.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Found {
    pub latest: Option<String>,
    pub url: Option<String>,
    pub error: Option<String>,
    pub checked_at: DateTime<Utc>,
    /// When this service first saw that version. Upstream cannot backdate it.
    #[serde(default)]
    pub first_seen: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Move {
    Release { version: String, url: String },
    Commit(String),
}

impl Move {
    /// The version, or enough of the commit to recognise it.
    pub fn label(&self) -> String {
        match self {
            Self::Release { version, .. } => version.clone(),
            Self::Commit(c) => c[..7].into(),
        }
    }
}

pub struct Updates {
    file: PathBuf,
    found: Mutex<BTreeMap<String, Found>>,
}

impl Updates {
    pub fn open(file: PathBuf) -> Result<Self> {
        let found = if file.exists() { serde_json::from_slice(&std::fs::read(&file)?)? } else { BTreeMap::new() };
        Ok(Self { file, found: Mutex::new(found) })
    }

    pub fn get(&self, name: &str) -> Option<Found> {
        lock(&self.found).get(name).cloned()
    }

    /// What a recipe could move to, if anything. For git sources that depends on the commit
    /// that is published.
    pub fn available(&self, m: &Manifest, published: Option<&str>) -> Option<Move> {
        let f = self.get(&m.name)?;
        let latest = f.latest?;
        if m.source.git.is_some() {
            return (published? != latest && m.source.commit.is_none()).then_some(Move::Commit(latest));
        }
        (compare(&latest, &m.version) == Ordering::Greater).then_some(Move::Release { version: latest, url: f.url? })
    }

    pub async fn check(&self, m: &Manifest) -> Result<()> {
        let mut f = Found { checked_at: Utc::now(), ..Default::default() };
        match newest(m).await {
            Ok(Some((version, url))) => (f.latest, f.url) = (Some(version), Some(url)),
            Ok(None) => {}
            Err(e) => f.error = Some(format!("{e:#}")),
        }
        let mut all = lock(&self.found);
        let same = all.get(&m.name).filter(|old| old.latest == f.latest && old.first_seen != DateTime::<Utc>::default());
        f.first_seen = same.map_or(f.checked_at, |old| old.first_seen);
        all.insert(m.name.clone(), f);
        write_file(&self.file, &serde_json::to_vec_pretty(&*all)?, 0o644)
    }

    /// Forgets packages that are gone, whose old check would otherwise always look overdue.
    pub fn keep(&self, names: &[String]) {
        lock(&self.found).retain(|n, _| names.contains(n));
    }

    pub fn last_check(&self) -> Option<DateTime<Utc>> {
        lock(&self.found).values().map(|f| f.checked_at).min()
    }
}

static GITHUB: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^https://github\.com/([^/]+/[^/]+)/(?:releases/download/([^/]+)/[^/]+|archive/(?:refs/tags/)?([^/]+?)\.(?:tar\.\w+|tgz|zip))$")
        .expect("valid regex")
});
static UNSTABLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(alpha|beta|rc|pre|dev|nightly)").expect("valid regex"));

/// Finds the newest stable version upstream, and where its source is.
async fn newest(m: &Manifest) -> Result<Option<(String, String)>> {
    if m.update.ignore {
        return Ok(None);
    }
    if let Some(git) = &m.source.git {
        let id = vcs::head(git, m.source.branch.as_deref()).await?;
        return Ok(Some((id, git.clone())));
    }
    let moved = |v: &str| m.source.url.replace(&m.version, v);
    if !m.source.url.contains(&m.version) {
        bail!("the source URL does not contain the version, so a new one cannot be worked out");
    }
    if let (Some(url), Some(pattern)) = (&m.update.url, &m.update.pattern) {
        let page = String::from_utf8_lossy(&fetch::get(url, 8 << 20).await?).into_owned();
        let re = Regex::new(pattern)?;
        let versions = re.captures_iter(&page).filter_map(|c| Some(c.get(1)?.as_str().to_string()));
        return Ok(highest(versions).map(|v| (v.clone(), moved(&v))));
    }
    let c = GITHUB
        .captures(&m.source.url)
        .ok_or_else(|| anyhow!("only GitHub is watched by itself; add update: {{url, pattern}} to the recipe"))?;
    let tag = c.get(2).or(c.get(3)).context("tag")?.as_str();
    let (before, after) = tag.split_once(&m.version).ok_or_else(|| anyhow!("the tag {tag} does not contain the version"))?;
    let version = |t: &str| Some(t.strip_prefix(before)?.strip_suffix(after)?.to_string());
    let api = format!("https://api.github.com/repos/{}", &c[1]);
    let releases: Vec<Value> = serde_json::from_slice(&fetch::get(&format!("{api}/releases?per_page=30"), 16 << 20).await?)?;
    if c.get(2).is_some() {
        // Only releases that have the file we would download.
        let usable = releases.iter().filter(|r| r["draft"] != true && r["prerelease"] != true).filter_map(|r| {
            let v = version(r["tag_name"].as_str()?)?;
            let url = moved(&v);
            r["assets"].as_array()?.iter().any(|a| a["browser_download_url"] == url.as_str()).then_some(v)
        });
        return Ok(highest(usable).map(|v| (v.clone(), moved(&v))));
    }
    // Many projects only tag.
    let tags: Vec<Value> = serde_json::from_slice(&fetch::get(&format!("{api}/tags?per_page=100"), 16 << 20).await?)?;
    let unstable: Vec<&str> =
        releases.iter().filter(|r| r["prerelease"] == true).filter_map(|r| r["tag_name"].as_str()).collect();
    let versions = tags.iter().filter_map(|t| t["name"].as_str()).filter(|t| !unstable.contains(t)).filter_map(version);
    Ok(highest(versions).map(|v| (v.clone(), moved(&v))))
}

fn highest(versions: impl Iterator<Item = String>) -> Option<String> {
    versions.filter(|v| VERSION.is_match(v) && !UNSTABLE.is_match(v)).max_by(|a, b| compare(a, b))
}

/// Orders versions by their runs of digits and letters: 1.10 > 1.9, 3.8a > 3.8.
pub fn compare(a: &str, b: &str) -> Ordering {
    static PARTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9]+|[A-Za-z]+").expect("valid regex"));
    let (mut a, mut b) = (PARTS.find_iter(a), PARTS.find_iter(b));
    loop {
        let (x, y) = match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => (x.as_str(), y.as_str()),
        };
        let order = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            (Ok(_), Err(_)) => Ordering::Greater,
            (Err(_), Ok(_)) => Ordering::Less,
            _ => x.cmp(y),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

/// Rewrites a recipe for a new version: the version itself, the source, and tests or build
/// steps that mention the old one.
pub fn bump(text: &str, m: &Manifest, version: &str, url: &str, sha256: &str) -> Result<String> {
    let old = Regex::new(&format!(r"(^|[^0-9.]){}($|[^0-9A-Za-z.]|\.[^0-9])", regex::escape(&m.version)))?;
    let lines = text.lines().map(|l| {
        let key = l.split(':').next().unwrap_or_default();
        if key == "release" {
            return "release: 1".to_string();
        }
        if key == "version" {
            // Quoted, or YAML would read 3.10 as the number 3.1.
            return format!("version: \"{version}\"");
        }
        // Licenses have versions of their own.
        if ["license", "homepage", "name", "maintainer"].contains(&key) || l.trim_start().starts_with('#') {
            return l.to_string();
        }
        let l = l.replace(&m.source.sha256, sha256);
        // Twice, because neighbouring matches share the character between them.
        let l = old.replace_all(&l, format!("${{1}}{version}${{2}}")).into_owned();
        old.replace_all(&l, format!("${{1}}{version}${{2}}")).into_owned()
    });
    let out = lines.collect::<Vec<_>>().join("\n") + "\n";
    let new = Manifest::parse(&out).context("the recipe could not be moved to the new version")?;
    let signed = |s: &Option<String>| s.as_ref().map(|s| s.replace(&m.version, version));
    if new.source.signature != signed(&m.source.signature)
        || new.version != version
        || new.source.url != url
        || new.source.sha256 != sha256
        || new.release != 1
    {
        bail!("the recipe could not be moved to {version} automatically; edit it by hand");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_order() {
        for (a, b) in [("1.10", "1.9"), ("3.8a", "3.8"), ("2.0", "1.99.9"), ("1.8.2", "1.8"), ("1.2.1", "1.2a")] {
            assert_eq!((compare(a, b), compare(b, a)), (Ordering::Greater, Ordering::Less), "{a} {b}");
        }
        assert_eq!(compare("1.0", "1.0"), Ordering::Equal);
        let all = ["1.9", "2.0-rc1", "2.0rc1", "1.10", "x"].map(String::from);
        assert_eq!(highest(all.into_iter()).unwrap(), "1.10");
    }

    #[test]
    fn finds_tags_in_urls() {
        let tag = |u: &str| GITHUB.captures(u).map(|c| c.get(2).or(c.get(3)).unwrap().as_str().to_string());
        assert_eq!(tag("https://github.com/a/b/releases/download/jq-1.8.2/jq-1.8.2.tar.gz").as_deref(), Some("jq-1.8.2"));
        assert_eq!(tag("https://github.com/a/b/archive/refs/tags/v1.0.tar.gz").as_deref(), Some("v1.0"));
        assert_eq!(tag("https://example.com/b-1.0.tar.gz"), None);
    }

    #[test]
    fn bumps_everything_that_names_the_version() {
        let text = std::fs::read_to_string("packages/htop/package.yaml")
            .unwrap()
            .replace("release: 1", "release: 4")
            .replace("GPL-2.0", "X-3.5.3");
        let m = Manifest::parse(&text).unwrap();
        let (url, sha) = (m.source.url.replace("3.5.3", "3.6.0"), "0".repeat(64));
        let out = bump(&text, &m, "3.6.0", &url, &sha).unwrap();
        assert!(out.contains("grep -F 3.6.0") && out.contains("license: X-3.5.3") && out.contains("release: 1\n"));
        assert_eq!(out.matches("3.5.3").count(), 1, "only the license");
        assert_eq!(out.matches("# Linked libraries").count(), 1);
        let number = bump(&text, &m, "3.10", &m.source.url.replace("3.5.3", "3.10"), &sha).unwrap();
        assert_eq!(Manifest::parse(&number).unwrap().version, "3.10");
        assert!(bump(&text, &m, "3.6.0", "https://example.com/other.tar.gz", &sha).is_err());
    }
}
