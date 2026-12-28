//! Looks at what a build installed: what each file needs, what it offers to others, and
//! which package it belongs to.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use regex::Regex;
use walkdir::WalkDir;

use crate::manifest::{Capability, Manifest, SubPackage};
use crate::target::Target;
use crate::util::push_new;

#[derive(Debug, Clone, Default)]
pub struct Entry {
    /// Where it is installed.
    pub path: String,
    pub link: Option<String>,
    /// Sonames an ELF file links, and its own.
    pub needed: Vec<String>,
    pub soname: Option<String>,
    /// Command from the #! line.
    pub interpreter: Option<String>,
    pub perl_modules: Vec<String>,
    /// Requires of a pkg-config file.
    pub pkgconfig: Vec<String>,
}

macro_rules! re {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).expect("valid regex"));
    };
}
re!(PYTHON_DIR, r"^/usr/lib(?:64)?/python3(?:\.[0-9]+)?/(?:site|dist)-packages/");
re!(PYTHON_VERSION, r"^/usr/lib(?:64)?/python3\.([0-9]+)/");
re!(LIBDIR, r"^/usr/(lib64|lib/[a-z0-9_]+-linux-gnu[a-z0-9]*|lib)/");
re!(DIST_INFO, r"^\$PYTHON/([A-Za-z0-9._]+)-[^/]*\.(?:dist|egg)-info/(?:METADATA|PKG-INFO)$");
re!(PERL_MODULE, r"/perl[-0-9.a-z]*/(?:[a-z_]+_perl/|[0-9.]+/|x86_64-[^/]*/)*([A-Z][A-Za-z0-9_/]*)\.pm$");
re!(PERL_USE, r"(?m)^(?:use|require)[ \t]+([A-Z][A-Za-z0-9_]*(?:::[A-Za-z0-9_]+)*)[ \t;(]");
re!(SHLIB, r"^(.+?)(?:\.so\.([0-9][A-Za-z0-9.]*)|-([0-9][A-Za-z0-9.]*)\.so)$");

/// The path with the parts that differ between distros replaced by names.
pub fn normal(path: &str) -> String {
    let p = PYTHON_DIR.replace(path, "$$PYTHON/");
    LIBDIR.replace(&p, "$$LIBDIR/").into_owned()
}

/// Reads the staged tree, except the .licenses and .docs directories the build leaves there.
pub fn read(root: &Path) -> Result<Vec<Entry>> {
    let mut out = Vec::new();
    for e in WalkDir::new(root).sort_by_file_name() {
        let e = e?;
        if e.file_type().is_dir() {
            continue;
        }
        let path = format!("/{}", e.path().strip_prefix(root)?.to_str().context("file name is not UTF-8")?);
        if path.starts_with("/.") {
            continue;
        }
        if path.contains(|c: char| c.is_control() || "\"'\\".contains(c)) {
            bail!("{path:?}: unsupported characters in a file name");
        }
        if !path.starts_with("/usr/") && !path.starts_with("/etc/") {
            bail!("{path}: installed outside /usr and /etc");
        }
        let mut entry = Entry { path, ..Default::default() };
        if e.file_type().is_symlink() {
            entry.link = Some(std::fs::read_link(e.path())?.to_str().context("link target is not UTF-8")?.into());
        } else if e.file_type().is_file() {
            let data = std::fs::read(e.path())?;
            describe(&mut entry, &data).with_context(|| entry.path.clone())?;
        } else {
            bail!("{}: unsupported file type", entry.path);
        }
        out.push(entry);
    }
    if out.is_empty() {
        bail!("the build installed no files");
    }
    Ok(out)
}

