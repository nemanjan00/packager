//! The git repository that holds the recipes, driven through the git CLI.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;

pub struct Git {
    dir: PathBuf,
}

#[derive(Debug, Serialize)]
pub struct Commit {
    pub id: String,
    pub author: String,
    pub time: String,
    pub subject: String,
}

/// One smart-HTTP request, as the web server received it.
pub struct HttpRequest {
    pub method: String,
    /// info/refs, git-upload-pack or git-receive-pack
    pub path: String,
    pub query: String,
    pub content_type: String,
    pub content_encoding: String,
    pub protocol: String,
    pub may_push: bool,
    pub body: Vec<u8>,
}

pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Git {
    /// Opens the repository, creating an empty one if there is none.
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let g = Self { dir: dir.into() };
        if !dir.join(".git").exists() {
            g.run(&["init", "-q", "-b", "main"])?;
        }
        // A push also updates the files here, and is refused if that would lose changes.
        g.run(&["config", "receive.denyCurrentBranch", "updateInstead"])?;
        g.run(&["config", "receive.denyNonFastForwards", "true"])?;
        g.run(&["config", "receive.denyDeletes", "true"])?;
        g.run(&["config", "receive.fsckObjects", "true"])?;
        Ok(g)
    }

    fn command(&self) -> Command {
        let mut c = Command::new("git");
        // This is the service's repository: the settings of whoever runs it must not apply.
        c.arg("-C").arg(&self.dir).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
        c.env("GIT_TERMINAL_PROMPT", "0").env_remove("GIT_DIR").env_remove("GIT_WORK_TREE");
        c
    }

    fn run(&self, args: &[&str]) -> Result<String> {
        let o = self.command().args(args).output().context("cannot start git")?;
        if !o.status.success() {
            bail!("git {}: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&o.stderr).trim());
        }
        Ok(String::from_utf8_lossy(&o.stdout).into_owned())
    }

    /// Commits everything that changed in the directory. Does nothing if nothing did.
    pub fn commit(&self, author: &str, message: &str) -> Result<()> {
        self.run(&["add", "-A"])?;
        if self.run(&["status", "--porcelain"])?.is_empty() {
            return Ok(());
        }
        let name = format!("user.name={author}");
        self.run(&["-c", &name, "-c", "user.email=packager@localhost", "commit", "-q", "-m", message])?;
        Ok(())
    }

    /// Drops changes that were not committed, after a save failed half way.
    pub fn reset(&self) -> Result<()> {
        self.run(&["reset", "-q", "--hard"])?;
        self.run(&["clean", "-fdq"])?;
        Ok(())
    }

    pub fn head(&self) -> Result<String> {
        Ok(self.run(&["rev-parse", "HEAD"])?.trim().into())
    }

    /// The latest commits that touched a path.
    pub fn log(&self, path: &str) -> Result<Vec<Commit>> {
        let out = self.run(&["log", "-n", "100", "--format=%H%x1f%an%x1f%aI%x1f%s", "--", path])?;
        out.lines()
            .map(|l| {
                let f: Vec<&str> = l.splitn(4, '\x1f').collect();
                let [id, author, time, subject] = f[..] else { return Err(anyhow!("unexpected git log line")) };
                Ok(Commit { id: id.into(), author: author.into(), time: time.into(), subject: subject.into() })
            })
            .collect()
    }

    /// What a commit changed.
    pub fn show(&self, id: &str) -> Result<String> {
        if id.len() != 40 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
            bail!("bad commit id");
        }
        self.run(&["show", "--format=", "--no-color", "--no-ext-diff", "--no-textconv", id])
    }

    /// Answers clone, fetch and push through git's own CGI program.
    pub fn http(&self, r: HttpRequest) -> Result<HttpResponse> {
        let mut c = self.command();
        c.arg("http-backend")
            .env("GIT_PROJECT_ROOT", &self.dir)
            .env("GIT_HTTP_EXPORT_ALL", "1")
            .env("PATH_INFO", format!("/.git/{}", r.path))
            .env("REQUEST_METHOD", &r.method)
            .env("QUERY_STRING", &r.query)
            .env("CONTENT_TYPE", &r.content_type)
            .env("CONTENT_LENGTH", r.body.len().to_string())
            .env("HTTP_CONTENT_ENCODING", &r.content_encoding)
            .env("GIT_PROTOCOL", &r.protocol)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if r.may_push {
            c.env("REMOTE_USER", "admin").env("GIT_COMMITTER_NAME", "admin").env("GIT_COMMITTER_EMAIL", "packager@localhost");
        }
        let mut child = c.spawn().context("cannot start git")?;
        let mut stdin = child.stdin.take().context("stdin")?;
        let body = r.body;
        // Written from another thread, because git may answer before it has read everything.
        let feed = std::thread::spawn(move || stdin.write_all(&body));
        let out = child.wait_with_output()?;
        feed.join().map_err(|_| anyhow!("writing to git failed"))?.ok();
        let split = out.stdout.windows(4).position(|w| w == b"\r\n\r\n").context("git sent no headers")?;
        let mut resp = HttpResponse { status: 200, headers: vec![], body: out.stdout[split + 4..].to_vec() };
        for line in String::from_utf8_lossy(&out.stdout[..split]).lines() {
            let Some((k, v)) = line.split_once(": ") else { continue };
            if k.eq_ignore_ascii_case("status") {
                resp.status = v.split(' ').next().and_then(|s| s.parse().ok()).unwrap_or(500);
            } else {
                resp.headers.push((k.into(), v.into()));
            }
        }
        Ok(resp)
    }
}
