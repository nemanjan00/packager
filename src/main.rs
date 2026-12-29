//! Builds native packages for many distros from one manifest, and serves them.

mod agent;
mod builds;
mod compare;
mod contents;
mod docker;
mod fetch;
mod git;
mod job;
mod known;
mod manifest;
mod mcp;
mod pages;
mod pkgbuild;
mod repo;
mod server;
mod shell;
mod sign;
mod store;
mod target;
mod updates;
mod util;
mod vcs;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use futures_util::future::join_all;
use tokio_util::sync::CancellationToken;

use crate::target::{Target, load_builders, native_arch, select};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Builder definitions to use instead of the built-in builders.yaml
    #[arg(long, global = true)]
    builders: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Build a manifest once, into dist/
    Build(BuildArgs),
    /// Turn a PKGBUILD from Arch Linux or the AUR into the draft of a recipe
    Import(ImportArgs),
    /// Run the web UI, API, tuning harness and package repositories
    Serve(ServeArgs),
    /// List all known targets
    Targets,
    /// Print the commands of the shell script on stdin
    #[command(hide = true)]
    ShellCommands,
}

#[derive(Args)]
struct BuildArgs {
    manifest: PathBuf,
    /// Distros, releases or targets: debian, debian-13, debian-13-arm64 [default: all]
    #[arg(long, value_delimiter = ',')]
    targets: Vec<String>,
    /// Architectures; foreign ones run under QEMU
    #[arg(long, value_delimiter = ',', default_value = native_arch())]
    arch: Vec<String>,
    #[arg(long, default_value = "overrides.yaml")]
    overrides: PathBuf,
}

#[derive(Args)]
struct ImportArgs {
    /// Name of the package on Arch
    name: String,
    /// Directory for the new recipe, which gets a directory of its own there
    #[arg(long, default_value = "packages")]
    out: PathBuf,
    #[arg(long, default_value = "Packager Prototype <packager@localhost>", env = "PACKAGER_MAINTAINER")]
    maintainer: String,
}

#[derive(Args)]
struct ServeArgs {
    /// Directory for all state
    #[arg(long, default_value = "data", env = "PACKAGER_DATA")]
    data: PathBuf,
    #[arg(long, default_value = "127.0.0.1:8080", env = "PACKAGER_LISTEN")]
    listen: String,
    /// Public address used in the repository instructions
    #[arg(long, default_value = "", env = "PACKAGER_URL")]
    url: String,
    /// Admin token [default: generated and kept in the data directory]
    #[arg(long, env = "PACKAGER_TOKEN", hide_env_values = true)]
    token: Option<String>,
    /// Targets built at the same time [default: a quarter of the CPUs, at most 8]
    #[arg(long, env = "PACKAGER_PARALLEL")]
    parallel: Option<usize>,
    /// Also build for CPUs this machine does not have, under QEMU, which is slow
    #[arg(long, env = "PACKAGER_EMULATE")]
    emulate: bool,
    /// Memory limit of one build in GiB [default: the machine's memory divided by --parallel]
    #[arg(long, env = "PACKAGER_MEMORY")]
    memory: Option<u64>,
    /// Hours between checks of the published packages, 0 for never
    #[arg(long, default_value_t = 24, env = "PACKAGER_CHECK_HOURS")]
    check_hours: u64,
    /// Let anyone clone the recipes from /recipes.git; pushing always needs the token
    #[arg(long, env = "PACKAGER_PUBLIC_RECIPES")]
    public_recipes: bool,
    /// Start updates by themselves when upstream has a new release. The agent then repairs
    /// broken ones unattended, which some LLM plans do not allow
    #[arg(long, env = "PACKAGER_AUTO_UPDATE")]
    auto_update: bool,
    /// Days to wait before an automatic update, so that a hijacked release can be noticed
    #[arg(long, default_value_t = 3, env = "PACKAGER_UPDATE_DELAY_DAYS")]
    update_delay_days: u32,
    /// Maintainer that imported packages get
    #[arg(long, default_value = "Packager Prototype <packager@localhost>", env = "PACKAGER_MAINTAINER")]
    maintainer: String,
    #[arg(long, default_value = "https://api.kimi.ai/coding/v1", env = "PACKAGER_LLM_URL")]
    llm_url: String,
    #[arg(long, default_value = "k3.2-flash", env = "PACKAGER_LLM_MODEL")]
    llm_model: String,
    #[arg(long, default_value = "", env = "PACKAGER_LLM_KEY", hide_env_values = true)]
    llm_key: String,
}

fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let text = match &cli.builders {
        Some(p) => std::fs::read_to_string(p).with_context(|| p.display().to_string())?,
        None => target::DEFAULT_BUILDERS.into(),
    };
    let targets = load_builders(&text)?;
    match cli.command {
        Command::Targets => targets.iter().for_each(|t| println!("{}", t.id)),
        Command::ShellCommands => shell::main()?,
        Command::Build(a) => build(a, &targets).await?,
        Command::Import(a) => import(a, &targets).await?,
        Command::Serve(a) => serve(a, targets).await?,
    }
    Ok(())
}

async fn shutdown() {
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signal handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}

async fn import(a: ImportArgs, all: &[Target]) -> Result<()> {
    let recipe = pkgbuild::get(&a.name).await?;
    let docker = docker::Docker::quiet(&CancellationToken::new());
    let arch = target::importer(all)?;
    let draft = recipe.draft(&a.name, &a.maintainer, ".packager".as_ref(), &docker, arch).await?;
    let dir = a.out.join(&a.name);
    draft.write(&dir)?;
    println!("{}", dir.join("package.yaml").display());
    draft.notes.iter().for_each(|n| println!("  to do: {n}"));
    Ok(())
}

async fn build(a: BuildArgs, all: &[Target]) -> Result<()> {
    let manifest = std::fs::read_to_string(&a.manifest).with_context(|| a.manifest.display().to_string())?;
    let manifest = Arc::new(manifest::Manifest::parse(&manifest)?);
    let overrides = if a.overrides.exists() { std::fs::read_to_string(&a.overrides)? } else { String::new() };
    let overrides = Arc::new(manifest::parse_overrides(&overrides)?);
    let files = Arc::new(store::read_files(a.manifest.parent().unwrap_or(".".as_ref()))?);
    manifest.check_files(&files, &all.iter().flat_map(|t| t.scopes()).collect::<Vec<_>>())?;
    let mut targets = select(all, &a.targets, &a.arch)?;
    targets.retain(|t| t.takes(&manifest));
    let work = PathBuf::from(".packager");
    let source = fetch::source(&work, &manifest.source, None).await?;
    fetch::extra(&work, &manifest.extra_sources).await?;
    fetch::check_signature(&work, &manifest.source, &source.path, &files).await?;
    let manifest = match &source.git {
        Some((_, version)) => Arc::new(manifest::Manifest::clone(&manifest).with_version(version)),
        None => manifest,
    };
    let source = source.path;
    let cancel = CancellationToken::new();
    let on_signal = cancel.clone();
    tokio::spawn(async move {
        shutdown().await;
        on_signal.cancel();
    });
    let logs = work.join("logs").join(&manifest.name);
    let mut jobs = Vec::new();
    for t in &targets {
        let id = t.id.clone();
        jobs.push(job::Job {
            manifest: manifest.clone(),
            overrides: overrides.clone(),
            files: files.clone(),
            own: Default::default(),
            previous: Default::default(),
            target: t.clone(),
            source: source.clone(),
            rebuild: 0,
            cache: work.clone(),
            dir: ".".into(),
            docker: docker::Docker {
                log: docker::Log::create(&logs.join(format!("{id}.log")))?,
                cancel: cancel.clone(),
                cpus: (cores() / targets.len()).max(1),
                memory: docker::memory_share(targets.len()),
            },
            signer: None,
            on_stage: Box::new(move |s| println!("{id:<19} {s}")),
        });
    }
    let results = join_all(jobs.iter().map(|j| async {
        let r = j.build().await;
        if let Ok(r) = &r {
            for o in r.outputs(&manifest.name) {
                println!("{:<19} ok  {}", r.target, o.file);
            }
        }
        r
    }))
    .await;
    std::fs::remove_dir_all("stage").ok();
    let mut passed = Vec::new();
    let mut failed = Vec::new();
    for (t, r) in targets.iter().zip(results) {
        match r {
            Ok(r) => passed.push(r),
            Err(e) => failed.push(format!("{}: {e:#}", t.id)),
        }
    }
    if !failed.is_empty() {
        bail!("{}\nlogs: {}", failed.join("\n"), logs.display());
    }
    let report = PathBuf::from("dist").join(format!("{}.report.json", manifest.name));
    util::write_file(&report, &serde_json::to_vec_pretty(&passed)?, 0o644)?;
    let differences = compare::differences(&manifest.compare, &passed.iter().collect::<Vec<_>>());
    if !differences.is_empty() {
        bail!("the packages differ between targets:\n  {}", differences.join("\n  "));
    }
    println!("\n{} packages built, tested and consistent; report in {}", passed.len(), report.display());
    Ok(())
}

