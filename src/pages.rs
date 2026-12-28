//! Serves the web app with its first page already filled in. web/routes.json is shared with
//! the browser: it says which API calls a page needs, and how to title and describe it.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

use axum::body::{Body, to_bytes};
use axum::extract::State;
use axum::http::{HeaderMap, Request, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use rust_embed::Embed;
use serde::Deserialize;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::server::{App, api};

#[derive(Embed)]
#[folder = "web/dist"]
#[allow_missing = true]
struct Web;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Route {
    path: String,
    #[serde(default)]
    public: bool,
    title: String,
    #[serde(default)]
    description: String,
    /// Name in the templates -> API path, with the route's parameters.
    #[serde(default)]
    data: BTreeMap<String, String>,
    links: Option<Links>,
}

/// Rows of a list in the data, rendered as links for clients that do not run scripts.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Links {
    each: String,
    href: String,
    text: String,
}

static ROUTES: LazyLock<BTreeMap<String, Route>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../web/routes.json")).expect("valid web/routes.json"));

const SITE: &str = "packager";

/// Matches a path like /packages/:name and returns its parameters, still percent-encoded.
fn matches<'p>(pattern: &str, path: &'p str) -> Option<BTreeMap<String, &'p str>> {
    let path = if path.len() > 1 { path.trim_end_matches('/') } else { path };
    let (want, have): (Vec<_>, Vec<_>) = (pattern.split('/').collect(), path.split('/').collect());
    if want.len() != have.len() {
        return None;
    }
    let mut params = BTreeMap::new();
    for (w, h) in want.into_iter().zip(have) {
        match w.strip_prefix(':') {
            Some(name) if !h.is_empty() => {
                params.insert(name.to_string(), h);
            }
            None if w == h => {}
            _ => return None,
        }
    }
    Some(params)
}

fn lookup<'v>(data: &'v Value, path: &str) -> &'v Value {
    path.split('.').fold(data, |v, key| &v[key])
}

