//! Endpoints owned by the server crate (02-api.md, marked [server]):
//!
//! | route | auth | |
//! |---|---|---|
//! | `GET /healthz`, `GET /health` | public | liveness: `200 ok`, and nothing else |
//! | `GET /readyz` | public | readiness: `200 {"database":"ok"}` or `503` |
//! | `GET /v1/meta` | public | service name, version, environment, URLs (public, Silicon Apps, docs, developer platform), providers, delivery |
//! | `POST /v1/reports` | optional session | bug report mailed to the report recipients |
//! | `GET /v1/dev/outbox` | public, dev only | messages recorded by the service (with OTP codes) |
//! | `GET /openapi.json`, `GET /v1/openapi.json` | public | the OpenAPI 3.1 document |
//! | `GET /.well-known/agent.json` | public | the A2A agent card |
//! | `GET /v1/capabilities` | public | what this deployment supports; `?require=` answers 200 or 422 |
//! | `GET /v1/internal/analytics` | app, Silicon Observatory only | counts of accounts, sign-ins, tokens, proofs and deliveries |
//! | `GET /v1/events/stream` | app | its event feeds as Server-Sent Events |
//! | `POST /v1/events/ack` | app | acknowledges what a feed's receiver has |
//!
//! Plus the fallback: JSON 404 for unknown API routes, the account site for everything else.
//! Silicon Accounts records no telemetry: `POST /v1/telemetry/events` is gone and answers 404.

use accounts_core::AppState;
use axum::Router;
use axum::routing::{get, post};

pub mod analytics;
pub mod dev;
pub mod discovery;
pub mod events;
pub mod fallback;
pub mod health;
pub mod reports;

/// The server crate's routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/healthz", get(health::healthz))
        .route("/health", get(health::healthz))
        .route("/readyz", get(health::readyz))
        .route("/v1/meta", get(health::meta))
        .route("/v1/reports", post(reports::create))
        .route("/v1/dev/outbox", get(dev::outbox))
        .route("/openapi.json", get(discovery::openapi))
        .route("/v1/openapi.json", get(discovery::openapi))
        .route("/.well-known/agent.json", get(discovery::agent_card))
        .route("/v1/capabilities", get(discovery::capabilities))
        .route("/v1/internal/analytics", get(analytics::read))
        .route("/v1/events/stream", get(events::stream))
        .route("/v1/events/ack", post(events::acknowledge))
}
