//! `serve`: the Silicon Accounts HTTP service (also the program `accounts-api`).
//!
//! Reads the ACCOUNTS_* settings (and `.env` outside production; every problem is reported at
//! once), connects to Postgres, refuses a database with pending migrations, loads the phone-number
//! metadata and the identity-token key, starts the background tasks when ACCOUNTS_WORKER_ENABLED,
//! and serves on ACCOUNTS_BIND_ADDR until Ctrl-C / SIGTERM. [`crate::migrate`]
//! prepares the database once, before new copies start; the start itself changes nothing, unless the
//! data was moved to another Postgres in between ([`accounts_core::repo::feed`]).
//!
//! **Stopping.** Several copies run behind a load balancer. At once, `/readyz` answers 503, event
//! streams end with `server_restarting` (clients reconnect elsewhere with Last-Event-ID), and the
//! background tasks stop claiming work and finish what they have in flight. After SIGTERM, new
//! requests are still answered for [`LEAVE`], while the load balancer notices and sends them to another copy. Then the
//! service stops accepting connections and lets running requests finish. All of it takes at most
//! [`STOP_TIMEOUT`]; a send cut off by it is retried by another copy once its 60 s claim ends.
//!
//! Exit codes: 0 clean shutdown, 1 runtime failure (database, port), 2 invalid configuration.

use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::Duration;

use crate::BackgroundTasks;
use accounts_core::secrecy::ExposeSecret;
use accounts_core::{AppState, Settings};
use tokio::sync::watch;

/// The whole stop: running requests, the worker's sends and all. Pods get 30 s before they are
/// killed (`stop_seconds` in deploy/pod.yaml).
const STOP_TIMEOUT: Duration = Duration::from_secs(25);
/// How long new requests are still answered after `/readyz` said 503. A load balancer needs a
/// moment to notice; until then it keeps sending requests here, and refusing them would fail them.
const LEAVE: Duration = Duration::from_secs(5);
/// How long the worker may take to finish the sends in flight: one send takes at most its 10 s
/// HTTP timeout, plus a little database time, so 20 s covers it with room to spare.
const WORKER_GRACE: Duration = Duration::from_secs(20);

/// Reads the settings, serves until Ctrl-C or SIGTERM, and returns the exit code.
pub fn main() -> ExitCode {
    match start() {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, message)) => {
            tracing::error!("{message}");
            eprintln!("{message}");
            ExitCode::from(code)
        }
    }
}

fn start() -> Result<(), (u8, String)> {
    let settings = Settings::from_env().map_err(|e| {
        (
            2,
            format!("{e}hint: fix the variables above (see .env.example for every variable and its default)."),
        )
    })?;
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(settings.server_threads)
        .enable_all()
        .build()
        .map_err(|e| {
            (
                1,
                format!("error: could not start the server's threads: {e}"),
            )
        })?
        .block_on(run(settings))
}

