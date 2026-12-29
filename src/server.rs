//! HTTP: the web UI and its API behind a token, and the public repositories.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, anyhow};
use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::agent::{Harness, risks};
use crate::builds::{Build, Builds, Request as BuildRequest};
use crate::git::HttpRequest;
use crate::manifest::{Files, MAX_FILES, Manifest};
use crate::mcp;
use crate::pages;
use crate::repo::{Published, Repo};
use crate::sign::Signer;
use crate::store::{Conflict, Recipe, Store};
use crate::target::{Target, native_arch, prefer_native, select};
use crate::updates::{Found, Move, Updates};
use crate::util::{push_new, sha256};

pub struct App {
    pub store: Arc<Store>,
    pub builds: Arc<Builds>,
    pub repo: Arc<Repo>,
    pub signer: Arc<Signer>,
    pub harness: Arc<Harness>,
    pub targets: Arc<Vec<Target>>,
    pub token: String,
    /// Public address; taken from the request when empty.
    pub url: String,
    /// Whether anyone may clone the recipes.
    pub public_recipes: bool,
    pub recheck: Notify,
    pub updates: Arc<Updates>,
}

type S = State<Arc<App>>;
type Api<T = Value> = Result<Json<T>, ApiError>;

struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        let status = if e.is::<Conflict>() { StatusCode::CONFLICT } else { StatusCode::BAD_REQUEST };
        Self(status, format!("{e:#}"))
    }
}

fn not_found(what: &str) -> ApiError {
    ApiError(StatusCode::NOT_FOUND, format!("no such {what}"))
}

fn ok() -> Api {
    Ok(Json(json!({"ok": true})))
}

const COOKIE: &str = "packager_session";

/// Comparing hashes hides how much of a guess was right.
fn same(a: &str, b: &str) -> bool {
    sha256(a.as_bytes()) == sha256(b.as_bytes())
}

impl App {
    /// A hash, so a leaked cookie does not reveal the token itself.
    fn cookie(&self) -> String {
        sha256(format!("cookie:{}", self.token).as_bytes())
    }

    pub fn newer(&self, m: &Manifest) -> Option<Move> {
        self.updates.available(m, self.builds.published_commit(&m.name).as_deref())
    }

    /// Looks upstream for every package.
    pub async fn look_for_updates(&self) -> anyhow::Result<()> {
        let mut checked = Vec::new();
        for name in self.store.names()? {
            if let Some(m) = self.store.manifest(&name)?.and_then(|t| Manifest::parse(&t).ok()) {
                self.updates.check(&m).await?;
                checked.push(name);
            }
        }
        self.updates.keep(&checked);
        Ok(())
    }

    fn is_token(&self, t: &str) -> bool {
        same(t.trim(), &self.token)
    }

    pub fn authorized(&self, h: &HeaderMap) -> bool {
        let text = |n| h.get(n).and_then(|v: &HeaderValue| v.to_str().ok()).unwrap_or_default();
        if let Some(t) = text(header::AUTHORIZATION).strip_prefix("Bearer ") {
            return self.is_token(t);
        }
        let cookie = self.cookie();
        text(header::COOKIE).split(';').filter_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('=')).any(|c| same(c, &cookie))
    }

    pub fn public_url(&self, h: &HeaderMap) -> String {
        if !self.url.is_empty() {
            return self.url.trim_end_matches('/').into();
        }
        // This lands in shell commands people copy, so allow only what a host can contain.
        let host = h.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or_default();
        let fine = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || ".:-[]".contains(c));
        format!("http://{}", if fine { host } else { "localhost" })
    }
}

