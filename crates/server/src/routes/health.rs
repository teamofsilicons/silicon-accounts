//! Liveness, readiness, service metadata and lightweight process metrics.

use std::collections::BTreeMap;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use accounts_core::http::Json;
use accounts_core::{AppState, PRODUCT_NAME, VERSION};
use axum::extract::{Extension, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{extract::Request, middleware::Next};
use serde::Serialize;
use serde_json::json;

use super::events::StreamHub;

struct Metrics {
    started: Instant,
    requests_total: AtomicU64,
    requests_by_endpoint: Mutex<BTreeMap<String, u64>>,
}

static METRICS: OnceLock<Metrics> = OnceLock::new();

fn metrics() -> &'static Metrics {
    METRICS.get_or_init(|| Metrics {
        started: Instant::now(),
        requests_total: AtomicU64::new(0),
        requests_by_endpoint: Mutex::new(BTreeMap::new()),
    })
}

/// Record a completed request, excluding all process probes.
pub fn record(endpoint: &str) {
    let path = endpoint.split_whitespace().nth(1).unwrap_or(endpoint);
    if matches!(path, "/health" | "/healthz" | "/readyz") {
        return;
    }
    let metrics = metrics();
    metrics.requests_total.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut by_endpoint) = metrics.requests_by_endpoint.lock() {
        *by_endpoint.entry(endpoint.to_string()).or_default() += 1;
    }
}

/// Existing observation middleware calls this to keep health accounting independent of handlers.
pub async fn count(req: Request, next: Next) -> Response {
    let method = req.method().to_string();
    let path = req.uri().path().to_string();
    let matched = req
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .map(|p| p.as_str().to_string())
        .unwrap_or(path.clone());
    let response = next.run(req).await;
    if !matches!(path.as_str(), "/health" | "/healthz" | "/readyz") {
        record(&format!("{method} {matched}"));
    }
    response
}

fn proc_bytes(name: &str) -> Option<u64> {
    let contents = std::fs::read_to_string("/proc/self/status").ok()?;
    contents.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        if key.trim() != name {
            return None;
        }
        value
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()
            .map(|v| v * 1024)
    })
}

fn memory() -> (Option<u64>, Option<u64>) {
    let used = proc_bytes("VmRSS");
    let total = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|contents| {
            contents.lines().find_map(|line| {
                let (key, value) = line.split_once(':')?;
                if key.trim() != "MemTotal" {
                    return None;
                }
                value
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()
                    .map(|v| v * 1024)
            })
        });
    (used, total)
}

fn storage() -> (Option<u64>, Option<u64>) {
    let output = Command::new("df").args(["-kP", "/"]).output().ok();
    let Some(output) = output else {
        return (None, None);
    };
    let text = String::from_utf8(output.stdout).ok();
    let Some(line) = text.and_then(|text| text.lines().nth(1).map(str::to_owned)) else {
        return (None, None);
    };
    let fields: Vec<_> = line.split_whitespace().collect();
    if fields.len() < 5 {
        return (None, None);
    }
    let total = fields[1].parse::<u64>().ok().map(|v| v * 1024);
    let used = fields[2].parse::<u64>().ok().map(|v| v * 1024);
    (used, total)
}

/// `GET /health`: a public, dependency-free process snapshot for load balancers and operators.
pub async fn health() -> Json<serde_json::Value> {
    let metrics = metrics();
    let (memory_used, memory_total) = memory();
    let (storage_used, storage_total) = storage();
    let requests_by_endpoint = metrics
        .requests_by_endpoint
        .lock()
        .map(|counts| counts.clone())
        .unwrap_or_default();
    Json(json!({
        "status": "ok",
        "service": PRODUCT_NAME,
        "uptime_seconds": metrics.started.elapsed().as_secs(),
        "memory": { "used_bytes": memory_used, "total_bytes": memory_total },
        "storage": { "used_bytes": storage_used, "total_bytes": storage_total },
        "requests_total": metrics.requests_total.load(Ordering::Relaxed),
        "requests_by_endpoint": requests_by_endpoint,
        "process": { "pid": std::process::id() },
    }))
}

/// `GET /healthz`: the process is up (no dependencies checked).
pub async fn healthz() -> Response {
    let mut r = (StatusCode::OK, "ok").into_response();
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// `GET /readyz`: `200 {"database":"ok"}` when Postgres answers, else `503` with the reason.
pub async fn readyz(
    State(state): State<AppState>,
    Extension(hub): Extension<StreamHub>,
) -> Response {
    if hub.is_closing() {
        let mut r = (StatusCode::SERVICE_UNAVAILABLE, Json(json!({
            "error": { "code": "server_stopping", "message": "This Silicon Accounts server is stopping and finishes the requests it has.", "hint": "Send the request again; another server answers it." }
        }))).into_response();
        r.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return r;
    }
    let mut r = match accounts_core::db::ping(&state.db).await {
        Ok(()) => (StatusCode::OK, Json(json!({ "database": "ok" }))).into_response(),
        Err(e) => {
            tracing::warn!(error = %e, "readiness check failed: the database did not answer");
            (StatusCode::SERVICE_UNAVAILABLE, Json(json!({
                "database": "unavailable",
                "error": { "code": "database_unavailable", "message": "Silicon Accounts can't reach its database, so it is not ready to serve requests.", "hint": "Check that Postgres is running and ACCOUNTS_DATABASE_URL points at it." }
            }))).into_response()
        }
    };
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// `GET /v1/meta` body.
#[derive(Debug, Clone, Serialize)]
pub struct Meta {
    pub name: &'static str,
    pub version: &'static str,
    pub environment: &'static str,
    pub public_url: String,
    pub backend_url: String,
    pub silicon_apps_url: String,
    pub docs_url: String,
    pub developer_url: String,
    pub organizations_url: String,
    pub providers: Providers,
    pub delivery: &'static str,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Providers {
    pub google: bool,
    pub apple: bool,
}

pub async fn meta(State(state): State<AppState>) -> Json<Meta> {
    let s = &state.settings;
    Json(Meta {
        name: PRODUCT_NAME,
        version: VERSION,
        environment: s.environment.as_str(),
        public_url: s.public_url.clone(),
        backend_url: s.backend_url.clone(),
        silicon_apps_url: s.silicon_apps_url.clone(),
        docs_url: s.docs_url.clone(),
        developer_url: s.developer_url.clone(),
        organizations_url: s.organizations_url.clone(),
        providers: Providers {
            google: s.google.managed_configured(),
            apple: s.apple.managed_configured(),
        },
        delivery: s.delivery.as_str(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excludes_health_probes_from_request_counts() {
        let before = metrics().requests_total.load(Ordering::Relaxed);
        record("GET /health");
        record("GET /healthz");
        record("GET /readyz");
        assert_eq!(metrics().requests_total.load(Ordering::Relaxed), before);
        let snapshot = metrics().requests_by_endpoint.lock().unwrap();
        assert!(!snapshot.contains_key("GET /health"));
        assert!(!snapshot.contains_key("GET /healthz"));
        assert!(!snapshot.contains_key("GET /readyz"));
    }
}
