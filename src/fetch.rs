//! Downloads. URLs can come from an LLM that read an untrusted recipe, so nothing here
//! may reach this machine's own network.

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures_util::StreamExt;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::{Url, redirect};

use crate::manifest::{ExtraSource, Files, Source};
use crate::sign::verify;
use crate::util::{sha256, write_file};
use crate::vcs;

pub const USER_AGENT: &str = concat!("packager/", env!("CARGO_PKG_VERSION"));
pub const MAX_SOURCE: usize = 1 << 30;

pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_documentation()
                || a == 0
                || a >= 240
                || a == 100 && (64..128).contains(&b)
                || a == 198 && (18..20).contains(&b))
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_public(v4.into()),
            // Global unicast only; 64:ff9b::/96 and friends could wrap private IPv4.
            None => v6.segments()[0] & 0xe000 == 0x2000 && v6.segments()[0] != 0x2002,
        },
    }
}

struct PublicOnly;

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let all: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            let public: Vec<SocketAddr> = all.into_iter().filter(|a| is_public(a.ip())).collect();
            if public.is_empty() {
                return Err(format!("{} has no public address", name.as_str()).into());
            }
            Ok(Box::new(public.into_iter()) as Addrs)
        })
    }
}

/// Literal addresses skip the resolver, so they need their own check, on redirects too.
pub fn check_url(u: &Url) -> Result<()> {
    if u.scheme() != "https" {
        bail!("want an https URL, got {u}");
    }
    let host = u.host_str().context("URL without host")?;
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>()
        && !is_public(ip)
    {
        bail!("refusing to connect to non-public address {ip}");
    }
    Ok(())
}

static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .no_proxy()
        .dns_resolver(Arc::new(PublicOnly))
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(600))
        .redirect(redirect::Policy::custom(|a| {
            if a.previous().len() > 8 {
                return a.error("too many redirects");
            }
            match check_url(a.url()) {
                Ok(()) => a.follow(),
                Err(e) => a.error(e.to_string()),
            }
        }))
        .build()
        .expect("HTTP client")
});

pub async fn get(url: &str, max: usize) -> Result<Vec<u8>> {
    let u = Url::parse(url).with_context(|| format!("bad URL {url:?}"))?;
    check_url(&u)?;
    let resp = CLIENT.get(u).send().await?;
    if !resp.status().is_success() {
        bail!("{url}: {}", resp.status());
    }
    let mut body = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        body.extend_from_slice(&chunk?);
        if body.len() > max {
            bail!("{url}: larger than {max} bytes");
        }
    }
    Ok(body)
}

pub fn source_path(cache: &Path, sha: &str) -> PathBuf {
    cache.join("sources").join(sha)
}

/// A source ready to build.
#[derive(Debug, Clone)]
pub struct Fetched {
    pub path: PathBuf,
    /// For git sources: the commit, and the version it stands for.
    pub git: Option<(String, String)>,
}

/// Returns the source: the tip of a branch, or the pinned download.
pub async fn source(cache: &Path, s: &Source, commit: Option<&str>) -> Result<Fetched> {
    if let Some(url) = &s.git {
        let c = vcs::checkout(cache, url, s.branch.as_deref(), commit.or(s.commit.as_deref())).await?;
        return Ok(Fetched { path: c.tarball, git: Some((c.commit, c.version)) });
    }
    Ok(Fetched { path: pinned(cache, &s.url, &s.sha256).await?, git: None })
}

/// Makes sure the extra sources are in the cache.
pub async fn extra(cache: &Path, all: &[ExtraSource]) -> Result<()> {
    for s in all {
        pinned(cache, &s.url, &s.sha256).await.with_context(|| format!("extra source {}", s.name))?;
    }
    Ok(())
}

/// Files to copy into a container where unpack_extra looks for them.
pub fn extra_copies(cache: &Path, all: &[ExtraSource]) -> Vec<(PathBuf, String)> {
    all.iter().map(|s| (source_path(cache, &s.sha256), format!("/extra-{}", s.name))).collect()
}

/// Shell that puts the extra sources in $SOURCES. The names are checked by the manifest.
pub fn unpack_extra(all: &[ExtraSource]) -> String {
    let one = |s: &ExtraSource| match s.unpack {
        true => format!("mkdir \"$SOURCES/{0}\" && tar xf /extra-{0} -C \"$SOURCES/{0}\" --strip-components=1\n", s.name),
        false => format!("cp /extra-{0} \"$SOURCES/{0}\"\n", s.name),
    };
    all.iter().map(one).collect()
}

/// Checks the signature a recipe asks for.
pub async fn check_signature(cache: &Path, s: &Source, file: &Path, files: &Files) -> Result<()> {
    let (Some(url), Some(key)) = (&s.signature, &s.signed_by) else { return Ok(()) };
    let key = STANDARD.decode(files.get(key).with_context(|| format!("the file {key} does not exist"))?)?;
    let kept = cache.join("signatures").join(sha256(format!("{url} {}", s.sha256).as_bytes()));
    let signature = match std::fs::read(&kept) {
        Ok(b) => b,
        Err(_) => get(url, 1 << 20).await.context("signature")?,
    };
    let content = std::fs::read(file)?;
    let checked = signature.clone();
    tokio::task::spawn_blocking(move || verify(&key, &checked, &content)).await??;
    write_file(&kept, &signature, 0o644)
}

/// Downloads a file once and refuses any content but the pinned one.
async fn pinned(cache: &Path, url: &str, sha: &str) -> Result<PathBuf> {
    let path = source_path(cache, sha);
    if let Ok(b) = tokio::fs::read(&path).await
        && sha256(&b) == sha
    {
        return Ok(path);
    }
    let b = get(url, MAX_SOURCE).await?;
    let got = sha256(&b);
    if got != sha {
        bail!("{url}: sha256 is {got}, the manifest pins {sha}");
    }
    write_file(&path, &b, 0o644)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_addresses_are_refused() {
        for ip in [
            "127.0.0.1",
            "10.0.0.1",
            "192.168.1.1",
            "172.17.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:127.0.0.1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["140.82.121.4", "2606:50c0:8000::153"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
        for u in ["http://example.com/", "https://127.0.0.1/", "https://[::1]/", "https://2130706433/", "file:///etc/passwd"] {
            assert!(Url::parse(u).map_err(Into::into).and_then(|u| check_url(&u)).is_err(), "{u}");
        }
    }
}
