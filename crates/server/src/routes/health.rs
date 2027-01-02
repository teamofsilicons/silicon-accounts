//! Liveness, readiness and service metadata.

use accounts_core::http::Json;
use accounts_core::{AppState, PRODUCT_NAME, VERSION};
use axum::extract::{Extension, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::json;

use super::events::StreamHub;

/// `GET /healthz` and `GET /health`: the process is up (no dependencies checked). Both are public, so
/// neither may ever answer counts, sizes or anything else about the server.
pub async fn healthz() -> Response {
    let mut r = (StatusCode::OK, "ok").into_response();
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// `GET /readyz`: `200 {"database":"ok"}` when Postgres answers, else `503` with the reason. A
/// server that was asked to stop answers `503` too, so the load balancer sends requests elsewhere.
pub async fn readyz(
    State(state): State<AppState>,
    Extension(hub): Extension<StreamHub>,
) -> Response {
    if hub.is_closing() {
        let mut r = (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "error": {
                    "code": "server_stopping",
                    "message": "This Silicon Accounts server is stopping and finishes the requests it has.",
                    "hint": "Send the request again; another server answers it."
                }
            })),
        )
            .into_response();
        r.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return r;
    }
    let mut r = match accounts_core::db::ping(&state.db).await {
        Ok(()) => (StatusCode::OK, Json(json!({ "database": "ok" }))).into_response(),
        Err(e) => {
            tracing::warn!(error = %e, "readiness check failed: the database did not answer");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({
                    "database": "unavailable",
                    "error": {
                        "code": "database_unavailable",
                        "message": "Silicon Accounts can't reach its database, so it is not ready to serve requests.",
                        "hint": "Check that Postgres is running and ACCOUNTS_DATABASE_URL points at it."
                    }
                })),
            )
                .into_response()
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
    /// The account site, where people open pages; also the token issuer.
    pub public_url: String,
    /// This service: every API call goes here.
    pub backend_url: String,
    pub silicon_apps_url: String,
    /// Where the published docs live (ACCOUNTS_DOCS_URL).
    pub docs_url: String,
    /// The developer platform, where apps' sign-in is set up (SILICON_DEVELOPERS_URL).
    pub developer_url: String,
    pub organizations_url: String,
    /// Where people write to us (ACCOUNTS_SUPPORT_EMAIL). Left out while there is no such address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub support_email: Option<String>,
    pub providers: Providers,
    pub delivery: &'static str,
}

/// Managed ("one click") sign-in providers configured on this deployment.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Providers {
    pub google: bool,
    pub apple: bool,
}

/// `GET /v1/meta`: what this deployment is and offers.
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
        support_email: s.support_email.clone(),
        providers: Providers {
            google: s.google.managed_configured(),
            apple: s.apple.managed_configured(),
        },
        delivery: s.delivery.as_str(),
    })
}