fn describe(e: &mut Entry, data: &[u8]) -> Result<()> {
    if data.starts_with(b"\x7fELF") {
        (e.needed, e.soname) = match data.get(4) {
            Some(1) => elf::<object::elf::FileHeader32<object::Endianness>>(data)?,
            _ => elf::<object::elf::FileHeader64<object::Endianness>>(data)?,
        };
        return Ok(());
    }
    if e.path.ends_with(".pc") {
        e.pkgconfig = pkgconfig_requires(&String::from_utf8_lossy(data));
    }
    // Examples in the documentation are not run by the package.
    if e.path.starts_with("/usr/share/doc/") {
        return Ok(());
    }
    if data.starts_with(b"#!") {
        let line = data.split(|b| *b == b'\n').next().unwrap_or_default();
        e.interpreter = interpreter(&String::from_utf8_lossy(line));
    }
    if e.path.ends_with(".pm") || e.interpreter.as_deref() == Some("perl") {
        let text = String::from_utf8_lossy(data);
        let code = text.split("\n__END__").next().unwrap_or_default();
        for m in PERL_USE.captures_iter(code) {
            push_new(&mut e.perl_modules, m[1].into());
        }
    }
    Ok(())
}

fn elf<H: object::read::elf::FileHeader<Endian = object::Endianness>>(data: &[u8]) -> Result<(Vec<String>, Option<String>)> {
    use object::elf::{DT_NEEDED, DT_SONAME, ET_DYN, ET_EXEC};
    use object::read::elf::Dyn;
    let header = H::parse(data)?;
    let endian = header.endian()?;
    if ![ET_EXEC, ET_DYN].contains(&header.e_type(endian)) {
        return Ok((vec![], None));
    }
    let sections = header.sections(endian, data)?;
    let Some((dynamic, link)) = sections.dynamic(endian, data)? else { return Ok((vec![], None)) };
    let strings = sections.strings(endian, data, link)?;
    let (mut needed, mut soname) = (Vec::new(), None);
    for d in dynamic {
        let tag = d.tag(endian);
        if tag == DT_NEEDED || tag == DT_SONAME {
            let s = std::str::from_utf8(d.string(endian, strings)?)?.to_string();
            if tag == DT_NEEDED { push_new(&mut needed, s) } else { soname = Some(s) }
        }
    }
    needed.sort();
    Ok((needed, soname))
}

/// The command a #! line runs, if it is one from the system's own directories.
fn interpreter(line: &str) -> Option<String> {
    let mut words = line.strip_prefix("#!")?.split_whitespace();
    let (dir, mut name) = words.next()?.rsplit_once('/')?;
    if name == "env" {
        name = words.find(|w| !w.starts_with('-') && !w.contains('='))?;
        name = name.rsplit('/').next()?;
    } else if !["/bin", "/usr/bin", "/sbin", "/usr/sbin"].contains(&dir) {
        return None;
    }
    Some(name.into())
}

fn pkgconfig_requires(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for l in text.lines() {
        let Some(list) = l.strip_prefix("Requires:").or_else(|| l.strip_prefix("Requires.private:")) else { continue };
        let words = list.replace(',', " ");
        let mut words = words.split_whitespace();
        while let Some(w) = words.next() {
            if w.starts_with(['<', '>', '=', '!']) {
                words.next(); // the version
            } else if !w.contains('$') {
                push_new(&mut out, w.into());
            }
        }
    }
    out
}

/// Capabilities other packages can find in these files.
pub fn provides<'e>(entries: impl IntoIterator<Item = &'e Entry>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut add = |kind: &str, name: &str| {
        let c = format!("{kind}({name})");
        if Capability::parse(&c).is_ok() {
            out.insert(c);
        }
    };
    for e in entries {
        let n = normal(&e.path);
        let file = n.rsplit('/').next().unwrap_or_default();
        if n == format!("/usr/bin/{file}") || n == format!("/usr/sbin/{file}") {
            add("cmd", file);
        }
        if let Some(pc) = file.strip_suffix(".pc").filter(|_| n.contains("/pkgconfig/")) {
            add("pkgconfig", pc);
        }
        if let Some(h) = n.strip_prefix("/usr/include/") {
            add("header", h);
        }
        if let Some(s) = e.soname.as_deref().filter(|_| n == format!("$LIBDIR/{file}")) {
            add("soname", s);
        }
        if let Some(m) = DIST_INFO.captures(&n) {
            add("python", &python_name(&m[1]));
        }
        if let Some(m) = PERL_MODULE.captures(&e.path) {
            add("perl", &m[1].replace('/', "::"));
        }
    }
    out
}

