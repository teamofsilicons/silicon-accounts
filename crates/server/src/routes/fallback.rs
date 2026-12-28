//! Requests no route matched: a redirect to the one address of a path with too many slashes, and a
//! JSON 404 for everything else. This service is the API only; the pages are on the account
//! site (`ACCOUNTS_PUBLIC_URL`).

use accounts_core::{ApiError, AppState};
use axum::extract::{Request, State};
use axum::http::Method;
use axum::response::{IntoResponse, Redirect, Response};

use crate::paths;

/// 404 `route_not_found` for an unknown endpoint.
pub fn route_not_found(method: &Method, path: &str, docs_url: &str) -> ApiError {
    ApiError::not_found(
        "route_not_found",
        format!("There is no endpoint {method} {path} in Silicon Accounts."),
    )
    .hint(format!("Check the method and the path: the API lives at the backend root and /.well-known (it also answers /healthz and /readyz). GET /v1/meta describes this server; the API reference is at {docs_url}."))
}

/// The router's fallback.
pub async fn fallback(State(state): State<AppState>, req: Request) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    if let Some(mut location) = paths::one_address(&path) {
        if let Some(query) = req.uri().query() {
            location = format!("{location}?{query}");
        }
        return Redirect::permanent(&location).into_response();
    }
    if paths::is_api_path(&path) {
        return route_not_found(&method, &path, &state.settings.docs_url).into_response();
    }
    ApiError::not_found(
        "route_not_found",
        format!(
            "There is no endpoint {method} {path}: this address serves the API only, not pages."
        ),
    )
    .hint(format!(
        "Open the account site at {}, or call an endpoint at the backend root.",
        state.settings.public_url
    ))
    .into_response()
}