/// The JSON API, also called in-process to fill pages in.
pub fn api(app: Arc<App>) -> Router<Arc<App>> {
    let private = Router::new()
        .route("/me", get(me))
        .route("/targets", get(targets))
        .route("/packages", get(packages))
        .route("/packages/{name}", get(package).put(save_package))
        .route("/packages/{name}/files/{file}", axum::routing::put(save_file).delete(delete_file))
        .route("/packages/{name}/update", post(update_package))
        .route("/updates/check", post(check_updates))
        .route("/packages/{name}/review", get(review))
        .route("/packages/{name}/history", get(history))
        .route("/commits/{id}", get(commit))
        .route("/overrides", get(overrides).put(save_overrides))
        .route("/builds", get(builds).post(start_build))
        .route("/builds/{id}", get(build))
        .route("/builds/{id}/cancel", post(cancel))
        .route("/builds/{id}/rerun", post(rerun))
        .route("/builds/{id}/publish", post(publish))
        .route("/builds/{id}/logs/{target}", get(log))
        .route("/sessions", get(sessions).post(start_session))
        .route("/sessions/{id}", get(session))
        .route("/sessions/{id}/message", post(say))
        .route("/sessions/{id}/{action}", post(session_action))
        .route("/repos", get(repos))
        .route("/repos/{release}/dependencies", get(dependencies))
        .route("/known", get(known))
        .route("/recheck", post(recheck))
        .layer(middleware::from_fn_with_state(app, authenticate));
    private
        .route("/login", post(login))
        .route("/logout", post(logout))
        .route("/public/packages", get(catalog))
        .route("/public/packages/{name}", get(catalog_package))
        .route("/public/setup", get(catalog_setup))
        .fallback(|| async { not_found("endpoint") })
        // Base64 makes files a third larger.
        .layer(axum::extract::DefaultBodyLimit::max(MAX_FILES / 2 * 3))
}

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .nest("/api", api(app.clone()))
        // GET would open a stream for messages from the server, of which there are none.
        .route("/mcp", post(mcp::handle).layer(axum::extract::DefaultBodyLimit::max(MAX_FILES / 2 * 3)))
        .route("/key.asc", get(key))
        .route("/recipes.git/{*path}", get(recipes_git).post(recipes_git).layer(axum::extract::DefaultBodyLimit::max(64 << 20)))
        .route("/repo/{*path}", get(repo_file))
        .route("/robots.txt", get(pages::robots))
        .route("/sitemap.xml", get(pages::sitemap))
        .fallback(pages::page)
        .layer(middleware::from_fn(security_headers))
        .with_state(app)
}