/// Replaces {a.b} with text from the data. web/src/utils/routes does the same.
fn fill(template: &str, data: &Value) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        let Some((key, tail)) = after.split_once('}') else { break };
        out += before;
        match lookup(data, key) {
            Value::String(s) => out += s,
            Value::Null => {}
            v => out += &v.to_string(),
        }
        rest = tail;
    }
    out + rest
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Calls our own API in-process, with the visitor's own credentials.
async fn call(app: &Arc<App>, path: &str, headers: &HeaderMap) -> (StatusCode, Value) {
    let mut req = Request::builder().uri(path);
    for name in [header::COOKIE, header::HOST] {
        if let Some(v) = headers.get(&name) {
            req = req.header(name, v);
        }
    }
    let Ok(req) = req.body(Body::empty()) else { return (StatusCode::BAD_REQUEST, Value::Null) };
    let resp = match api(app.clone()).with_state(app.clone()).oneshot(req).await {
        Ok(r) => r,
        Err(e) => match e {},
    };
    let status = resp.status();
    let body = to_bytes(resp.into_body(), 32 << 20).await.unwrap_or_default();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

pub async fn page(State(app): State<Arc<App>>, uri: Uri, headers: HeaderMap) -> Response {
    let path = uri.path();
    let name = path.trim_start_matches('/');
    if let Some(f) = Web::get(name).filter(|_| !name.is_empty() && name != "index.html") {
        let mime = mime_guess::from_path(name).first_or_octet_stream().to_string();
        let cache = if name.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
        return ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, cache.into())], f.data.into_owned()).into_response();
    }
    let Some(index) = Web::get("index.html") else {
        return (StatusCode::NOT_FOUND, "the web UI is not built: run yarn build in web/").into_response();
    };
    let index = String::from_utf8_lossy(&index.data);
    let signed_in = app.authorized(&headers);
    let found = ROUTES.values().find_map(|r| Some((r, matches(&r.path, path)?)));

    let mut status = if found.is_some() { StatusCode::OK } else { StatusCode::NOT_FOUND };
    let mut data = json!({});
    // API path -> answer, so the browser can skip exactly these requests.
    let mut answers = json!({});
    if let Some((route, params)) = &found
        && (route.public || signed_in)
    {
        for (name, api_path) in &route.data {
            let api_path = params.iter().fold(api_path.clone(), |p, (k, v)| p.replace(&format!(":{k}"), v));
            let (code, answer) = call(&app, &api_path, &headers).await;
            if code.is_success() {
                data[name.as_str()] = answer.clone();
                answers[api_path] = answer;
            } else if code == StatusCode::NOT_FOUND {
                status = code;
            }
        }
    }
    let visible = found.as_ref().map(|(r, _)| *r).filter(|_| status.is_success());
    let html =
        render(&index, visible, &data, &json!({"signed_in": signed_in, "answers": answers}), &app.public_url(&headers), path);
    let headers =
        [(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-store"), (header::VARY, "Cookie")];
    (status, headers, html).into_response()
}

fn render(index: &str, route: Option<&Route>, data: &Value, prefill: &Value, url: &str, path: &str) -> String {
    let title = route.map_or("Page not found".into(), |r| fill(&r.title, data));
    let mut head = format!("<title>{} | {SITE}</title>", escape(&title));
    let mut body = String::new();
    match route.filter(|r| r.public) {
        Some(r) => {
            let description = escape(&fill(&r.description, data));
            let canonical = escape(&format!("{url}{path}"));
            head += &format!(
                r#"<meta name="description" content="{description}"><link rel="canonical" href="{canonical}"><meta property="og:type" content="website"><meta property="og:site_name" content="{SITE}"><meta property="og:title" content="{}"><meta property="og:description" content="{description}"><meta property="og:url" content="{canonical}">"#,
                escape(&title)
            );
            body = format!("<main><h1>{}</h1><p>{description}</p>", escape(&title));
            if let Some(l) = &r.links {
                let rows = lookup(data, &l.each).as_array().into_iter().flatten();
                let items = rows.map(|row| {
                    format!(r#"<li><a href="{}">{}</a></li>"#, escape(&fill(&l.href, row)), escape(&fill(&l.text, row)))
                });
                body += &format!("<ul>{}</ul>", items.collect::<String>());
            }
            body += "</main>";
        }
        None => head += r#"<meta name="robots" content="noindex">"#,
    }
    // "<" could end the script element early; the escaped form is the same JSON.
    let prefill = prefill.to_string().replace('<', "\\u003c");
    let start = index.find("<title>").unwrap_or(0);
    let end = index.find("</title>").map_or(start, |i| i + "</title>".len());
    let app = format!(r#"<div id="app">{body}</div><script type="application/json" id="prefill">{prefill}</script>"#);
    format!("{}{head}{}", &index[..start], index[end..].replacen(r#"<div id="app"></div>"#, &app, 1))
}

pub async fn robots(State(app): State<Arc<App>>, headers: HeaderMap) -> String {
    format!(
        "User-agent: *\nDisallow: /admin\nDisallow: /api\nDisallow: /repo\nSitemap: {}/sitemap.xml\n",
        app.public_url(&headers)
    )
}

pub async fn sitemap(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let url = app.public_url(&headers);
    let (_, catalog) = call(&app, "/public/packages", &headers).await;
    let packages = catalog["packages"].as_array().cloned().unwrap_or_default();
    let mut paths = vec!["/".to_string(), "/setup".into()];
    paths.extend(packages.iter().filter_map(|p| Some(format!("/packages/{}", p["name"].as_str()?))));
    let entries: String = paths.iter().map(|p| format!("<url><loc>{}</loc></url>", escape(&format!("{url}{p}")))).collect();
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">{entries}</urlset>"#
    );
    ([(header::CONTENT_TYPE, "application/xml")], xml).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = r#"<head><title>x</title></head><body><div id="app"></div></body>"#;

    #[test]
    fn route_matching() {
        assert_eq!(matches("/packages/:name", "/packages/htop").unwrap()["name"], "htop");
        assert!(matches("/admin", "/admin/").is_some());
        assert!(matches("/", "/").is_some());
        for p in ["/packages", "/packages/", "/packages/a/b", "/x/htop"] {
            assert!(matches("/packages/:name", p).is_none(), "{p}");
        }
    }

    #[test]
    fn every_public_route_is_complete() {
        for (name, r) in ROUTES.iter().filter(|(_, r)| r.public) {
            assert!(!r.description.is_empty() && !r.path.starts_with("/admin"), "{name}");
            assert!(r.data.values().all(|p| p.starts_with("/public/")), "{name} would show private data");
        }
        assert!(ROUTES.values().filter(|r| !r.public).all(|r| r.path.starts_with("/admin")));
    }

    #[test]
    fn page_is_filled_and_escaped() {
        let data = json!({"catalog": {"count": 1, "packages": [{"name": "a", "version": "1", "summary": "<script>x</script>"}]}});
        let html = render(INDEX, ROUTES.get("catalog"), &data, &json!({"answers": data}), "https://p.example", "/");
        assert!(html.contains("with 1 packages") && html.contains(r#"<a href="/packages/a">a 1: &lt;script&gt;"#), "{html}");
        assert_eq!(html.matches("<script").count(), 1, "only the prefill block");
        assert!(html.contains(r#"rel="canonical" href="https://p.example/""#));
        let private = render(INDEX, ROUTES.get("builds"), &json!({}), &json!({}), "https://p.example", "/admin/builds");
        assert!(private.contains("noindex") && !private.contains("canonical"));
    }
}
