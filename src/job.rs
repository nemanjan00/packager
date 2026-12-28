//! Builds one package for one target.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use object::Object;
use regex::Regex;
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::docker::{Docker, Run};
use crate::manifest::{BuildSteps, Capability, Files, Manifest, Overrides, PACKAGE, RuntimeDep};
use crate::sign::Signer;
use crate::target::Target;
use crate::util::{push_new, shell_quote, write_file};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BuildResult {
    pub target: String,
    /// Package file, relative to the build directory.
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
}

pub struct Job {
    pub manifest: Arc<Manifest>,
    pub overrides: Arc<Overrides>,
    pub files: Arc<Files>,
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

static LIBDIR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^/usr/(lib64|lib/[a-z0-9_]+-linux-gnu[a-z0-9]*|lib)/").expect("valid regex"));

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
        let mut wants: Vec<Vec<String>> = m.build_requires.iter().map(|c| vec![c.clone()]).collect();
        wants.extend(m.runtime.all().map(|d| d.needs.clone()));
        let names = self.resolve(&base, &wants).await?;
        let build_deps: BTreeMap<String, String> = m.build_requires.iter().map(|c| (c.clone(), names[c].clone())).collect();

        self.stage("install");
        let mut packages: Vec<&str> = build_deps.values().map(String::as_str).collect();
        packages.sort();
        packages.dedup();
        let image = if packages.is_empty() {
            base.clone()
        } else {
            let install = t.builder.install.trim();
            self.docker.image(t, &format!("FROM {base}\nRUN set -- {} && {install}\n", packages.join(" "))).await?
        };
        self.verify(&image).await?;

        self.stage("build");
        self.compile(&image).await?;
        let mut res = self.inspect()?;
        res.build_deps = build_deps;
        res.names = names.clone();

        self.stage("scan");
        if !res.needed.is_empty() {
            let out = self
                .docker
                .run(
                    t,
                    Run {
                        image: &image,
                        script: &t.builder.scan,
                        opts: vec!["--network".into(), "none".into()],
                        copy_in: vec![(self.stage_dir(), "/stage".into())],
                        args: res.needed.keys().map(|p| format!("/stage{p}")).collect(),
                        ..Default::default()
                    },
                )
                .await?;
            res.requires = out.lines().map(str::trim).filter(|l| !l.is_empty()).map(Into::into).collect();
            if res.requires.is_empty() {
                bail!("dynamic ELF files, but no runtime dependencies found");
            }
        }

        self.stage("pack");
        for d in &m.runtime.requires {
            push_new(&mut res.requires, names[&d.needs.join("|")].clone());
        }
        let recommends = relations(&m.runtime.recommends, &names);
        let suggests = relations(&m.runtime.suggests, &names);
        res.package = self.pack(&base, &res.requires, &recommends, &suggests).await?;
        res.recommends = recommends.into_iter().map(|(n, _)| n).collect();
        res.suggests = suggests.into_iter().map(|(n, _)| n).collect();