async fn authenticate(State(app): S, r: Request, next: Next) -> Response {
    if !app.authorized(r.headers()) {
        return ApiError(StatusCode::UNAUTHORIZED, "sign in first".into()).into_response();
    }
    let mut resp = next.run(r).await;
    resp.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

async fn security_headers(r: Request, next: Next) -> Response {
    let mut resp = next.run(r).await;
    for (k, v) in [
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("referrer-policy", "same-origin"),
        (
            "content-security-policy",
            "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'",
        ),
    ] {
        resp.headers_mut().insert(k, HeaderValue::from_static(v));
    }
    resp
}

#[derive(Deserialize)]
struct Login {
    token: String,
}

async fn login(State(app): S, h: HeaderMap, Json(q): Json<Login>) -> Result<Response, ApiError> {
    if !app.is_token(&q.token) {
        tokio::time::sleep(Duration::from_millis(500)).await;
        return Err(ApiError(StatusCode::UNAUTHORIZED, "wrong token".into()));
    }
    let secure = if app.public_url(&h).starts_with("https://") { "; Secure" } else { "" };
    let c = format!("{COOKIE}={}; Path=/; Max-Age=2592000; HttpOnly; SameSite=Strict{secure}", app.cookie());
    Ok(([(header::SET_COOKIE, c)], Json(json!({"ok": true}))).into_response())
}

async fn logout() -> Response {
    let c = format!("{COOKIE}=; Path=/; Max-Age=0; HttpOnly; SameSite=Strict");
    ([(header::SET_COOKIE, c)], Json(json!({"ok": true}))).into_response()
}

async fn me(State(app): S) -> Json<Value> {
    Json(json!({"model": app.harness.llm.model, "llm": app.harness.llm.enabled(), "public_recipes": app.public_recipes}))
}

async fn targets(State(app): S) -> Json<Value> {
    let view = |t: &Target| json!({"id": t.id, "release": t.release, "distro": t.distro, "arch": t.arch, "format": t.builder.format, "native": t.arch == native_arch(), "emulated": t.is_emulated()});
    Json(app.builds.targets.iter().map(view).collect())
}

#[derive(Serialize)]
struct PackageView {
    name: String,
    version: String,
    release: u32,
    summary: String,
    homepage: String,
    error: Option<String>,
    last_build: Option<Build>,
    published: Vec<Published>,
    manifest: String,
    /// Name -> base64 content.
    files: Files,
    license: String,
    /// What it does to a system, for a quick look.
    makes: Value,
    update: Option<Found>,
    /// The version it can move to.
    newer: Option<String>,
}

fn package_view(app: &App, name: &str) -> Result<PackageView, ApiError> {
    let manifest = app.store.manifest(name)?.ok_or_else(|| not_found("package"))?;
    let parsed = Manifest::parse(&manifest);
    let mut published: Vec<Published> = app.repo.list().into_values().flatten().filter(|p| p.recipe() == name).collect();
    published.sort_by(|a, b| (&a.target, &a.package).cmp(&(&b.target, &b.package)));
    let m = parsed.as_ref().ok();
    // A git source has no version until it is built.
    let built = app.builds.list(Some(name)).into_iter().map(|b| b.version).find(|v| !v.is_empty());
    Ok(PackageView {
        name: name.into(),
        version: m.map(|m| m.version.clone()).filter(|v| !v.is_empty()).or(built).unwrap_or_default(),
        release: m.map_or(0, |m| m.release),
        summary: m.map(|m| m.summary.clone()).unwrap_or_default(),
        homepage: m.map(|m| m.homepage.clone()).unwrap_or_default(),
        error: parsed.as_ref().err().map(|e| e.to_string()),
        last_build: app.builds.list(Some(name)).into_iter().find(|b| b.session.is_none()),
        published,
        manifest,
        files: app.store.files(name)?,
        update: app.updates.get(name),
        newer: m.and_then(|m| app.newer(m)).map(|v| v.label()),
        license: m.map(|m| m.license.clone()).unwrap_or_default(),
        makes: json!({
            "packages": m.map(|m| m.packages.iter().map(|p| p.name.as_str()).collect::<Vec<_>>()).unwrap_or_default(),
            "services": m.map(|m| m.services.iter().map(|s| s.unit.as_str()).collect::<Vec<_>>()).unwrap_or_default(),
            "users": m.map(|m| m.users.iter().map(|u| u.name.as_str()).collect::<Vec<_>>()).unwrap_or_default(),
            "setuid": m.map(|m| m.permissions.iter().filter(|p| p.mode.len() == 4).map(|p| p.path.as_str()).collect::<Vec<_>>()).unwrap_or_default(),
            "scripts": m.map(|m| m.scripts.all().into_iter().filter(|(_, s)| !s.is_empty()).map(|(n, _)| n).collect::<Vec<_>>()).unwrap_or_default(),
        }),
    })
}

async fn packages(State(app): S) -> Api<Vec<PackageView>> {
    let names = app.store.names()?;
    let views = names.iter().map(|n| {
        let mut v = package_view(&app, n)?;
        v.manifest.clear();
        v.files.clear();
        Ok(v)
    });
    Ok(Json(views.collect::<Result<_, ApiError>>()?))
}

async fn package(State(app): S, Path(name): Path<String>) -> Api<PackageView> {
    Ok(Json(package_view(&app, &name)?))
}

#[derive(Deserialize)]
struct Save {
    /// The text the edit started from.
    base: String,
    text: String,
}

async fn save_package(State(app): S, Path(name): Path<String>, Json(q): Json<Save>) -> Api {
    app.store.save_manifest(&name, &q.base, &q.text)?;
    ok()
}

#[derive(Deserialize)]
struct SaveFile {
    /// base64
    content: String,
}

async fn save_file(State(app): S, Path((name, file)): Path<(String, String)>, Json(q): Json<SaveFile>) -> Api {
    app.store.save_file(&name, &file, Some(&q.content))?;
    ok()
}

async fn delete_file(State(app): S, Path((name, file)): Path<(String, String)>) -> Api {
    app.store.save_file(&name, &file, None)?;
    ok()
}

async fn update_package(State(app): S, Path(name): Path<String>) -> Api {
    let m = Manifest::parse(&app.store.manifest(&name)?.ok_or_else(|| not_found("package"))?)?;
    let to = app.newer(&m).ok_or_else(|| anyhow!("{name} is up to date"))?;
    Ok(Json(json!(app.harness.start_update(&name, &to).await?)))
}

async fn check_updates(State(app): S) -> Api {
    app.look_for_updates().await?;
    ok()
}

/// What publishing a build, or else the saved recipe, would change for users.
async fn review(State(app): S, Path(name): Path<String>, Query(q): Query<BTreeMap<String, String>>) -> Api {
    let build = match q.get("build") {
        Some(id) => Some(app.builds.get(id).filter(|b| b.package == name).ok_or_else(|| not_found("build"))?),
        None => None,
    };
    let recipe = build.as_ref().map_or_else(|| app.store.recipe(&name), |b| Ok(b.recipe()))?;
    let m = Manifest::parse(&recipe.manifest)?;
    let published: Vec<Published> = app.repo.list().into_values().flatten().filter(|p| p.package == name).collect();
    let before = published.iter().max_by_key(|p| p.published_at).and_then(|p| app.builds.get(&p.build));
    let risks = match (&before, published.is_empty()) {
        (Some(b), _) => risks(&b.recipe(), &recipe),
        (None, true) => risks(&Recipe::default(), &recipe),
        (None, false) => vec!["The build that is published now was deleted, so the recipes cannot be compared".into()],
    };
    let version = |v: &str, release: u32, rebuild: u32| match rebuild {
        0 => format!("{v}-{release}"),
        n => format!("{v}-{release}, rebuild {n}"),
    };
    let targets: Vec<Value> = app
        .targets
        .iter()
        .filter(|t| t.takes(&m))
        .filter_map(|t| {
            let now = published.iter().find(|p| p.target == t.id);
            let to = match &build {
                Some(b) => b.targets.iter().find(|s| s.id == t.id).map(|s| version(&b.version, m.release, s.rebuild)),
                None if m.version.is_empty() => Some("newest commit".into()),
                None => Some(version(&m.version, m.release, app.repo.next_rebuild(t, &m))),
            };
            // Without a build the targets are not chosen yet, so only those that have the package.
            if to.is_none() || build.is_none() && now.is_none() {
                return None;
            }
            Some(json!({"id": t.id, "from": now.map(|p| version(&p.version, p.release, p.rebuild)), "to": to}))
        })
        .collect();
    Ok(Json(json!({"published": !published.is_empty(), "targets": targets, "risks": risks})))
}

async fn history(State(app): S, Path(name): Path<String>) -> Api {
    Ok(Json(json!(app.store.history(&name)?)))
}

async fn commit(State(app): S, Path(id): Path<String>) -> Api {
    Ok(Json(json!({"diff": app.store.show_commit(&id)?})))
}

/// Clone and fetch for anyone who may read the recipes, push with the admin token.
async fn recipes_git(State(app): S, Path(path): Path<String>, uri: Uri, method: Method, h: HeaderMap, body: Bytes) -> Response {
    let text = |n: &str| h.get(n).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    let query = uri.query().unwrap_or_default().to_string();
    if !["info/refs", "git-upload-pack", "git-receive-pack"].contains(&path.as_str())
        || path == "info/refs" && !query.starts_with("service=")
    {
        return not_found("file").into_response();
    }
    let admin = app.authorized(&h) || {
        // git asks for a name and a password; the password is the token.
        let decoded = text("authorization").strip_prefix("Basic ").and_then(|b| STANDARD.decode(b).ok());
        let pair = decoded.and_then(|b| String::from_utf8(b).ok()).unwrap_or_default();
        pair.split_once(':').is_some_and(|(_, password)| app.is_token(password))
    };
    let push = path == "git-receive-pack" || query == "service=git-receive-pack";
    if !admin && (push || !app.public_recipes) {
        let challenge = [(header::WWW_AUTHENTICATE, r#"Basic realm="packager, use the admin token as password""#)];
        return (StatusCode::UNAUTHORIZED, challenge, "authentication needed\n").into_response();
    }
    let request = HttpRequest {
        method: method.to_string(),
        path,
        query,
        content_type: text("content-type"),
        content_encoding: text("content-encoding"),
        protocol: text("git-protocol"),
        // The cookie alone must not allow a push: another site could trigger that.
        may_push: admin && h.contains_key(header::AUTHORIZATION),
        body: body.to_vec(),
    };
    let store = app.store.clone();
    match tokio::task::spawn_blocking(move || store.git_http(request)).await {
        Ok(Ok(r)) => {
            let mut resp = (StatusCode::from_u16(r.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), r.body).into_response();
            for (k, v) in r.headers {
                if let (Ok(k), Ok(v)) = (HeaderName::try_from(k), HeaderValue::try_from(v)) {
                    resp.headers_mut().insert(k, v);
                }
            }
            resp
        }
        Ok(Err(e)) => ApiError::from(e).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn overrides(State(app): S) -> Api {
    Ok(Json(json!({"text": app.store.overrides()?})))
}

async fn save_overrides(State(app): S, Json(q): Json<Save>) -> Api {
    app.store.save_overrides(&q.base, &q.text)?;
    ok()
}

async fn builds(State(app): S, Query(q): Query<BTreeMap<String, String>>) -> Json<Vec<Build>> {
    Json(app.builds.list(q.get("package").map(String::as_str)))
}

async fn build(State(app): S, Path(id): Path<String>) -> Api<Build> {
    app.builds.get(&id).map(Json).ok_or_else(|| not_found("build"))
}

#[derive(Deserialize)]
struct StartBuild {
    package: String,
    targets: Vec<String>,
    #[serde(default)]
    publish: bool,
}

async fn start_build(State(app): S, Json(q): Json<StartBuild>) -> Api<Build> {
    if q.targets.is_empty() {
        return Err(anyhow!("select at least one target").into());
    }
    let (recipe, commit) = app.store.recipe_at(&q.package)?;
    Ok(Json(app.builds.start(BuildRequest {
        recipe,
        commit: Some(commit),
        source_commit: None,
        targets: select(&app.builds.targets, &q.targets, &[])?,
        reason: "started by hand".into(),
        session: None,
        with: vec![],
        publish: q.publish,
        keep: None,
    })?))
}

async fn cancel(State(app): S, Path(id): Path<String>) -> Api {
    if !app.builds.cancel(&id) {
        return Err(anyhow!("the build is not running").into());
    }
    ok()
}

#[derive(Deserialize)]
struct Rerun {
    /// Keep the targets that passed, if the recipe has not changed since.
    failed: bool,
}

async fn rerun(State(app): S, Path(id): Path<String>, Json(q): Json<Rerun>) -> Api<Build> {
    let b = app.builds.get(&id).ok_or_else(|| not_found("build"))?;
    if !b.status.done() {
        return Err(anyhow!("the build is still running").into());
    }
    let old = b.recipe();
    let (recipe, commit) = if b.session.is_some() {
        (old.clone(), None)
    } else {
        let (r, c) = app.store.recipe_at(&b.package)?;
        (r, Some(c))
    };
    let names: Vec<String> = b.targets.iter().map(|t| t.id.clone()).collect();
    let keep = (q.failed && b.published_at.is_none() && recipe == old).then(|| b.clone());
    Ok(Json(app.builds.start(BuildRequest {
        recipe,
        commit,
        // Kept targets were built from this commit, so the others have to be too.
        source_commit: keep.as_ref().and_then(|k| k.source_commit.clone()),
        targets: select(&app.builds.targets, &names, &[])?,
        reason: format!("rerun of {}", b.id),
        session: b.session,
        with: b.with,
        publish: b.auto_publish,
        keep,
    })?))
}

async fn publish(State(app): S, Path(id): Path<String>) -> Api {
    // Finish even if the browser goes away.
    let builds = app.builds.clone();
    tokio::spawn(async move { builds.publish(&id).await }).await.context("publish")??;
    ok()
}

/// A log as plain text, or with ?follow=1 as server-sent events that keep up with it.
async fn log(
    State(app): S,
    Path((id, target)): Path<(String, String)>,
    Query(q): Query<BTreeMap<String, String>>,
    h: HeaderMap,
) -> Result<Response, ApiError> {
    let done = {
        let (app, id, target) = (app.clone(), id.clone(), target.clone());
        move || app.builds.get(&id)?.targets.into_iter().find(|t| t.id == target).map(|t| t.status.done())
    };
    if done().is_none() {
        return Err(not_found("log"));
    }
    let file = app.builds.log_path(&id, &target);
    if !q.contains_key("follow") {
        let b = tokio::fs::read(&file).await.unwrap_or_default();
        return Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], b).into_response());
    }
    // A reconnecting browser sends the last event id, which is the byte offset.
    let mut offset: u64 = h.get("last-event-id").and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(0);
    let stream = async_stream::stream! {
        loop {
            // Asked before reading, so nothing written in between is lost.
            let finished = done().unwrap_or(true);
            while let Ok(chunk) = read_at(&file, offset, 256 << 10) && !chunk.is_empty() {
                offset += chunk.len() as u64;
                // Base64, because a chunk can end inside a UTF-8 character.
                let data = STANDARD.encode(&chunk);
                yield Ok::<_, Infallible>(Event::default().id(offset.to_string()).data(data));
            }
            if finished {
                yield Ok(Event::default().event("end").data("end"));
                return;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    };
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()).into_response())
}

fn read_at(file: &FsPath, offset: u64, max: u64) -> std::io::Result<Vec<u8>> {
    let mut f = std::fs::File::open(file)?;
    f.seek(SeekFrom::Start(offset))?;
    let mut b = Vec::new();
    f.take(max).read_to_end(&mut b)?;
    Ok(b)
}

async fn sessions(State(app): S) -> Json<Value> {
    Json(json!(app.harness.list()))
}

#[derive(Deserialize)]
struct StartSession {
    kind: String,
    package: String,
    #[serde(default)]
    goal: String,
    #[serde(default)]
    build: Option<String>,
}

async fn start_session(State(app): S, Json(q): Json<StartSession>) -> Api {
    let s = match q.kind.as_str() {
        "import" => app.harness.start_import(&q.package, &q.goal)?,
        "tune" => app.harness.start_tune(&q.package, &q.goal, q.build.as_deref())?,
        _ => return Err(anyhow!("kind must be tune or import").into()),
    };
    Ok(Json(json!(s)))
}

async fn session(State(app): S, Path(id): Path<String>) -> Api {
    let s = app.harness.get(&id).ok_or_else(|| not_found("session"))?;
    // An update starts from the plain version bump, which nobody has to look at.
    let risks = if s.publish { s.held() } else { risks(&s.original(), &s.draft()) };
    let needs: Vec<Value> = app
        .harness
        .needs(&id)
        .iter()
        .map(|n| {
            json!({"id": n.id, "package": n.package, "status": n.status, "saved": n.saved, "needs_human": n.needs_human,
                "published": !app.builds.published_targets(&n.package).is_empty(), "risks": crate::agent::risks(&n.original(), &n.draft())})
        })
        .collect();
    Ok(Json(json!({"session": s, "risks": risks, "needs": needs, "unpublished": app.harness.unpublished(&id)})))
}

#[derive(Deserialize)]
struct Say {
    text: String,
}

async fn say(State(app): S, Path(id): Path<String>, Json(q): Json<Say>) -> Api {
    if q.text.trim().is_empty() {
        return Err(anyhow!("empty message").into());
    }
    app.harness.say(&id, q.text.trim())?;
    ok()
}

async fn session_action(State(app): S, Path((id, action)): Path<(String, String)>) -> Api {
    match action.as_str() {
        "stop" if app.harness.stop(&id) => {}
        "stop" => return Err(anyhow!("the session is not running").into()),
        "apply" => app.harness.apply(&id)?,
        "discard" => app.harness.discard(&id)?,
        "publish" => app.harness.publish_all(&id)?,
        _ => return Err(not_found("action")),
    }
    ok()
}

/// "debian-13" -> "Debian 13"
fn label(app: &App, release: &str) -> String {
    let own = app.targets.iter().find(|t| t.release == release || t.distro == release).map(|t| t.builder.label.as_str());
    if let Some(own) = own.filter(|l| !l.is_empty()) {
        return own.into();
    }
    let mut words = release.replacen('-', " ", 1);
    if let Some(first) = words.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    words
}

/// What the public may know about a package: only what is in the repositories.
fn catalog_entry(app: &App, name: &str, url: &str) -> Option<Value> {
    let published = app.repo.list();
    let of_package = |release: &str| published.get(release).into_iter().flatten().filter(|p| p.recipe() == name);
    let latest = published.values().flatten().filter(|p| p.recipe() == name).max_by_key(|p| p.published_at)?;
    let m = app.builds.get(&latest.build)?.parsed().ok()?;
    let mut releases: Vec<Value> = Vec::new();
    let mut distros: Vec<String> = Vec::new();
    for t in app.targets.iter() {
        if releases.iter().any(|r| r["release"] == t.release) {
            continue;
        }
        let files: Vec<&Published> = of_package(&t.release).collect();
        let Some(first) = files.first() else { continue };
        let arches: std::collections::BTreeSet<&str> =
            files.iter().filter_map(|p| Some(app.targets.iter().find(|t| t.id == p.target)?.arch.as_str())).collect();
        // Devel packages and the like, which people install by name when they need them.
        let extras: std::collections::BTreeSet<&str> = files.iter().map(|p| p.package.as_str()).filter(|n| *n != name).collect();
        let install = t.builder.setup_install.trim().replace("{package}", name).replace("{url}", url);
        push_new(&mut distros, label(app, &t.distro));
        releases.push(json!({
            "release": t.release, "label": label(app, &t.release), "install": install, "version": first.version,
            "arches": arches, "extras": extras,
        }));
    }
    let platforms: Vec<&str> = releases.iter().filter_map(|r| r["label"].as_str()).collect();
    Some(json!({
        "name": m.name, "version": m.version, "summary": m.summary, "description": m.description.trim(), "homepage": m.homepage,
        "license": m.license, "updated": latest.published_at, "distros": distros.join(", "), "platforms": platforms.join(", "),
        "releases": releases,
    }))
}

async fn catalog(State(app): S, h: HeaderMap) -> Json<Value> {
    let url = app.public_url(&h);
    let names: std::collections::BTreeSet<String> =
        app.repo.list().into_values().flatten().map(|p| p.recipe().to_string()).collect();
    let packages: Vec<Value> = names.iter().filter_map(|n| catalog_entry(&app, n, &url)).collect();
    Json(json!({"count": packages.len(), "packages": packages}))
}

async fn catalog_package(State(app): S, Path(name): Path<String>, h: HeaderMap) -> Api {
    catalog_entry(&app, &name, &app.public_url(&h)).map(Json).ok_or_else(|| not_found("package"))
}

/// How to add each repository that has something in it.
async fn catalog_setup(state: S, h: HeaderMap) -> Json<Value> {
    let app = state.0.clone();
    let Json(mut v) = repos(state, h).await;
    let mut out = Vec::new();
    for r in v["repos"].as_array().into_iter().flatten().filter(|r| r["packages"].as_array().is_some_and(|p| !p.is_empty())) {
        let release = r["release"].as_str().unwrap_or_default();
        out.push(json!({"release": release, "label": label(&app, release), "arches": r["arches"], "setup": r["setup"]}));
    }
    let platforms: Vec<&str> = out.iter().filter_map(|r| r["label"].as_str()).collect();
    Json(
        json!({"fingerprint": v["fingerprint"].take(), "key_url": v["key_url"].take(), "platforms": platforms.join(", "), "repos": out}),
    )
}

async fn repos(State(app): S, h: HeaderMap) -> Json<Value> {
    let url = app.public_url(&h);
    let published = app.repo.list();
    let mut views: Vec<Value> = Vec::new();
    for t in app.targets.iter() {
        if let Some(v) = views.iter_mut().find(|v| v["release"] == t.release) {
            v["arches"].as_array_mut().into_iter().for_each(|a| a.push(json!(t.arch)));
            continue;
        }
        let fill =
            |s: &str| s.replace("{url}", &url).replace("{release}", &t.release).replace("{fingerprint}", &app.signer.fingerprint);
        views.push(json!({
            "release": t.release, "arches": [t.arch], "setup": fill(&t.builder.setup),
            "install": fill(t.builder.setup_install.trim()), "packages": published.get(&t.release).cloned().unwrap_or_default(),
        }));
    }
    Json(json!({"fingerprint": app.signer.fingerprint, "key_url": format!("{url}/key.asc"), "repos": views}))
}

/// Splits a dependency into its name and the rest: a version, or symbol versions.
fn split_dependency(d: &str) -> (&str, &str) {
    let at = if d.contains(".so") && d.contains('(') {
        d.find('(') // rpm: libc.so.6(GLIBC_2.38)(64bit)
    } else {
        d.find(" (").or_else(|| d.find('=')) // deb: libc6 (>= 2.38), pacman: libcap.so=2-64
    };
    at.map_or((d, ""), |i| (&d[..i], d[i..].trim_start_matches([' ', '='])))
}

/// Merges entries with the same name: rpm lists one per symbol version.
fn dependency_list<'d>(deps: impl IntoIterator<Item = &'d str>) -> Value {
    let mut out: Vec<(&str, Vec<&str>)> = Vec::new();
    for (name, detail) in deps.into_iter().filter(|d| !d.starts_with("rtld(")).map(split_dependency) {
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some((_, details)) => details.push(detail),
            None => out.push((name, vec![detail])),
        }
    }
    out.into_iter()
        .map(|(name, details)| {
            let shown = match details[..] {
                [one] if !one.starts_with('(') || one.starts_with("(>") || one.starts_with("(<") || one.starts_with("(=") => one,
                _ if name.contains(".so") => "",
                _ => details[0],
            };
            json!({"name": name, "detail": shown})
        })
        .collect()
}

