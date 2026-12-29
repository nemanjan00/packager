//! builders.yaml: how each distro builds packages, with inheritance, and the build matrix.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use serde_yaml_ng::{Mapping, Value};

use crate::manifest::{Capability, Manifest, Overrides, SubPackage};

pub const DEFAULT_BUILDERS: &str = include_str!("../builders.yaml");

/// One entry of builders.yaml after inheritance is applied.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Builder {
    #[allow(dead_code)] // resolved before this struct is filled
    pub inherit: Option<String>,
    pub image: String,
    pub suffix: String,
    pub releases: Vec<String>,
    pub arches: Vec<String>,
    pub format: String,
    pub license_dir: String,
    pub base: String,
    pub install: String,
    pub resolve: String,
    /// Only where recipes can be imported from.
    #[serde(default)]
    pub capabilities: String,
    pub env: String,
    pub scan: String,
    pub pack: String,
    pub download: String,
    pub test: String,
    pub index: String,
    pub rebuild: String,
    pub repo_path: String,
    pub sign: Vec<SignRule>,
    pub setup: String,
    pub setup_install: String,
    /// A dependency on the same version of a sibling package, and on a minimum version.
    pub exact: String,
    pub minimum: String,
    /// What a module directory for one Python version depends on; {v} is it, {next} the one after.
    pub python_abi: Vec<String>,
    pub label: String,
    /// Packages contain what they need, for recipes that ask for it.
    pub bundle: bool,
}

/// Signs the files matching `glob`, writing `to` next to each.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignRule {
    pub glob: String,
    pub mode: SignMode,
    pub to: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SignMode {
    Clearsign,
    Armor,
    Binary,
}

/// One cell of the matrix: distro, release and CPU architecture.
#[derive(Debug, Clone)]
pub struct Target {
    /// debian-13-amd64
    pub id: String,
    /// debian-13, or just the distro when it is rolling
    pub release: String,
    pub distro: String,
    /// Docker's name: amd64, arm64
    pub arch: String,
    pub image: String,
    pub suffix: String,
    /// Builders it inherits from, nearest first.
    pub parents: Vec<String>,
    pub builder: Arc<Builder>,
}

/// Docker's name for this machine's architecture.
pub fn native_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "arm" => "armv7",
        "x86" => "386",
        other => other,
    }
}

impl Target {
    /// Names that select this target.
    pub fn names(&self) -> [&str; 3] {
        [&self.id, &self.release, &self.distro]
    }

    /// Where its overrides come from, most specific first.
    pub fn scopes(&self) -> impl Iterator<Item = &str> {
        self.names().into_iter().chain(self.parents.iter().map(String::as_str))
    }

    /// Whether an `only:` list includes this target; an empty one includes all.
    pub fn is_in(&self, only: &[String]) -> bool {
        only.is_empty() || self.scopes().any(|s| only.iter().any(|o| o == s))
    }

    /// Whether recipes like this one are built here.
    pub fn takes(&self, m: &Manifest) -> bool {
        !self.builder.bundle || m.bundle.is_some()
    }

    /// The packages split off here. What contains everything is never split.
    pub fn subs<'m>(&self, m: &'m Manifest) -> impl Iterator<Item = &'m SubPackage> {
        m.packages.iter().filter(|p| !self.builder.bundle && self.is_in(&p.only))
    }

    pub fn lookup<'o>(&self, o: &'o Overrides, c: &Capability) -> Option<&'o str> {
        let key = c.to_string();
        self.scopes().find_map(|s| o.get(s)?.get(&key)).map(String::as_str)
    }

    /// The `uname -m` name, used in rpm and pacman repository paths.
    pub fn machine(&self) -> &str {
        match self.arch.as_str() {
            "amd64" => "x86_64",
            "arm64" => "aarch64",
            "armv7" => "armv7l",
            "386" => "i686",
            other => other,
        }
    }

    /// The Debian name, used in apt repositories.
    pub fn debian_arch(&self) -> &str {
        match self.arch.as_str() {
            "armv7" => "armhf",
            "386" => "i386",
            other => other,
        }
    }

    pub fn platform(&self) -> String {
        match self.arch.as_str() {
            "armv7" => "linux/arm/v7".into(),
            other => format!("linux/{other}"),
        }
    }

    pub fn is_32bit(&self) -> bool {
        matches!(self.arch.as_str(), "armv7" | "386")
    }

    /// Whether this machine needs QEMU for it.
    pub fn is_emulated(&self) -> bool {
        !matches!((native_arch(), self.arch.as_str()), (a, b) if a == b)
            && (native_arch(), self.arch.as_str()) != ("amd64", "386")
    }

    /// The package release for the n-th rebuild of the same manifest version.
    pub fn package_release(&self, release: u32, n: u32) -> String {
        if n == 0 {
            format!("{release}{}", self.suffix)
        } else if self.builder.rebuild.is_empty() {
            format!("{}{}", release + n, self.suffix)
        } else {
            format!("{release}{}{}", self.suffix, self.builder.rebuild.replace("{n}", &n.to_string()))
        }
    }
}