        self.stage("test");
        self.test(&clean, &self.dir.join(&res.package)).await?;
        Ok(res)
    }

    /// Finds a package for each want: a list of alternatives, keyed by joining them with "|".
    async fn resolve(&self, base: &str, wants: &[Vec<String>]) -> Result<BTreeMap<String, String>> {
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
            found.extend(find_packages(&self.docker, &self.target, base, ask).await?);
        }
        pick(wants, &found)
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
            "mkdir /tmp/build /tmp/stage && cd /tmp/build && tar xf /source --strip-components=1\nexport HOME=/tmp DESTDIR=/tmp/stage FILES=/files\n",
        );
        for p in m.patches.iter().filter(|p| t.is_in(&p.only)) {
            script += &format!("echo {0}\npatch -p1 --no-backup-if-mismatch < /files/{0}\n", p.file);
        }
        script += "set +u\n";
        script += &self.target.builder.env;
        script += "\nset -u\n";
        let mut args = Vec::new();
        match &m.build {
            BuildSteps::Autotools { configure } => {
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
        script += "mkdir -p /tmp/stage/.licenses /tmp/stage/.docs\n";
        for (files, dir) in [(&m.license_files, ".licenses"), (&m.docs, ".docs")] {
            for f in files {
                script += &format!("cp -- {} /tmp/stage/{dir}/\n", shell_quote(f));
            }
        }
        script += r#"find /tmp/stage -type f -exec sh -c 'for f; do if file -b "$f" | grep -q "^ELF.*\(executable\|shared object\)"; then strip --strip-unneeded "$f"; fi; done' sh {} +"#;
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
        self.docker
            .run(
                &self.target,
                Run {
                    image,
                    script: &script,
                    opts,
                    copy_in: vec![(self.source.clone(), "/source".into()), (files, "/files".into())],
                    copy_out: vec![("/tmp/stage".into(), stage)],
                    args,
                },
            )
            .await
            .map(drop)
    }

    fn release(&self) -> String {
        self.target.package_release(self.manifest.release, self.rebuild)
    }

    /// Checks the staged tree, records files and linked libraries, and moves licenses and
    /// docs to where this distro keeps them.
    fn inspect(&self) -> Result<BuildResult> {
        let root = self.stage_dir();
        let mut res = BuildResult { target: self.target.id.clone(), ..Default::default() };
        for e in WalkDir::new(&root).sort_by_file_name() {
            let e = e?;
            if e.file_type().is_dir() {
                continue;
            }
            let dest = format!("/{}", e.path().strip_prefix(&root)?.to_str().context("file name is not UTF-8")?);
            if dest.starts_with("/.licenses/") || dest.starts_with("/.docs/") {
                continue;
            }
            if dest.contains(|c: char| c.is_control() || c == '"' || c == '\\') {
                bail!("{dest:?}: unsupported characters in a file name");
            }
            if !dest.starts_with("/usr/") && !dest.starts_with("/etc/") {
                bail!("{dest}: installed outside /usr and /etc");
            }
            if e.file_type().is_file() {
                if std::fs::metadata(e.path())?.permissions().mode() & 0o6000 != 0 {
                    bail!("{dest}: setuid and setgid files are not supported yet");
                }
                let libs = needed(e.path()).with_context(|| dest.clone())?;
                if !libs.is_empty() {
                    res.needed.insert(dest.clone(), libs);
                }
            } else if !e.file_type().is_symlink() {
                bail!("{dest}: unsupported file type");
            }
            // Meant to differ between distros, so not a sign of a lost feature.
            if self.manifest.files.iter().any(|f| f.to == dest && !f.only.is_empty()) {
                continue;
            }
            res.files.push(LIBDIR.replace(&dest, "$$LIBDIR/").into_owned());
        }
        if WalkDir::new(&root).into_iter().flatten().all(|e| e.file_type().is_dir()) {
            bail!("the build installed no files");
        }
        for (from, dir) in [(".licenses", self.target.builder.license_dir.as_str()), (".docs", "/usr/share/doc")] {
            let from = root.join(from);
            let to = root.join(dir.trim_start_matches('/')).join(&self.manifest.name);
            for f in std::fs::read_dir(&from)? {
                let f = f?;
                std::fs::create_dir_all(&to)?;
                std::fs::set_permissions(f.path(), std::fs::Permissions::from_mode(0o644))?;
                std::fs::rename(f.path(), to.join(f.file_name()))?;
            }
            std::fs::remove_dir(&from)?;
        }
        Ok(res)
    }

    async fn pack(
        &self,
        base: &str,
        requires: &[String],
        recommends: &[(String, String)],
        suggests: &[(String, String)],
    ) -> Result<String> {
        let (m, t) = (&self.manifest, &self.target);
        let meta = self.dir.join("stage").join(format!("{}.meta", t.id));
        let lines = |v: &[(String, String)]| v.iter().map(|(n, why)| format!("{n}\t{why}\n")).collect::<String>();
        let requires: String = requires.iter().map(|r| format!("{r}\t\n")).collect();
        for (file, text) in [("requires", requires), ("recommends", lines(recommends)), ("suggests", lines(suggests))] {
            write_file(&meta.join(file), text.as_bytes(), 0o644)?;
        }
        let out = self.dir.join("dist").join(&t.id);
        if out.exists() {
            std::fs::remove_dir_all(&out)?;
        }
        std::fs::create_dir_all(out.parent().context("dist has a parent")?)?;
        let mut opts: Vec<String> = vec!["--network".into(), "none".into()];
        for (k, v) in [
            ("NAME", m.name.as_str()),
            ("VERSION", &m.version),
            ("RELEASE", &self.release()),
            ("SUMMARY", &m.summary),
            ("DESCRIPTION", m.description.trim()),
            ("SECTION", &m.section),
            ("HOMEPAGE", &m.homepage),
            ("LICENSE", &m.license),
            ("MAINTAINER", &m.maintainer),
            ("MACHINE", t.machine()),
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
                    copy_in: vec![(self.stage_dir(), "/stage".into()), (meta, "/meta".into())],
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
        Ok(file.strip_prefix(&self.dir)?.to_str().context("package name is not UTF-8")?.into())
    }

    /// Installs a package into the clean image and runs the manifest's tests.
    pub async fn test(&self, clean: &str, file: &Path) -> Result<()> {
        let name = file.file_name().and_then(|n| n.to_str()).context("package file name")?;
        let inside = format!("/tmp/{name}");
        let mut script = format!("{}\nexport LC_ALL=C.UTF-8\n", self.target.builder.test);
        // Each test gets its own shell, so exit codes and options stay separate.
        for t in &self.manifest.test {
            script += &format!("echo {}\nbash -euo pipefail -c {}\n", shell_quote(&format!("+ {t}")), shell_quote(t));
        }
        self.docker
            .run(
                &self.target,
                Run {
                    image: clean,
                    script: &script,
                    copy_in: vec![(file.into(), inside.clone())],
                    args: vec![inside],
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

/// The sonames an ELF program or library links; empty for any other file.
fn needed(path: &Path) -> Result<Vec<String>> {
    let data = std::fs::read(path)?;
    if !data.starts_with(b"\x7fELF") {
        return Ok(Vec::new());
    }
    let file = object::File::parse(&*data)?;
    if !matches!(file.kind(), object::ObjectKind::Executable | object::ObjectKind::Dynamic) {
        return Ok(Vec::new());
    }
    let mut libs = Vec::new();
    for l in elf_needed(&data)? {
        push_new(&mut libs, l);
    }
    libs.sort();
    Ok(libs)
}

fn elf_needed(data: &[u8]) -> Result<Vec<String>> {
    use object::elf::{DT_NEEDED, FileHeader64};
    use object::read::elf::{Dyn, FileHeader};
    let header = FileHeader64::<object::Endianness>::parse(data).context("only 64-bit ELF files are supported")?;
    let endian = header.endian()?;
    let sections = header.sections(endian, data)?;
    let Some((dynamic, link)) = sections.dynamic(endian, data)? else { return Ok(Vec::new()) };
    let strings = sections.strings(endian, data, link)?;
    dynamic
        .iter()
        .filter(|d| d.tag(endian) == DT_NEEDED)
        .map(|d| {
            let s = d.string(endian, strings)?;
            Ok(std::str::from_utf8(s)?.to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternatives_and_ambiguity() {
        let wants = [vec!["soname(a.so.5)".to_string(), "soname(a.so.4)".to_string()]];
        let found = |c: &str, p: &[&str]| BTreeMap::from([(c.to_string(), p.iter().map(|s| s.to_string()).collect())]);
        let got = pick(&wants, &found("soname(a.so.4)", &["a-libs"])).unwrap();
        assert_eq!(got["soname(a.so.5)|soname(a.so.4)"], "a-libs");
        assert!(pick(&wants, &BTreeMap::new()).is_err());
        assert!(pick(&wants, &found("soname(a.so.5)", &["x", "y"])).unwrap_err().to_string().contains("ambiguous"));
    }

    #[test]
    fn reads_needed_libraries_of_this_test() {
        let libs = needed(&std::env::current_exe().unwrap()).unwrap();
        assert!(libs.iter().any(|l| l.starts_with("libc.so")), "{libs:?}");
        assert!(needed(Path::new("Cargo.toml")).unwrap().is_empty());
    }
}
