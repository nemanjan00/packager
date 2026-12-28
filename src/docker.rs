//! Runs Docker through its CLI. Files are copied in and out, never bind mounted, so the
//! service works from inside a container and with a remote Docker host.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use crate::target::Target;
use crate::util::{lock, random_id, sha256, write_file};

/// Marks everything we create, so cleanup never touches anything else.
pub const LABEL: &str = "packager=1";

/// A build log that is written as output arrives.
#[derive(Clone, Default)]
pub struct Log(Option<Arc<Mutex<std::fs::File>>>);

impl Log {
    pub fn create(path: &Path) -> Result<Self> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        Ok(Self(Some(Arc::new(Mutex::new(std::fs::File::create(path)?)))))
    }

    pub fn write(&self, b: &[u8]) {
        if let Some(f) = &self.0
            && let Err(e) = lock(f).write_all(b)
        {
            eprintln!("log: {e}");
        }
    }
}

#[derive(Debug)]
pub struct Failed {
    pub message: String,
    pub output: String,
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)?;
        let lines: Vec<&str> = self.output.lines().filter(|l| !l.trim().is_empty()).collect();
        for l in &lines[lines.len().saturating_sub(12)..] {
            write!(f, "\n    {l}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Failed {}

#[derive(Clone)]
pub struct Docker {
    pub log: Log,
    pub cancel: CancellationToken,
    pub cpus: usize,
    /// Memory limit in MiB.
    pub memory: u64,
}

/// The memory of this machine in MiB, divided between things that run at the same time.
pub fn memory_share(parallel: usize) -> u64 {
    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let total = info.lines().find_map(|l| l.strip_prefix("MemTotal:")?.trim().strip_suffix(" kB")?.parse::<u64>().ok());
    (total.unwrap_or(8 << 20) / 1024 / parallel.max(1) as u64).max(2048)
}

/// A throwaway container.
#[derive(Default)]
pub struct Run<'a> {
    pub image: &'a str,
    /// Runs first, with a network. Everything after it then runs without one. It must not
    /// run anything that comes from a package.
    pub download: Option<&'a str>,
    pub script: &'a str,
    pub opts: Vec<String>,
    /// Host path, container path.
    pub copy_in: Vec<(PathBuf, String)>,
    /// Container path, host path.
    pub copy_out: Vec<(String, PathBuf)>,
    /// `"$@"` of the script.
    pub args: Vec<String>,
}

impl Docker {
    pub fn quiet(cancel: &CancellationToken) -> Self {
        Self { log: Log::default(), cancel: cancel.clone(), cpus: 2, memory: 4096 }
    }

    /// Runs one docker command and returns its stdout. Both streams go to the log in order
    /// of arrival, and to the error if it fails.
    async fn cmd(&self, args: &[String], stdin: &[u8], show: bool) -> Result<String> {
        let mut child = Command::new("docker")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .context("cannot start docker")?;
        let mut input = child.stdin.take().context("stdin")?;
        let (out, err) = (child.stdout.take().context("stdout")?, child.stderr.take().context("stderr")?);
        let all = Mutex::new(Vec::new());
        let work = async {
            let feed = async {
                // A command that exits early closes the pipe; its status tells the story.
                input.write_all(stdin).await.ok();
                drop(input);
            };
            let (_, stdout, stderr) = tokio::join!(feed, self.pump(out, &all, show), self.pump(err, &all, show));
            stderr?;
            Ok::<_, anyhow::Error>((stdout?, child.wait().await?))
        };
        let (stdout, status) = tokio::select! {
            r = work => r?,
            _ = self.cancel.cancelled() => bail!("canceled"),
        };
        if !status.success() {
            let output = String::from_utf8_lossy(&lock(&all)).into_owned();
            if !show {
                self.log.write(output.as_bytes());
            }
            return Err(Failed { message: status.to_string(), output }.into());
        }
        Ok(String::from_utf8_lossy(&stdout).into_owned())
    }

    async fn pump(&self, mut r: impl AsyncRead + Unpin, all: &Mutex<Vec<u8>>, show: bool) -> Result<Vec<u8>> {
        let mut own = Vec::new();
        let mut buf = vec![0; 32 << 10];
        loop {
            let n = r.read(&mut buf).await?;
            if n == 0 {
                return Ok(own);
            }
            if show {
                self.log.write(&buf[..n]);
            }
            own.extend_from_slice(&buf[..n]);
            lock(all).extend_from_slice(&buf[..n]);
        }
    }

    pub async fn run(&self, t: &Target, r: Run<'_>) -> Result<String> {
        let Some(download) = r.download else { return self.run_once(t, r).await };
        // The container is kept as an image, because a script cannot be trusted to go offline.
        let tag = format!("packager/downloaded:{}", random_id(8));
        let first = Run { image: r.image, script: download, copy_in: r.copy_in, args: r.args.clone(), ..Default::default() };
        let result = async {
            let name = format!("packager-{}", random_id(8));
            let done = async {
                self.run_named(&name, t, first).await?;
                let label = format!("LABEL {LABEL}");
                self.cmd(&["commit", "--change", &label, &name, &tag].map(String::from), b"", false).await
            };
            let done = done.await;
            Command::new("docker").args(["rm", "-f", "-v", &name]).output().await?;
            done?;
            let mut opts = r.opts;
            opts.extend(["--network".into(), "none".into()]);
            self.run_once(
                t,
                Run { image: &tag, download: None, script: r.script, opts, copy_in: vec![], copy_out: r.copy_out, args: r.args },
            )
            .await
        };
        let result = result.await;
        Command::new("docker").args(["rmi", "-f", &tag]).output().await?;
        result
    }

    async fn run_once(&self, t: &Target, r: Run<'_>) -> Result<String> {
        let name = format!("packager-{}", random_id(8));
        let result = self.run_named(&name, t, r).await;
        // Also after cancelling: killing the docker CLI leaves the container running.
        Command::new("docker").args(["rm", "-f", "-v", &name]).output().await?;
        result
    }

    async fn run_named(&self, name: &str, t: &Target, r: Run<'_>) -> Result<String> {
        let s = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut create = s(&["create", "--name", name, "--label", LABEL, "--platform"]);
        create.extend([t.platform(), "--cpus".into(), self.cpus.to_string()]);
        // Without swap on top. One build must not take the machine down.
        let memory = format!("{}m", self.memory);
        create.extend(s(&["--memory", &memory, "--memory-swap", &memory, "--pids-limit", "4096"]));
        create.extend(r.opts);
        create.push(r.image.into());
        if t.is_32bit() {
            // Otherwise uname names the 64-bit CPU and build systems pick the wrong one.
            create.push("linux32".into());
        }
        create.extend(s(&["bash", "-euo", "pipefail", "-c", r.script, "packager"]));
        create.extend(r.args);
        self.cmd(&create, b"", false).await?;
        for (from, to) in r.copy_in {
            self.cmd(&["cp".into(), path(&from)?, format!("{name}:{to}")], b"", false).await?;
        }
        let out = self.cmd(&s(&["start", "-a", name]), b"", true).await?;
        for (from, to) in r.copy_out {
            self.cmd(&["cp".into(), format!("{name}:{from}"), path(&to)?], b"", false).await?;
        }
        Ok(out)
    }

    /// Builds an image from a Dockerfile, or reuses it: the tag is the Dockerfile's hash.
    /// Files are added to the build context; their names must change with their content.
    pub async fn image(&self, t: &Target, dockerfile: &str, files: &[(String, PathBuf)]) -> Result<String> {
        let names: String = files.iter().map(|(n, _)| format!("\n{n}")).collect();
        let tag = format!("packager/{}:{}", t.id, &sha256(format!("{dockerfile}{names}").as_bytes())[..16]);
        let inspect = ["image".into(), "inspect".into(), tag.clone()];
        let have = Command::new("docker").args(&inspect).stdout(Stdio::null()).stderr(Stdio::null()).status().await?;
        if !have.success() {
            let args =
                ["build", "--progress=plain", "--platform", &t.platform(), "--label", LABEL, "-t", &tag, "-"].map(String::from);
            let mut context = tar::Builder::new(Vec::new());
            let mut header = tar::Header::new_gnu();
            header.set_size(dockerfile.len() as u64);
            header.set_mode(0o644);
            context.append_data(&mut header, "Dockerfile", dockerfile.as_bytes())?;
            for (name, file) in files {
                context.append_path_with_name(file, name).with_context(|| file.display().to_string())?;
            }
            self.cmd(&args, &context.into_inner()?, true).await?;
        }
        Ok(tag)
    }

    /// Returns the clean distro image and ours with compilers and package indexes.
    pub async fn toolchain(&self, cache: &Path, t: &Target) -> Result<(String, String)> {
        let clean = self.pin(cache, t).await?;
        // The date keeps package indexes fresh; a stale index gives 404s on install.
        let base = self.image(t, &format!("FROM {clean}\n# {}\n{}", today(), t.builder.base), &[]).await?;
        Ok((clean, base))
    }

    /// Turns a tag into the digest for the target's architecture. Docker's classic image
    /// store keeps one platform per tag, so parallel builds would fight over it.
    async fn pin(&self, cache: &Path, t: &Target) -> Result<String> {
        #[derive(Deserialize)]
        struct Index {
            #[serde(default)]
            manifests: Vec<Entry>,
        }
        #[derive(Deserialize)]
        struct Entry {
            digest: String,
            platform: Platform,
        }
        #[derive(Deserialize)]
        struct Platform {
            os: String,
            architecture: String,
            #[serde(default)]
            variant: String,
        }
        let file = cache.join("images").join(today()).join(t.image.replace(['/', ':'], "_") + ".json");
        let raw = match std::fs::read_to_string(&file) {
            Ok(s) => s,
            Err(_) => {
                let s = self.cmd(&["manifest".into(), "inspect".into(), t.image.clone()], b"", false).await?;
                write_file(&file, s.as_bytes(), 0o644)?;
                s
            }
        };
        let index: Index = serde_json::from_str(&raw).with_context(|| t.image.clone())?;
        let entry = index
            .manifests
            .into_iter()
            .find(|m| {
                let p = &m.platform;
                let arch = if p.architecture == "arm" { format!("arm{}", p.variant) } else { p.architecture.clone() };
                p.os == "linux" && arch == t.arch
            })
            .ok_or_else(|| anyhow!("{} has no linux/{} image", t.image, t.arch))?;
        let repo = match t.image.rsplit_once(':') {
            Some((repo, tag)) if !tag.contains('/') => repo,
            _ => &t.image,
        };
        Ok(format!("{repo}@{}", entry.digest))
    }
}

fn today() -> String {
    chrono::Utc::now().format("%Y-%m-%d").to_string()
}

fn path(p: &Path) -> Result<String> {
    Ok(p.to_str().context("path is not UTF-8")?.into())
}
