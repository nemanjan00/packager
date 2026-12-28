//! Sources that follow a git branch: which commit it is at, what version that is, and a
//! tarball of it that every target builds from.

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use tokio::process::Command;

use crate::fetch;
use crate::util::{push_new, sha256};

#[derive(Debug, Clone)]
pub struct Checkout {
    pub tarball: PathBuf,
    pub commit: String,
    pub version: String,
}

/// Runs git for a remote it does not trust: https only, no redirects, no hooks or settings
/// of ours, and only to the public addresses its name has right now.
async fn git(dir: Option<&Path>, url: &str, args: &[&str]) -> Result<String> {
    let u = reqwest::Url::parse(url).with_context(|| format!("bad URL {url:?}"))?;
    fetch::check_url(&u)?;
    let (host, port) = (u.host_str().context("URL without host")?, u.port_or_known_default().unwrap_or(443));
    let ips: Vec<IpAddr> =
        tokio::net::lookup_host((host, port)).await?.map(|a| a.ip()).filter(|ip| fetch::is_public(*ip)).collect();
    if ips.is_empty() {
        bail!("{host} has no public address");
    }
    let mut hosts = Vec::new();
    ips.iter().for_each(|ip| push_new(&mut hosts, if ip.is_ipv6() { format!("[{ip}]") } else { ip.to_string() }));
    let mut c = Command::new("git");
    if let Some(d) = dir {
        c.arg("--git-dir").arg(d);
    }
    for setting in [
        "protocol.allow=never",
        "protocol.https.allow=always",
        "http.followRedirects=false",
        "core.hooksPath=/dev/null",
        "credential.helper=",
        &format!("http.curloptResolve={host}:{port}:{}", hosts.join(",")),
    ] {
        c.args(["-c", setting]);
    }
    c.args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .kill_on_drop(true);
    let o = tokio::time::timeout(std::time::Duration::from_secs(1200), c.output()).await.context("git took too long")??;
    if !o.status.success() {
        bail!("git {}: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&o.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// The commit a branch is at, or the default branch when none is named.
pub async fn head(url: &str, branch: Option<&str>) -> Result<String> {
    let name = branch.map_or("HEAD".into(), |b| format!("refs/heads/{b}"));
    let out = git(None, url, &["ls-remote", "--", url, &name]).await?;
    let id = out.split_whitespace().next().ok_or_else(|| anyhow!("{url} has no branch {}", branch.unwrap_or("HEAD")))?;
    Ok(id.into())
}

/// Fetches a commit, by default where the branch is now, and packs it.
pub async fn checkout(cache: &Path, url: &str, branch: Option<&str>, commit: Option<&str>) -> Result<Checkout> {
    // One fetch at a time: builds and the agent share the mirrors.
    static BUSY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = BUSY.lock().await;
    let mirror = cache.join("git").join(&sha256(url.as_bytes())[..24]);
    if !mirror.join("HEAD").exists() {
        std::fs::create_dir_all(&mirror)?;
        git(Some(&mirror), url, &["init", "-q", "--bare"]).await?;
    }
    let id = match commit {
        Some(c) => c.to_string(),
        None => head(url, branch).await?,
    };
    // History and tags are needed to work out the version, file contents of old commits are not.
    git(Some(&mirror), url, &["fetch", "-q", "--force", "--tags", "--filter=blob:none", "--", url, "+refs/heads/*:refs/heads/*"])
        .await?;
    let describe = git(Some(&mirror), url, &["describe", "--tags", "--long", "--abbrev=7", &id]).await.ok();
    let count = git(Some(&mirror), url, &["rev-list", "--count", &id]).await?;
    let version = version(describe.as_deref().map(str::trim), count.trim(), &id);
    let tarball = cache.join("sources").join(format!("{id}.tar"));
    if !tarball.exists() {
        std::fs::create_dir_all(tarball.parent().context("cache has a parent")?)?;
        let tmp = tarball.with_extension("part");
        let out = format!("--output={}", tmp.to_str().context("path is not UTF-8")?);
        // Fetches the file contents it needs from the remote, so it takes the same settings.
        git(
            Some(&mirror),
            url,
            &[
                "-c",
                "remote.origin.promisor=true",
                "-c",
                &format!("remote.origin.url={url}"),
                "archive",
                "--format=tar",
                "--prefix=source/",
                &out,
                &id,
            ],
        )
        .await?;
        std::fs::rename(tmp, &tarball)?;
    }
    Ok(Checkout { tarball, commit: id, version })
}

/// Like the AUR does it: 3.5.3.r45.gabc1234 is 45 commits after 3.5.3. That sorts after the
/// release and before the next one.
fn version(describe: Option<&str>, count: &str, commit: &str) -> String {
    static LONG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[^0-9]*([0-9].*)-([0-9]+)-g([0-9a-f]+)$").expect("valid regex"));
    let short = &commit[..commit.len().min(7)];
    match describe.and_then(|d| LONG.captures(d)) {
        Some(c) => {
            let tag: String = c[1].chars().map(|c| if c.is_ascii_alphanumeric() || c == '+' { c } else { '.' }).collect();
            format!("{tag}.r{}.g{short}", &c[2])
        }
        None => format!("0.r{count}.g{short}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::VERSION;
    use crate::updates::compare;
    use std::cmp::Ordering;

    #[test]
    fn versions_sort_between_releases() {
        let id = "abcdef0123456789";
        let v = |d: &str| version(Some(d), "9", id);
        assert_eq!(v("3.5.3-45-gabcdef0"), "3.5.3.r45.gabcdef0");
        assert_eq!(v("jq-1.8.2-3-gabcdef0"), "1.8.2.r3.gabcdef0");
        assert_eq!(v("v2.0-rc1-0-gabcdef0"), "2.0.rc1.r0.gabcdef0");
        assert_eq!(version(None, "812", id), "0.r812.gabcdef0");
        assert_eq!(version(Some("nightly-3-gabcdef0"), "812", id), "0.r812.gabcdef0");
        assert!(VERSION.is_match(&v("v2.0-rc1-0-gabcdef0")));
        assert_eq!(compare(&v("3.5.3-45-gabcdef0"), "3.5.3"), Ordering::Greater);
        assert_eq!(compare(&v("3.5.3-45-gabcdef0"), &v("3.5.3-9-gabcdef0")), Ordering::Greater);
        assert_eq!(compare("3.6.0", &v("3.5.3-45-gabcdef0")), Ordering::Greater);
    }
}