pub fn load_builders(text: &str) -> Result<Vec<Target>> {
    let raw: BTreeMap<String, Mapping> = serde_yaml_ng::from_str(text).context("builders")?;
    let token = regex::Regex::new(r"^[a-z0-9][a-z0-9.]*$")?;
    let mut targets = Vec::new();
    for name in raw.keys() {
        let (merged, parents) = inherit(&raw, name, &mut Vec::new()).with_context(|| format!("builders: {name}"))?;
        let b: Builder = serde_yaml_ng::from_value(Value::Mapping(merged)).with_context(|| format!("builders: {name}"))?;
        if b.image.is_empty() {
            continue; // abstract
        }
        for (field, v) in [
            ("format", &b.format),
            ("license_dir", &b.license_dir),
            ("base", &b.base),
            ("install", &b.install),
            ("resolve", &b.resolve),
            ("env", &b.env),
            ("scan", &b.scan),
            ("pack", &b.pack),
            ("download", &b.download),
            ("test", &b.test),
            ("index", &b.index),
            ("repo_path", &b.repo_path),
            ("setup", &b.setup),
            ("setup_install", &b.setup_install),
            ("exact", &b.exact),
            ("minimum", &b.minimum),
        ] {
            if v.is_empty() {
                bail!("builders: {name}: {field} is missing");
            }
        }
        if b.arches.is_empty() {
            bail!("builders: {name}: arches is missing");
        }
        let b = Arc::new(b);
        let releases = if b.releases.is_empty() { vec![String::new()] } else { b.releases.clone() };
        for r in &releases {
            let release = if r.is_empty() { name.clone() } else { format!("{name}-{r}") };
            for a in &b.arches {
                if !token.is_match(name) || !token.is_match(a) || !r.is_empty() && !token.is_match(r) {
                    bail!("builders: bad name in {name} {r} {a}");
                }
                targets.push(Target {
                    id: format!("{release}-{a}"),
                    release: release.clone(),
                    distro: name.clone(),
                    arch: a.clone(),
                    image: b.image.replace("{release}", r),
                    suffix: b.suffix.replace("{release}", r),
                    parents: parents.clone(),
                    builder: b.clone(),
                });
            }
        }
    }
    targets.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(targets)
}

/// Lays a builder's own fields over its parent's.
fn inherit(raw: &BTreeMap<String, Mapping>, name: &str, seen: &mut Vec<String>) -> Result<(Mapping, Vec<String>)> {
    if seen.iter().any(|s| s == name) {
        bail!("inheritance loop: {} -> {name}", seen.join(" -> "));
    }
    seen.push(name.into());
    let own = raw.get(name).ok_or_else(|| anyhow!("unknown builder {name:?}"))?;
    let Some(parent) = own.get("inherit") else {
        return Ok((own.clone(), Vec::new()));
    };
    let parent = parent.as_str().ok_or_else(|| anyhow!("inherit must be a name"))?;
    let (mut merged, mut parents) = inherit(raw, parent, seen)?;
    merged.extend(own.clone());
    parents.insert(0, parent.into());
    Ok((merged, parents))
}