/// What the packages of one repository need, from the build that made them.
async fn dependencies(State(app): S, Path(release): Path<String>) -> Api {
    let targets: Vec<&Target> = app.targets.iter().filter(|t| t.release == release).collect();
    if targets.is_empty() {
        return Err(not_found("repository"));
    }
    let published = app.repo.list().remove(&release).unwrap_or_default();
    let names: std::collections::BTreeSet<&str> = published.iter().map(|p| p.package.as_str()).collect();
    let mut packages = Vec::new();
    for name in names {
        // Architectures hardly differ in this, so one of them stands for all.
        let has = |t: &&&Target| published.iter().any(|p| p.package == name && p.target == t.id);
        let Some(t) = prefer_native(targets.iter().filter(has).copied()) else { continue };
        let Some(p) = published.iter().find(|p| p.package == name && p.target == t.id) else { continue };
        let build = app.builds.get(&p.build);
        let result = build.and_then(|b| b.targets.into_iter().find(|s| s.id == t.id)?.result);
        let (Some(r), Some(o)) = (result, app.builds.output(p)) else { continue };
        let mut by_package: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (capability, package) in &r.build_deps {
            by_package.entry(package).or_default().push(capability);
        }
        let build: Value = by_package.into_iter().map(|(n, c)| json!({"name": n, "detail": c.join(", ")})).collect();
        let list = |v: &[String]| dependency_list(v.iter().map(String::as_str));
        packages.push(json!({
            "name": name, "version": p.version, "target": t.id, "recipe": p.recipe(), "runtime": list(&o.requires),
            "recommends": list(&o.recommends), "suggests": list(&o.suggests), "build": build,
        }));
    }
    Ok(Json(json!({"release": release, "packages": packages})))
}

