//! Finds features that some targets have and others silently lost.

use std::collections::{BTreeMap, BTreeSet};

use crate::job::BuildResult;
use crate::manifest::CompareRules;

pub fn differences(rules: &CompareRules, results: &[&BuildResult]) -> Vec<String> {
    let mut libs: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    let mut files: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    let ignore: Vec<glob::Pattern> = rules.ignore_files.iter().filter_map(|g| glob::Pattern::new(g).ok()).collect();
    for r in results {
        for so in r.needed.values().flatten().filter(|so| !so.starts_with("ld-linux")) {
            let lib = so.split(".so").next().unwrap_or(so);
            let group = rules.equivalent_libs.iter().find(|g| g.iter().any(|l| l == lib));
            libs.entry(group.map_or_else(|| lib.into(), |g| g.join("|"))).or_default().insert(&r.target);
        }
        for f in r.files.iter().filter(|f| !ignore.iter().any(|g| g.matches(f))) {
            files.entry(f.trim_end_matches(".gz").into()).or_default().insert(&r.target);
        }
    }
    let missing = |kind: &str, have: BTreeMap<String, BTreeSet<&str>>| -> Vec<String> {
        have.into_iter()
            .filter_map(|(item, on)| {
                let not: Vec<&str> = results.iter().map(|r| r.target.as_str()).filter(|t| !on.contains(t)).collect();
                let on: Vec<&str> = on.into_iter().collect();
                (!not.is_empty()).then(|| format!("{kind} {item}: on {}, missing on {}", on.join(", "), not.join(", ")))
            })
            .collect()
    };
    let mut out = missing("library", libs);
    out.extend(missing("file", files));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(target: &str, libs: &[&str]) -> BuildResult {
        BuildResult {
            target: target.into(),
            files: vec!["/usr/bin/x".into()],
            needed: [("/usr/bin/x".to_string(), libs.iter().map(|s| s.to_string()).collect())].into(),
            ..Default::default()
        }
    }

    #[test]
    fn finds_a_dropped_feature() {
        let rules = CompareRules { equivalent_libs: vec![vec!["libtinfo".into(), "libncursesw".into()]], ignore_files: vec![] };
        let (a, b) = (result("a", &["libtinfo.so.6", "libssl.so.3"]), result("b", &["libncursesw.so.6"]));
        assert_eq!(differences(&rules, &[&a, &b]), ["library libssl: on a, missing on b"]);
        assert!(differences(&rules, &[&a, &a]).is_empty());
    }
}
