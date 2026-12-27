//! The local bridge the browser extension talks to.
//!
//! It listens on 127.0.0.1 only and accepts downloads solely from the paired extension:
//! browsers attach an `Origin` header that web pages cannot forge, so a random website can
//! never push files onto this machine through the bridge.

use crate::config::APP_VERSION;
use crate::engine::{AddRequest, Manager};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use serde::Deserialize;
use serde_json::json;
use std::io::{Read, Write};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DownloadBody {
    url: String,
    #[serde(default)]
    filename: Option<String>,
    #[serde(default)]
    referrer: Option<String>,
    #[serde(default)]
    cookies: Option<String>,
    #[serde(default)]
    user_agent: Option<String>,
    #[serde(default)]
    file_size: Option<i64>,
    #[serde(default)]
    mime: Option<String>,
    /// Check that the app can really fetch the file before the browser lets go of it.
    #[serde(default)]
    verify: bool,
}

enum Caller {
    /// A browser extension, with its ID.
    Extension(String),
    /// No Origin header: a local program, not a browser page.
    Local,
    /// A web page. Never trusted.
    Web,
}

fn caller(headers: &HeaderMap) -> Caller {
    match headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        None => Caller::Local,
        Some(origin) => match origin.strip_prefix("chrome-extension://") {
            Some(id) => Caller::Extension(id.trim_end_matches('/').to_ascii_lowercase()),
            None => Caller::Web,
        },
    }
}

/// Reject requests that reached us through a foreign host name (DNS rebinding).
fn host_ok(headers: &HeaderMap) -> bool {
    match headers.get(header::HOST).and_then(|v| v.to_str().ok()) {
        Some(host) => {
            let name = host.rsplit_once(':').map_or(host, |(h, _)| h);
            name == "127.0.0.1" || name == "localhost"
        }
        None => false,
    }
}

fn extension_allowed(mgr: &Manager, id: &str) -> bool {
    let s = mgr.settings.read();
    s.allow_any_extension || s.allowed_extension_ids.iter().any(|a| a == id)
}

fn cors(mut resp: Response, headers: &HeaderMap) -> Response {
    if let (Caller::Extension(_), Some(origin)) = (caller(headers), headers.get(header::ORIGIN)) {
        let h = resp.headers_mut();
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin.clone());
        h.insert(header::VARY, HeaderValue::from_static("Origin"));
        h.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST, OPTIONS"));
        h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("content-type"));
        h.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
        h.insert("access-control-allow-private-network", HeaderValue::from_static("true"));
    }
    resp
}

fn reply(status: StatusCode, body: serde_json::Value, headers: &HeaderMap) -> Response {
    cors((status, axum::Json(body)).into_response(), headers)
}

async fn preflight(headers: HeaderMap) -> Response {
    cors(StatusCode::NO_CONTENT.into_response(), &headers)
}

/// How the app names itself to the extension.
const APP_ID: &str = "downdraft";
/// Until 1.1 the app was called Slipstream. An extension from then stays loaded in Chrome until
/// the browser restarts, and keeps asking for the app by that name on the /v1 routes.
const LEGACY_APP_ID: &str = "slipstream";

async fn ping(State(mgr): State<Arc<Manager>>, headers: HeaderMap) -> Response {
    ping_as(APP_ID, &mgr, &headers)
}

async fn ping_legacy(State(mgr): State<Arc<Manager>>, headers: HeaderMap) -> Response {
    ping_as(LEGACY_APP_ID, &mgr, &headers)
}