async fn known(State(app): S) -> Json<Value> {
    let distros: std::collections::BTreeSet<&str> = app.targets.iter().map(|t| t.distro.as_str()).collect();
    Json(json!({"distros": distros, "rows": app.builds.known.rows(&app.targets)}))
}

async fn recheck(State(app): S) -> Api {
    app.recheck.notify_one();
    ok()
}

async fn key(State(app): S) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "application/pgp-keys")], app.signer.public.clone())
}

/// Streams a repository file. Metadata must not be cached next to newer signatures.
async fn repo_file(State(app): S, Path(path): Path<String>) -> Result<Response, ApiError> {
    let plain = |c: &str| !c.is_empty() && c != "." && c != ".." && !c.contains(['\\', '\0']);
    if !path.split('/').all(plain) {
        return Err(not_found("file"));
    }
    let file: PathBuf = app.repo.live().join(&path);
    let f = tokio::fs::File::open(&file).await.map_err(|_| not_found("file"))?;
    let meta = f.metadata().await.map_err(|_| not_found("file"))?;
    if !meta.is_file() {
        return Err(not_found("file"));
    }
    let body = Body::from_stream(tokio_util::io::ReaderStream::new(f));
    let headers = [
        (header::CONTENT_TYPE, "application/octet-stream".to_string()),
        (header::CONTENT_LENGTH, meta.len().to_string()),
        (header::CACHE_CONTROL, "no-cache".to_string()),
    ];
    Ok((headers, body).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependencies_of_every_format() {
        let show = |v: &[&str]| dependency_list(v.iter().copied()).to_string();
        assert_eq!(
            show(&["libc.so.6()(64bit)", "libc.so.6(GLIBC_2.38)(64bit)", "rtld(GNU_HASH)"]),
            r#"[{"detail":"","name":"libc.so.6"}]"#
        );
        assert_eq!(show(&["libc6 (>= 2.38)"]), r#"[{"detail":"(>= 2.38)","name":"libc6"}]"#);
        assert_eq!(show(&["libcap.so=2-64", "glibc"]), r#"[{"detail":"2-64","name":"libcap.so"},{"detail":"","name":"glibc"}]"#);
    }
}
