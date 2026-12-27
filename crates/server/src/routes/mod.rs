//! Endpoints owned by the server crate (02-api.md, marked [server]):
//!
//! | route | auth | |
//! |---|---|---|
//! | `GET /healthz` | public | liveness: `200 ok` |
//! | `GET /readyz` | public | readiness: `200 {"database":"ok"}` or `503` |
//! | `GET /meta` | public | service name, version, environment, URLs (public, Silicon Apps, docs, developer platform), providers, delivery |
//! | `POST /reports` | optional session | bug report mailed to the report recipients |
//! | `GET /dev/outbox` | public, dev only | messages recorded by the service (with OTP codes) |
//! | `GET /openapi.json` | public | the OpenAPI 3.1 document |
//! | `GET /.well-known/agent.json` | public | the A2A agent card |
//! | `GET /capabilities` | public | what this deployment supports; `?require=` answers 200 or 422 |
//! | `GET /events/stream` | app, account or request token | account events as Server-Sent Events |
//!
//! Plus the fallback: JSON 404 for unknown API routes, the account site for everything else.
//! Silicon Accounts records no telemetry: `POST /telemetry/events` is gone and answers 404.

use accounts_core::AppState;
use axum::Router;
use axum::routing::{get, post};

pub mod dev;
pub mod discovery;
pub mod events;
pub mod fallback;
pub mod health;
pub mod reports;

/// The server crate's routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/health", get(health::health))
        .route("/healthz", get(health::healthz))
        .route("/readyz", get(health::readyz))
        .route("/meta", get(health::meta))
        .route("/reports", post(reports::create))
        .route("/dev/outbox", get(dev::outbox))
        .route("/openapi.json", get(discovery::openapi))
        .route("/.well-known/agent.json", get(discovery::agent_card))
        .route("/capabilities", get(discovery::capabilities))
        .route("/events/stream", get(events::stream))
}