fn ping_as(app_id: &str, mgr: &Arc<Manager>, headers: &HeaderMap) -> Response {
    if !host_ok(headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut body = json!({ "app": app_id, "version": APP_VERSION, "ok": true });
    if let Caller::Extension(id) = caller(headers) {
        let paired = extension_allowed(mgr, &id);
        body["paired"] = json!(paired);
        if paired {
            let first = mgr.bridge.lock().last_seen.replace(Instant::now()).is_none();
            if first {
                let which = if app_id == LEGACY_APP_ID { "still the version from before the rename" } else { "current version" };
                crate::applog::line(format!("browser extension {id} connected ({which})"));
            }
            mgr.request_repaint();
        }
    }
    reply(StatusCode::OK, body, headers)
}

async fn download(State(mgr): State<Arc<Manager>>, headers: HeaderMap, body: Bytes) -> Response {
    if !host_ok(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let id = match caller(&headers) {
        Caller::Extension(id) => id,
        // Only the browser extension may hand over downloads.
        Caller::Local | Caller::Web => return StatusCode::FORBIDDEN.into_response(),
    };
    if !extension_allowed(&mgr, &id) {
        return reply(
            StatusCode::FORBIDDEN,
            json!({ "ok": false, "error": format!("Extension {id} is not paired with Downdraft. Add its ID in Settings → Browser.") }),
            &headers,
        );
    }
    mgr.bridge.lock().last_seen = Some(Instant::now());

    let Ok(body) = serde_json::from_slice::<DownloadBody>(&body) else {
        return reply(StatusCode::BAD_REQUEST, json!({ "ok": false, "error": "Malformed request." }), &headers);
    };
    if !crate::util::looks_like_url(&body.url) {
        return reply(
            StatusCode::OK,
            json!({ "ok": false, "error": "Only http and https links can be downloaded." }),
            &headers,
        );
    }

    let req = AddRequest {
        url: body.url,
        file_name: body.filename.filter(|n| !n.trim().is_empty()),
        dir: None,
        referrer: body.referrer.filter(|r| r.starts_with("http")),
        cookies: body.cookies.filter(|c| !c.is_empty()),
        user_agent: body.user_agent.filter(|u| !u.is_empty()),
        connections: None,
        from_browser: true,
    };

    if body.verify {
        let size = body.file_size.filter(|s| *s > 0).map(|s| s as u64);
        if let Err(error) = mgr.preflight(&req, size, body.mime.as_deref()).await {
            return reply(StatusCode::OK, json!({ "ok": false, "error": error }), &headers);
        }
    }

    let focus = mgr.settings.read().focus_on_capture;
    let id = mgr.add(req);
    if focus {
        mgr.focus_requested.store(true, Ordering::Relaxed);
        mgr.request_repaint();
    }
    reply(StatusCode::OK, json!({ "ok": true, "id": id }), &headers)
}

/// A second copy of the app asks the running one to come to the front.
async fn focus(State(mgr): State<Arc<Manager>>, headers: HeaderMap) -> Response {
    focus_as(APP_ID, &mgr, &headers)
}

async fn focus_legacy(State(mgr): State<Arc<Manager>>, headers: HeaderMap) -> Response {
    focus_as(LEGACY_APP_ID, &mgr, &headers)
}

fn focus_as(app_id: &str, mgr: &Arc<Manager>, headers: &HeaderMap) -> Response {
    if !host_ok(headers) || matches!(caller(headers), Caller::Web) {
        return StatusCode::FORBIDDEN.into_response();
    }
    mgr.focus_requested.store(true, Ordering::Relaxed);
    mgr.request_repaint();
    reply(StatusCode::OK, json!({ "app": app_id, "ok": true }), headers)
}

async fn fallback(method: Method, headers: HeaderMap) -> Response {
    if method == Method::OPTIONS {
        return preflight(headers).await;
    }
    StatusCode::NOT_FOUND.into_response()
}

pub async fn serve(listener: std::net::TcpListener, mgr: Arc<Manager>) {
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let listener = match listener
        .set_nonblocking(true)
        .and_then(|_| tokio::net::TcpListener::from_std(listener))
    {
        Ok(l) => l,
        Err(e) => {
            *mgr.bridge.lock() =
                crate::engine::BridgeStatus { listening: false, port, error: Some(e.to_string()), last_seen: None };
            return;
        }
    };
    {
        let mut b = mgr.bridge.lock();
        b.listening = true;
        b.port = port;
        b.error = None;
    }
    let app = Router::new()
        // POST as well: Chrome only attaches the Origin header (which identifies the extension)
        // to non-GET requests coming from a service worker.
        .route("/v2/ping", get(ping).post(ping))
        .route("/v2/download", post(download))
        .route("/v2/focus", post(focus))
        // The routes of the extension from before the rename (see LEGACY_APP_ID).
        .route("/v1/ping", get(ping_legacy).post(ping_legacy))
        .route("/v1/download", post(download))
        .route("/v1/focus", post(focus_legacy))
        .fallback(fallback)
        .with_state(mgr.clone());
    if let Err(e) = axum::serve(listener, app).await {
        let mut b = mgr.bridge.lock();
        b.listening = false;
        b.error = Some(e.to_string());
    }
}

/// If another copy of the app already owns the port, ask it to show its window.
/// Returns true when that worked (the caller should then exit).
pub fn poke_running_instance(port: u16) -> bool {
    // A copy from before the rename answers on /v1 under its old name.
    poke(port, "/v2/focus", APP_ID) || poke(port, "/v1/focus", LEGACY_APP_ID)
}

fn poke(port: u16, path: &str, app_id: &str) -> bool {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(800)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(1500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(1500)));
    let request =
        format!("POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut response = String::new();
    let _ = stream.read_to_string(&mut response);
    response.contains(&format!("\"{app_id}\""))
}