/// PEP 503: case does not matter, and neither does which separator is used.
pub fn python_name(s: &str) -> String {
    s.split(['-', '_', '.']).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-").to_lowercase()
}

/// The minor version of Python whose directory these files are in, if there is one.
pub fn python_minor(entries: &[Entry]) -> Option<u32> {
    entries.iter().find_map(|e| PYTHON_VERSION.captures(&e.path)?[1].parse().ok())
}

/// Lines for Debian's shlibs file: how packages that link these libraries depend on them.
pub fn shlibs(entries: &[Entry], dependency: &str) -> String {
    let public = entries.iter().filter(|e| normal(&e.path).strip_prefix("$LIBDIR/").is_some_and(|f| !f.contains('/')));
    let lines: BTreeSet<String> = public
        .filter_map(|e| {
            let m = SHLIB.captures(e.soname.as_deref()?)?;
            Some(format!("{} {} {dependency}\n", &m[1], m.get(2).or(m.get(3))?.as_str()))
        })
        .collect();
    lines.into_iter().collect()
}

/// The files of one package.
#[derive(Debug)]
pub struct Part<'m> {
    /// Its name on this distro.
    pub name: String,
    pub sub: Option<&'m SubPackage>,
    pub entries: Vec<Entry>,
    /// Names of the recipe's other packages.
    pub siblings: Vec<String>,
}

impl Part<'_> {
    pub fn is_main(&self) -> bool {
        self.sub.is_none()
    }

    pub fn has(&self, path: &str) -> bool {
        self.entries.iter().any(|e| e.path == path)
    }
}

/// Divides files between the packages of a recipe, the main one first. A file goes to the
/// first package with a matching pattern, and else to the main one.
pub fn split<'m>(m: &'m Manifest, t: &Target, entries: Vec<Entry>) -> Result<Vec<Part<'m>>> {
    let mut parts = vec![Part { name: m.name.clone(), sub: None, entries: vec![], siblings: vec![] }];
    for p in m.packages.iter().filter(|p| t.is_in(&p.only)) {
        let name = t.scopes().find_map(|s| p.names.get(s)).unwrap_or(&p.name).clone();
        if parts.iter().any(|q| q.name == name) {
            bail!("two packages are called {name} on {}", t.release);
        }
        parts.push(Part { name, sub: Some(p), entries: vec![], siblings: vec![] });
    }
    for e in entries {
        let n = normal(&e.path);
        let mut wanted =
            |p: &Part| p.sub.is_some_and(|s| s.files.iter().any(|f| glob::Pattern::new(f).is_ok_and(|g| g.matches(&n))));
        let at = parts.iter().position(&mut wanted).unwrap_or(0);
        parts[at].entries.push(e);
    }
    if let Some(p) = parts.iter().find(|p| p.entries.is_empty()) {
        bail!("no file belongs to the package {}", p.name);
    }
    let names: Vec<String> = parts.iter().map(|p| p.name.clone()).collect();
    for p in &mut parts {
        p.siblings = names.iter().filter(|n| **n != p.name).cloned().collect();
    }
    Ok(parts)
}