/// Keeps the wanted architectures, then the targets matching any of the names.
/// Empty lists mean no restriction.
pub fn select(all: &[Target], names: &[String], arches: &[String]) -> Result<Vec<Target>> {
    if let Some(a) = arches.iter().find(|a| !all.iter().any(|t| t.arch == **a)) {
        bail!("no target has architecture {a:?}");
    }
    let of_arch: Vec<&Target> = all.iter().filter(|t| arches.is_empty() || arches.contains(&t.arch)).collect();
    if let Some(n) = names.iter().find(|n| !of_arch.iter().any(|t| t.names().contains(&n.as_str()))) {
        bail!("{n:?} matches no target; have {}", ids(all));
    }
    Ok(of_arch
        .into_iter()
        .filter(|t| names.is_empty() || names.iter().any(|n| t.names().contains(&n.as_str())))
        .cloned()
        .collect())
}

pub fn ids(ts: &[Target]) -> String {
    ts.iter().map(|t| t.id.as_str()).collect::<Vec<_>>().join(", ")
}

/// The target whose index explains the names in imported recipes.
pub fn importer(all: &[Target]) -> Result<&Target> {
    prefer_native(all.iter().filter(|t| !t.builder.capabilities.is_empty())).context("no builder can import recipes")
}

/// The target to use for work that does not depend on the CPU, avoiding emulation.
pub fn prefer_native<'a>(ts: impl IntoIterator<Item = &'a Target>) -> Option<&'a Target> {
    ts.into_iter().min_by_key(|t| t.arch != native_arch())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::parse_overrides;

    fn all() -> Vec<Target> {
        load_builders(DEFAULT_BUILDERS).unwrap()
    }

    fn names(s: &str) -> Vec<String> {
        s.split(',').filter(|s| !s.is_empty()).map(Into::into).collect()
    }

    #[test]
    fn ubuntu_inherits_debian_and_its_overrides() {
        let ts = select(&all(), &names("ubuntu-26.04"), &names("arm64")).unwrap();
        let u = &ts[0];
        assert_eq!((u.image.as_str(), u.suffix.as_str(), u.builder.format.as_str()), ("ubuntu:26.04", "~ubuntu26.04", "deb"));
        assert_eq!(u.parents, ["debian", "deb"]);
        let c = Capability::parse("cmd(bison)").unwrap();
        let o = parse_overrides("debian: {cmd(bison): bison}").unwrap();
        assert_eq!(u.lookup(&o, &c), Some("bison"));
        let o = parse_overrides("debian: {cmd(bison): bison}\nubuntu: {cmd(bison): other}").unwrap();
        assert_eq!(u.lookup(&o, &c), Some("other"));
    }

    #[test]
    fn selection() {
        for (n, a, want) in [
            ("debian-13", "amd64", "debian-13-amd64"),
            ("debian-13", "", "debian-13-386, debian-13-amd64, debian-13-arm64, debian-13-armv7"),
            ("arch,debian-12-arm64", "amd64,arm64", "arch-amd64, debian-12-arm64"),
        ] {
            assert_eq!(ids(&select(&all(), &names(n), &names(a)).unwrap()), want);
        }
        for (n, a) in [("gentoo", ""), ("arch", "arm64"), ("", "vax")] {
            assert!(select(&all(), &names(n), &names(a)).is_err(), "{n} {a}");
        }
    }

    #[test]
    fn bad_builders_are_rejected() {
        for y in ["a: {inherit: b}\nb: {inherit: a}", "a: {inherit: nope}", "a: {imagee: x}", "a: {image: x, arches: [amd64]}"] {
            assert!(load_builders(y).is_err(), "{y}");
        }
    }

    #[test]
    fn rebuild_numbers() {
        let ts = all();
        let rel = |id: &str, r, n| ts.iter().find(|t| t.id == id).unwrap().package_release(r, n);
        assert_eq!(rel("debian-13-amd64", 1, 0), "1~deb13");
        assert_eq!(rel("debian-13-amd64", 1, 2), "1~deb13+b2");
        assert_eq!(rel("fedora-45-amd64", 1, 2), "1.fc45.2");
        assert_eq!(rel("arch-amd64", 1, 2), "3");
    }
}