async fn run(settings: Settings) -> Result<(), (u8, String)> {
    accounts_core::logging::init_logging(&settings);
    for var in accounts_core::config::retired_variables_set(|k| std::env::var(k).ok()) {
        tracing::warn!(
            variable = var,
            "{var} is set but no longer read; remove it, or use its new name (.env.example lists every variable)"
        );
    }
    if settings.environment.is_production() {
        for (var, effect) in accounts_core::config::missing_in_production(|k| std::env::var(k).ok())
        {
            tracing::warn!(variable = var, "{var} is not set: {effect}");
        }
    }
    let db_url = crate::redact_database_url(settings.database_url.expose_secret());
    let pool = accounts_core::db::connect(&settings).await.map_err(|e| {
        (
            1,
            format!(
                "error: could not connect to the database at {db_url}: {e}\nhint: start Postgres (scripts/dev-db.sh) or fix ACCOUNTS_DATABASE_URL."
            ),
        )
    })?;
    let pending = accounts_core::db::pending_migrations(&pool)
        .await
        .map_err(|e| {
            (
                1,
                format!("error: could not read the migration state of {db_url}: {e}"),
            )
        })?;
    if !pending.is_empty() {
        let list: Vec<String> = pending
            .iter()
            .map(|m| format!("{:04} {}", m.version, m.description))
            .collect();
        return Err((
            1,
            format!(
                "error: the database at {db_url} is missing {} migration(s): {}\nhint: run `migrate` first (accounts-migrate on a server without containers).",
                pending.len(),
                list.join(", ")
            ),
        ));
    }
    // `migrate` does this too. Here for a database that was moved without a new version.
    match accounts_core::repo::feed::notice_move(&pool).await {
        Ok(None) => {}
        Ok(Some(era)) => {
            tracing::warn!(
                era,
                "the data came from another Postgres; event feeds go on in a new era"
            )
        }
        Err(e) => {
            return Err((
                1,
                format!("error: could not check the event feeds of {db_url}: {e}"),
            ));
        }
    }
    // The phone-number metadata loads on the first number parsed (about 1 s unoptimized, far longer
    // on a busy machine): load it before listening, so readiness means no request waits for it.
    if let Err(e) =
        tokio::task::spawn_blocking(accounts_core::normalize::warm_up_phone_metadata).await
    {
        tracing::warn!(error = %e, "loading the phone-number metadata at start-up failed; the first phone number will load it");
    }
    let bind_addr = settings.bind_addr;
    let worker_enabled = settings.worker_enabled;
    let state = AppState::new(settings, pool).map_err(|e| {
        (
            2,
            format!("error: {e}\nhint: check ACCOUNTS_TOKEN_PEPPER, ACCOUNTS_ENCRYPTION_KEYRING and ACCOUNTS_JWT_PRIVATE_KEY."),
        )
    })?;
    // The RS256 key of identity tokens: `migrate` made and stored it (sealed with the keyring).
    // Loaded here, so the JWKS carries it before the first request.
    match state.identity_signer().await {
        Ok(signer) => tracing::info!(kid = signer.kid(), "identity-token signing key ready"),
        Err(e) => tracing::error!(
            error = %e.message,
            "the identity-token signing key could not be loaded or made; identity tokens and the JWKS will try again on first use"
        ),
    }
    let listener = tokio::net::TcpListener::bind(bind_addr).await.map_err(|e| {
        (
            1,
            format!(
                "error: could not listen on {bind_addr}: {e}\nhint: another process may use the port; stop it or change ACCOUNTS_BIND_ADDR."
            ),
        )
    })?;
    let background = if worker_enabled {
        crate::spawn_background(&state)
    } else {
        BackgroundTasks::none()
    };
    let streams = crate::StreamHub::new();
    let app =
        crate::build_router_with_streams(state.clone(), crate::Policy::default(), streams.clone());
    tracing::info!(
        bind = %bind_addr,
        public_url = %state.settings.public_url,
        backend_url = %state.settings.backend_url,
        environment = %state.settings.environment,
        delivery = state.settings.delivery.as_str(),
        background_tasks = background.len(),
        "Silicon Accounts is listening"
    );

    // None while serving; then how long new requests are still answered.
    let (stop_tx, stop_rx) = watch::channel(None::<Duration>);
    tokio::spawn(async move {
        let signal = crate::shutdown_signal().await;
        // Event streams never end on their own: close them now so the drain doesn't wait on
        // them (clients reconnect elsewhere with Last-Event-ID). From now on /readyz answers 503.
        streams.close_all();
        let _ = stop_tx.send(Some(match signal {
            crate::StopSignal::Terminate => LEAVE,
            crate::StopSignal::Interrupt => Duration::ZERO,
        }));
    });
    let mut graceful_rx = stop_rx.clone();
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        let leave = match graceful_rx.wait_for(|stop| stop.is_some()).await {
            Ok(stop) => stop.unwrap_or_default(),
            Err(_) => Duration::ZERO,
        };
        tokio::time::sleep(leave).await;
    });
    let mut deadline_rx = stop_rx.clone();
    let deadline = async move {
        let _ = deadline_rx.wait_for(|stop| stop.is_some()).await;
        tokio::time::sleep(STOP_TIMEOUT).await;
    };
    let http = async move {
        tokio::select! {
            result = server.into_future() => result.map_err(|e| (1, format!("error: the server stopped: {e}"))),
            _ = deadline => {
                tracing::warn!(seconds = STOP_TIMEOUT.as_secs(), "requests were still running when the time to stop was up; stopping anyway");
                Ok(())
            }
        }
    };
    tokio::pin!(http);
    // The worker is told to stop as soon as shutdown starts, not after requests drained: it
    // stops claiming at once and finishes its sends while requests finish, so the whole stop
    // fits in STOP_TIMEOUT.
    let mut worker_rx = stop_rx;
    let served = tokio::select! {
        result = &mut http => {
            // The server ended without a stop signal (it failed): stop the worker too.
            background.shutdown(WORKER_GRACE).await;
            result
        }
        _ = worker_rx.wait_for(|stop| stop.is_some()) => {
            let (result, ()) = tokio::join!(&mut http, background.shutdown(WORKER_GRACE));
            result
        }
    };
    tracing::info!(clean = served.is_ok(), "Silicon Accounts stopped");
    served
}
