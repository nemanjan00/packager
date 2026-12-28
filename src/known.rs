//! What each distro calls the same thing, learned from builds and lookups. This is a
//! reference for people and the agent. Builds never trust it: names change over time, so
//! they always ask the distro's own index.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::target::Target;
use crate::util::{lock, write_file};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Entry {
    /// Every package that provides it, best known first.
    packages: Vec<String>,
    /// A build that passed used the first one.
    proven: bool,
    seen: DateTime<Utc>,
}

/// Capability -> distro release -> packages.
type Table = BTreeMap<String, BTreeMap<String, Entry>>;

pub struct Known {
    file: PathBuf,
    table: Mutex<Table>,
}

impl Known {
    pub fn open(file: PathBuf) -> Result<Self> {
        let table = match file.exists() {
            true => serde_json::from_slice(&std::fs::read(&file)?).with_context(|| file.display().to_string())?,
            false => Table::new(),
        };
        Ok(Self { file, table: Mutex::new(table) })
    }

    /// Records what a passed build used.
    pub fn proven<'a>(&self, release: &str, names: impl IntoIterator<Item = (&'a String, &'a String)>, when: DateTime<Utc>) {
        self.update(|t| {
            // Alternatives are keyed "a|b"; which of them matched is not known any more.
            for (capability, package) in names.into_iter().filter(|(c, _)| !c.contains('|')) {
                let e = t.entry(capability.clone()).or_default().entry(release.into()).or_default();
                if e.proven && e.seen > when {
                    continue;
                }
                e.packages.retain(|p| p != package);
                e.packages.insert(0, package.clone());
                e.proven = true;
                e.seen = when;
            }
        });
    }

    /// Records the full answer of a lookup, keeping a proven choice first.
    pub fn looked_up(&self, release: &str, capability: &str, packages: &[String]) {
        self.update(|t| {
            let e = t.entry(capability.into()).or_default().entry(release.into()).or_default();
            let chosen = e.packages.first().filter(|p| e.proven && packages.contains(p)).cloned();
            e.proven = chosen.is_some();
            e.packages = chosen.iter().chain(packages.iter().filter(|p| Some(*p) != chosen.as_ref())).cloned().collect();
            e.seen = Utc::now();
        });
    }

    fn update(&self, f: impl FnOnce(&mut Table)) {
        let mut t = lock(&self.table);
        f(&mut t);
        let saved = serde_json::to_vec_pretty(&*t).map_err(Into::into).and_then(|b| write_file(&self.file, &b, 0o644));
        if let Err(e) = saved {
            eprintln!("known packages: {e:#}");
        }
    }

    /// Rows for the UI: per distro, each package name with the releases that use it.
    pub fn rows(&self, targets: &[Target]) -> Value {
        let table = lock(&self.table);
        let rows = table.iter().map(|(capability, releases)| {
            let mut distros: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
            for t in targets.iter().filter(first_of_release(targets)) {
                let Some(e) = releases.get(&t.release) else { continue };
                let names = distros.entry(&t.distro).or_default();
                let package = e.packages.first().cloned().unwrap_or_default();
                match names.iter_mut().find(|n| n["package"] == package.as_str() && n["proven"] == e.proven) {
                    Some(n) => n["releases"].as_array_mut().into_iter().for_each(|r| r.push(json!(t.release))),
                    None => names.push(
                        json!({"package": package, "proven": e.proven, "releases": [t.release], "others": e.packages.get(1..)}),
                    ),
                }
            }
            json!({"capability": capability, "distros": distros})
        });
        rows.collect()
    }

    /// Entries whose capability or any package name contains the text, for the agent.
    pub fn search(&self, text: &str) -> String {
        let text = text.trim().to_lowercase();
        let hit = |s: &String| s.to_lowercase().contains(&text);
        let table = lock(&self.table);
        let lines: Vec<String> = table
            .iter()
            .filter(|(c, r)| hit(c) || r.values().flat_map(|e| &e.packages).any(hit))
            .take(40)
            .map(|(c, releases)| {
                let names = releases.iter().map(|(r, e)| {
                    let note = if e.proven { "" } else { " (not proven)" };
                    format!("  {r}: {}{note}", if e.packages.is_empty() { "nothing".into() } else { e.packages.join(", ") })
                });
                format!("{c}\n{}", names.collect::<Vec<_>>().join("\n"))
            })
            .collect();
        if lines.is_empty() { "nothing known yet; use find_package".into() } else { lines.join("\n") }
    }
}

/// Keeps one target per release: package names do not depend on the architecture.
fn first_of_release(targets: &[Target]) -> impl Fn(&&Target) -> bool {
    let mut seen = BTreeSet::new();
    let first: BTreeSet<String> = targets.iter().filter(|t| seen.insert(&t.release)).map(|t| t.id.clone()).collect();
    move |t| first.contains(&t.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::{DEFAULT_BUILDERS, load_builders};

    #[test]
    fn learns_and_prefers_what_was_proven() {
        let file = std::env::temp_dir().join(format!("packager-known-{}.json", crate::util::random_id(6)));
        let k = Known::open(file.clone()).unwrap();
        let bison = ("cmd(bison)".to_string(), "bison".to_string());
        let both = ["bison++".to_string(), "bison".to_string()];
        k.looked_up("debian-13", "cmd(bison)", &both);
        assert!(k.search("BISON").contains("bison++, bison (not proven)"));
        k.proven("debian-13", [(&bison.0, &bison.1)], Utc::now());
        k.looked_up("debian-13", "cmd(bison)", &both);
        assert!(k.search("bison").contains("debian-13: bison, bison++") && !k.search("bison").contains("not proven"));
        // The distro dropped the proven package, so the entry is only a lookup again.
        k.looked_up("debian-13", "cmd(bison)", &both[..1]);
        assert!(k.search("bison").contains("bison++ (not proven)"));

        k.proven("debian-12", [(&bison.0, &bison.1)], Utc::now());
        k.proven("ubuntu-24.04", [(&bison.0, &bison.1)], Utc::now());
        k.proven("ubuntu-26.04", [(&bison.0, &bison.1)], Utc::now());
        let rows = Known::open(file.clone()).unwrap().rows(&load_builders(DEFAULT_BUILDERS).unwrap());
        assert_eq!(rows[0]["distros"]["ubuntu"][0]["releases"], json!(["ubuntu-24.04", "ubuntu-26.04"]));
        assert_eq!(rows[0]["distros"]["debian"].as_array().unwrap().len(), 2);
        assert!(k.search("zzz").contains("nothing known"));
        std::fs::remove_file(file).unwrap();
    }
}