/// The path a symbolic link leads to, without following further links.
pub fn link_target(e: &Entry) -> Option<String> {
    let link = e.link.as_deref()?;
    let mut parts: Vec<&str> = if link.starts_with('/') { vec![] } else { e.path.split('/').skip(1).collect() };
    parts.pop();
    for c in link.split('/').filter(|c| !c.is_empty() && *c != ".") {
        if c == ".." {
            parts.pop();
        } else {
            parts.push(c);
        }
    }
    Some(format!("/{}", parts.join("/")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::{DEFAULT_BUILDERS, load_builders};

    fn entry(path: &str) -> Entry {
        Entry { path: path.into(), ..Default::default() }
    }

    #[test]
    fn paths() {
        assert_eq!(normal("/usr/lib/arm-linux-gnueabihf/libx.so.1"), "$LIBDIR/libx.so.1");
        assert_eq!(normal("/usr/lib64/python3.14/site-packages/x.py"), "$PYTHON/x.py");
        assert_eq!(normal("/usr/lib/python3/dist-packages/x.py"), "$PYTHON/x.py");
        let link = |l: &str| link_target(&Entry { link: Some(l.into()), ..entry("/usr/lib/a/libx.so") }).unwrap();
        assert_eq!(
            (link("libx.so.1").as_str(), link("../b/y").as_str(), link("/etc/x").as_str()),
            ("/usr/lib/a/libx.so.1", "/usr/lib/b/y", "/etc/x")
        );
    }

    #[test]
    fn script_headers() {
        for (line, want) in [
            ("#!/usr/bin/env python3", Some("python3")),
            ("#! /usr/bin/env -S LANG=C perl -w", Some("perl")),
            ("#!/bin/bash -e", Some("bash")),
            ("#!/usr/libexec/app/run", None),
            ("#!", None),
        ] {
            assert_eq!(interpreter(line).as_deref(), want, "{line}");
        }
        let mut e = entry("/usr/bin/x");
        describe(
            &mut e,
            b"#!/usr/bin/perl\nuse strict;\nuse JSON::XS;\nrequire Foo;\n  use Optional;\nuse 5.010;\n__END__\nuse Not::Me;\n",
        )
        .unwrap();
        assert_eq!(e.perl_modules, ["JSON::XS", "Foo"]);
    }

    #[test]
    fn what_files_offer() {
        let lib = Entry { soname: Some("libx.so.1".into()), ..entry("/usr/lib/x86_64-linux-gnu/libx.so.1.2") };
        let files = [
            lib.clone(),
            entry("/usr/bin/x"),
            entry("/usr/share/pkgconfig/x.pc"),
            entry("/usr/include/x/y.h"),
            entry("/usr/lib/python3.13/site-packages/Ruamel_yaml-1.0.dist-info/METADATA"),
            entry("/usr/share/perl5/vendor_perl/JSON/XS.pm"),
        ];
        let got: Vec<String> = provides(&files).into_iter().collect();
        assert_eq!(
            got,
            ["cmd(x)", "header(x/y.h)", "perl(JSON::XS)", "pkgconfig(x)", "python(ruamel-yaml)", "soname(libx.so.1)"]
        );
        assert_eq!(shlibs(&files, "libx1 (>= 1.2)"), "libx 1 libx1 (>= 1.2)\n");
        assert_eq!(python_minor(&files), Some(13));
        assert_eq!(pkgconfig_requires("Requires: a >= 1.0, b\nRequires.private: c d = 2\nLibs: -lx\n"), ["a", "b", "c", "d"]);
    }

    #[test]
    fn splitting() {
        let base = std::fs::read_to_string("packages/tmux/package.yaml").unwrap();
        let m = Manifest::parse(&format!("{base}\npackages:\n  - {{name: libx, summary: s, files: ['$LIBDIR/libx.so.*'], names: {{debian: libx1}}}}\n  - {{name: libx-devel, summary: s, files: [/usr/include/*, '$LIBDIR/*.so'], only: [fedora]}}\n")).unwrap();
        let all = load_builders(DEFAULT_BUILDERS).unwrap();
        let on = |id: &str| {
            let files = ["/usr/bin/x", "/usr/lib/libx.so.1", "/usr/lib/libx.so", "/usr/include/a/x.h"].map(entry).to_vec();
            let parts = split(&m, all.iter().find(|t| t.id == id).unwrap(), files).unwrap();
            parts.iter().map(|p| (p.name.clone(), p.entries.len())).collect::<Vec<_>>()
        };
        assert_eq!(on("ubuntu-24.04-amd64"), [("tmux".to_string(), 3), ("libx1".to_string(), 1)]);
        assert_eq!(on("fedora-45-amd64"), [("tmux".to_string(), 1), ("libx".to_string(), 1), ("libx-devel".to_string(), 2)]);
    }
}