async fn serve(a: ServeArgs, targets: Vec<Target>) -> Result<()> {
    std::fs::create_dir_all(&a.data)?;
    let data = a.data.canonicalize()?;
    let targets = Arc::new(targets);
    let parallel = a.parallel.unwrap_or_else(|| (cores() / 4).clamp(1, 8));
    if parallel == 0 {
        bail!("--parallel must be at least 1");
    }
    let memory = a.memory.map_or_else(|| docker::memory_share(parallel), |g| g.max(1) * 1024);
    let key = data.join("keys/private.asc");
    let signer = Arc::new(tokio::task::spawn_blocking(move || sign::Signer::load(&key)).await??);
    let token_file = data.join("token");
    let token = match a.token.filter(|t| !t.trim().is_empty()) {
        Some(t) => t.trim().to_string(),
        None => {
            if !token_file.exists() {
                util::write_file(&token_file, format!("{}\n", util::random_id(24)).as_bytes(), 0o600)?;
                println!("admin token, also in {}: {}", token_file.display(), std::fs::read_to_string(&token_file)?.trim());
            }
            std::fs::read_to_string(&token_file)?.trim().to_string()
        }
    };
    let store = Arc::new(store::Store::open(&data.join("recipes"))?);
    let cache = data.join("cache");
    let repo = Arc::new(repo::Repo::open(data.join("repo"), cache.clone(), signer.clone(), targets.clone())?);
    let known = Arc::new(known::Known::open(data.join("known-packages.json"))?);
    let builds = builds::Builds::open(
        data.join("builds"),
        cache,
        targets.clone(),
        a.emulate,
        repo.clone(),
        signer.clone(),
        known,
        parallel,
        memory,
    )?;
    let llm = agent::Llm::new(&a.llm_url, &a.llm_model, &a.llm_key)?;
    let harness = agent::Harness::open(data.join("sessions"), store.clone(), builds.clone(), llm, a.maintainer)?;
    let app = Arc::new(server::App {
        store,
        builds,
        repo,
        signer,
        harness,
        targets,
        token,
        url: a.url,
        public_recipes: a.public_recipes,
        updates: Arc::new(updates::Updates::open(data.join("updates.json"))?),
        recheck: Default::default(),
    });
    tokio::spawn(maintain(app.clone(), a.check_hours));
    let repo = app.repo.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = repo.refresh().await {
                eprintln!("refresh: {e:#}");
            }
            tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
        }
    });
    if a.check_hours > 0 {
        tokio::spawn(watch_updates(app.clone(), a.check_hours, a.auto_update.then_some(a.update_delay_days)));
    }
    let listener = tokio::net::TcpListener::bind(&a.listen).await.with_context(|| a.listen.clone())?;
    println!("packager on http://{}, signing key {}", a.listen, app.signer.fingerprint);
    tokio::select! {
        r = axum::serve(listener, server::router(app.clone())) => r?,
        _ = shutdown() => {}
    }
    // Give running builds a moment to remove their containers.
    for b in app.builds.list(None).iter().filter(|b| !b.status.done()) {
        app.builds.cancel(&b.id);
        tokio::time::timeout(Duration::from_secs(8), app.builds.wait(&b.id)).await.ok();
    }
    Ok(())
}

