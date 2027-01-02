//! # silicon-accounts-server (`accounts_server`)
//!
//! Composes the Silicon Accounts service:
//!
//! - [`build_router`]: every feature crate's router (auth, oauth, account, silicons, apps,
//!   proofs, worker) plus the server's own endpoints ([`routes`]: health, meta, reports, dev
//!   outbox), the account site and its embed/SDK files ([`web`]), the fallback (JSON 404 for
//!   unknown API routes, the site for everything else), all wrapped in the middleware stack
//!   ([`middleware`]: request ids, logging, security headers, CORS, JSON errors, body limits,
//!   time budgets, panic recovery). Silicon Accounts records no telemetry.
//! - [`spawn_background`]: every crate's background tasks, with a graceful stop for the worker.
//! - [`serve`] and [`migrate`]: the two commands of the service, and [`correct_birth_date`], for
//!   support.
//! - [`first_party::sync_developer_app`]: when migrating, the stored redirect URI of the developer
//!   platform's first-party app follows `SILICON_DEVELOPERS_URL`.
//! - [`shutdown_signal`]: Ctrl-C / SIGTERM.
//!
//! The binaries live in `src/bin/`: `server` (every command in one, for the container
//! image), `accounts-api` and `accounts-migrate` (the same two on a server without containers) and
//! `accounts-seed` (loads the fake apps).

use accounts_core::AppState;
use axum::Router;

pub mod background;
pub mod correct_birth_date;
pub mod first_party;
pub mod middleware;
pub mod migrate;
pub mod paths;
pub mod routes;
pub mod serve;

pub use background::{BackgroundTasks, spawn_background};
pub use middleware::Policy;
pub use routes::events::StreamHub;

/// The complete service router with the standard [`Policy`].
pub fn build_router(state: AppState) -> Router {
    build_router_with(state, Policy::default())
}

/// The complete service router with a custom [`Policy`] (tests shorten time budgets).
pub fn build_router_with(state: AppState, policy: Policy) -> Router {
    build_router_with_streams(state, policy, StreamHub::new())
}

/// The complete service router whose event streams belong to `hub` (the binary ends them all
/// with [`StreamHub::close_all`] when it shuts down; tests shorten their timing).
pub fn build_router_with_streams(state: AppState, policy: Policy, hub: StreamHub) -> Router {
    let app = Router::new()
        .merge(accounts_auth::router())
        .merge(accounts_oauth::router())
        .merge(accounts_account::router())
        .merge(accounts_silicons::router())
        .merge(accounts_apps::router())
        .merge(accounts_proofs::router())
        .merge(accounts_worker::router())
        .merge(routes::router())
        .fallback(routes::fallback::fallback)
        .layer(axum::Extension(hub));
    middleware::apply(app, &state, policy).with_state(state)
}

/// What asked the service to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopSignal {
    /// Ctrl-C: a person at a terminal.
    Interrupt,
    /// SIGTERM: whatever runs the service. A load balancer may still be sending requests here.
    Terminate,
}

/// Resolves on Ctrl-C or SIGTERM.
pub async fn shutdown_signal() -> StopSignal {
    let ctrl_c = async {
        if let Err(e) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %e, "could not listen for Ctrl-C");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(e) => {
                tracing::error!(error = %e, "could not listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    let signal = tokio::select! {
        _ = ctrl_c => StopSignal::Interrupt,
        _ = terminate => StopSignal::Terminate,
    };
    tracing::info!("shutdown requested: finishing in-flight requests");
    signal
}

/// `postgres://role:***@host/db` — a database URL safe to print (the password is masked).
pub fn redact_database_url(raw: &str) -> String {
    match url::Url::parse(raw) {
        Ok(mut u) => {
            if u.password().is_some() {
                let _ = u.set_password(Some("***"));
            }
            u.to_string()
        }
        Err(_) => "<unparseable database URL>".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_passwords() {
        assert_eq!(
            redact_database_url("postgres://u:secret@h:5432/db"),
            "postgres://u:***@h:5432/db"
        );
        assert_eq!(
            redact_database_url("postgres://postgres@127.0.0.1:5444/x"),
            "postgres://postgres@127.0.0.1:5444/x"
        );
    }
}