/// Rechecks published packages on schedule or on request, and removes our unused images:
/// a new set of toolchain images is made every day.
async fn maintain(app: Arc<server::App>, hours: u64) {
    let mut published = app.builds.published.subscribe();
    loop {
        let scheduled = async {
            match hours {
                0 => std::future::pending().await,
                h => tokio::time::sleep(Duration::from_secs(h * 3600)).await,
            }
        };
        tokio::select! {
            _ = scheduled => {
                let args = ["image", "prune", "-af", "--filter", &format!("label={}", docker::LABEL), "--filter", "until=72h"];
                match tokio::process::Command::new("docker").args(args).output().await {
                    Ok(o) if !o.status.success() => eprintln!("image cleanup: {}", String::from_utf8_lossy(&o.stderr)),
                    Err(e) => eprintln!("image cleanup: {e}"),
                    _ => {}
                }
            }
            _ = app.recheck.notified() => {}
            Ok(recipe) = published.recv() => {
                if let Err(e) = app.builds.recheck(Some(&recipe)).await {
                    eprintln!("recheck: {e:#}");
                }
                continue;
            }
        }
        if let Err(e) = app.builds.recheck(None).await {
            eprintln!("recheck: {e:#}");
        }
    }
}

/// Looks for new upstream releases once per interval, counted across restarts.
async fn watch_updates(app: Arc<server::App>, hours: u64, delay_days: Option<u32>) {
    let every = chrono::Duration::hours(hours as i64);
    loop {
        let due = app.updates.last_check().is_none_or(|t| chrono::Utc::now() - t >= every);
        if due {
            if let Err(e) = app.look_for_updates().await {
                eprintln!("updates: {e:#}");
            }
            for name in app.store.names().unwrap_or_default() {
                let m = app.store.manifest(&name).ok().flatten().and_then(|t| manifest::Manifest::parse(&t).ok());
                let Some(m) = m else { continue };
                if let Err(e) = follow(&app, &m, delay_days).await {
                    eprintln!("update {name}: {e:#}");
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(600)).await;
    }
}

/// Does what a recipe allows without a person: nightly builds of git sources, and updates
/// where those are switched on. Everything is tried once per version.
async fn follow(app: &Arc<server::App>, m: &manifest::Manifest, delay_days: Option<u32>) -> Result<()> {
    let head = app.updates.get(&m.name);
    let known_since = head.as_ref().map(|f| f.first_seen);
    let head = head.and_then(|f| f.latest);
    if m.source.nightly
        && let Some(head) = head
    {
        let built = |b: &builds::Build| b.session.is_none() && b.source_commit.as_deref() == Some(&head);
        if !app.builds.list(Some(&m.name)).iter().any(built) {
            let published = app.builds.published_targets(&m.name);
            let wanted = |t: &&Target| t.arch == native_arch() || published.contains(&t.id);
            let (recipe, commit) = app.store.recipe_at(&m.name)?;
            app.builds.start(builds::Request {
                recipe,
                commit: Some(commit),
                source_commit: Some(head),
                targets: app.builds.targets.iter().filter(wanted).cloned().collect(),
                reason: "nightly".into(),
                session: None,
                with: vec![],
                publish: true,
                keep: None,
            })?;
        }
        return Ok(());
    }
    if let Some(to) = app.newer(m)
        && let (Some(days), Some(since)) = (delay_days, known_since)
        && chrono::Utc::now() - since >= chrono::Duration::days(days.into())
    {
        let goal = format!(" to {}", to.label());
        let tried = app.harness.list().iter().any(|s| s.kind == "update" && s.package == m.name && s.goal.ends_with(&goal));
        if !tried {
            app.harness.start_update(&m.name, &to).await?;
        }
    }
    Ok(())
}
