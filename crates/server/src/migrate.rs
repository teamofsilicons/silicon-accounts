//! `migrate`: everything a new version needs done once in the database before it serves (also the
//! program `accounts-migrate`).
//!
//! 1. Applies the embedded database migrations and reports every version. They only add things, so
//!    the version that is still serving keeps working.
//!    Then it notices data that came from another Postgres, so that event feeds go on there
//!    ([`accounts_core::repo::feed`]).
//! 2. The data steps, which need the service's settings (its keys): stored retry answers of proofs
//!    get their current names, the key that signs identity tokens is made when there is none, and the
//!    stored sign-in setup of the developer platform's app follows SILICON_DEVELOPERS_URL.
//!
//! Every step can run again, and two runs at the same time do no harm: Postgres advisory and row
//! locks let one do the work and the other find it done.
//!
//! Usage: `[--database-url <url>] [--check] [--schema-only]`. The URL comes from the flag, else
//! ACCOUNTS_DATABASE_URL (environment, or `.env` outside production), else the local dev database.
//! `--check` lists pending migrations and changes nothing (for deploy gates); `--schema-only` leaves
//! step 2 out. Those two read no other setting, so they work before the rest of the configuration
//! exists. Without them, invalid settings stop the command before it changes anything.
//!
//! Exit codes: 0 migrated (or nothing to do), 1 database or migration failure, 2 bad arguments or
//! settings, 3 `--check` found pending migrations.

use std::process::ExitCode;

use accounts_core::{AppState, Settings};

use crate::first_party::{DeveloperSync, sync_developer_app};

const DEFAULT_URL: &str = "postgres://postgres@127.0.0.1:5444/silicon_accounts";

const USAGE: &str = concat!(
    "migrate: apply Silicon Accounts database migrations and one-time data steps\n\n",
    "Usage: migrate [--database-url <url>] [--check] [--schema-only]\n\n",
    "  --database-url <url>  the database to migrate (default: ACCOUNTS_DATABASE_URL from the\n",
    "                        environment or .env, else postgres://postgres@127.0.0.1:5444/silicon_accounts)\n",
    "  --check               list pending migrations without applying them\n",
    "  --schema-only         apply the migrations, but not the data steps that need the settings\n\n",
    "Exit codes: 0 migrated or up to date, 1 database or migration failure, 2 bad arguments or\n",
    "settings, 3 --check found pending migrations."
);

struct Args {
    url: Option<String>,
    check: bool,
    schema_only: bool,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Option<Args>, String> {
    let mut args = args.into_iter();
    let mut parsed = Args {
        url: None,
        check: false,
        schema_only: false,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--check" => parsed.check = true,
            "--schema-only" => parsed.schema_only = true,
            "--database-url" => match args.next() {
                Some(v) => parsed.url = Some(v),
                None => return Err("--database-url needs a value".into()),
            },
            other => match other.strip_prefix("--database-url=") {
                Some(v) => parsed.url = Some(v.to_string()),
                None => return Err(format!("unknown argument '{other}'")),
            },
        }
    }
    Ok(Some(parsed))
}

/// Runs the command with its arguments (without the program's name) and returns the exit code.
pub fn main(args: impl IntoIterator<Item = String>) -> ExitCode {
    let args = match parse_args(args) {
        Ok(Some(a)) => a,
        Ok(None) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("error: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(run(args)),
        Err(e) => {
            eprintln!("error: could not start: {e}");
            ExitCode::from(1)
        }
    }
}

async fn run(args: Args) -> ExitCode {
    let production = std::env::var("ACCOUNTS_ENVIRONMENT")
        .is_ok_and(|v| v.trim().eq_ignore_ascii_case("production"));
    if !production {
        let _ = dotenvy::dotenv();
    }
    let url = args
        .url
        .or_else(|| {
            std::env::var("ACCOUNTS_DATABASE_URL")
                .ok()
                .filter(|v| !v.trim().is_empty())
        })
        .unwrap_or_else(|| DEFAULT_URL.to_string());
    let shown = crate::redact_database_url(&url);
    println!("accounts-migrate: database {shown}");
    // Read before anything changes, so that a wrong setting leaves the database as it was.
    let settings = if args.check || args.schema_only {
        None
    } else {
        match Settings::from_env() {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!(
                    "{e}hint: fix the variables above, or pass --schema-only to apply only the database migrations."
                );
                return ExitCode::from(2);
            }
        }
    };

    let pool = match accounts_core::db::connect_url(&url, 2).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!(
                "error: could not connect to {shown}: {e}\nhint: start Postgres (scripts/dev-db.sh) or pass the right --database-url."
            );
            return ExitCode::from(1);
        }
    };
    let pending = match accounts_core::db::pending_migrations(&pool).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: could not read the migration state of {shown}: {e}");
            pool.close().await;
            return ExitCode::from(1);
        }
    };
    if pending.is_empty() {
        println!("  pending: none");
    } else {
        for m in &pending {
            println!("  pending {:04} {}", m.version, m.description);
        }
    }
    if args.check {
        pool.close().await;
        return if pending.is_empty() {
            println!("accounts-migrate: up to date");
            ExitCode::SUCCESS
        } else {
            println!(
                "accounts-migrate: {} migration(s) pending; run accounts-migrate without --check to apply them",
                pending.len()
            );
            ExitCode::from(3)
        };
    }
    let code = match accounts_core::db::migrate(&pool).await {
        Ok(report) => {
            for m in &report.applied_now {
                println!("  applied {:04} {}", m.version, m.description);
            }
            if report.applied_now.is_empty() {
                println!("  nothing to apply: the database is up to date");
            }
            match report.applied_now.last().or(report.already_applied.last()) {
                Some(l) => println!(
                    "accounts-migrate: done; {} applied now, {} already applied, latest is {:04} {}",
                    report.applied_now.len(),
                    report.already_applied.len(),
                    l.version,
                    l.description
                ),
                None => println!("accounts-migrate: done; no migrations exist"),
            }
            match accounts_core::repo::feed::notice_move(&pool).await {
                Ok(None) => {}
                Ok(Some(era)) => println!(
                    "  the data came from another Postgres; event feeds go on in era {era}"
                ),
                Err(e) => {
                    eprintln!("error: could not check the event feeds of {shown}: {e}");
                    pool.close().await;
                    return ExitCode::from(1);
                }
            }
            match settings {
                None => ExitCode::SUCCESS,
                Some(settings) => match data_steps(settings, pool.clone()).await {
                    Ok(()) => ExitCode::SUCCESS,
                    Err((code, message)) => {
                        eprintln!("error: {message}");
                        ExitCode::from(code)
                    }
                },
            }
        }
        Err(e) => {
            eprintln!(
                "error: migrating {shown} failed: {e}\nhint: if a migration was edited after it was applied, restore it and add a new numbered migration instead."
            );
            ExitCode::from(1)
        }
    };
    pool.close().await;
    code
}

/// The steps after the schema. Each can run again; see the module docs.
async fn data_steps(settings: Settings, pool: sqlx::PgPool) -> Result<(), (u8, String)> {
    let state = AppState::new(settings, pool).map_err(|e| {
        (
            2,
            format!("{e}\nhint: check ACCOUNTS_TOKEN_PEPPER, ACCOUNTS_ENCRYPTION_KEYRING and ACCOUNTS_JWT_PRIVATE_KEY."),
        )
    })?;
    accounts_proofs::migration::migrate_retry_responses(&state)
        .await
        .map_err(|e| {
            (
                1,
                format!("the stored retry answers of proofs could not be updated: {e}"),
            )
        })?;
    println!("  retry answers of proofs: up to date");
    let signer = state.identity_signer().await.map_err(|e| {
        (
            1,
            format!(
                "the identity-token signing key could not be loaded or made: {}",
                e.message
            ),
        )
    })?;
    println!("  identity-token signing key: {}", signer.kid());
    match sync_developer_app(&state).await {
        Ok(DeveloperSync::Updated { version }) => println!(
            "  developer platform's redirect URI: now {} (version {version})",
            state.settings.developer_callback_url()
        ),
        Ok(DeveloperSync::Unchanged) => {
            println!("  developer platform's redirect URI: up to date");
        }
        Ok(DeveloperSync::Missing) => {
            return Err((1, "the first-party app 'developer' is missing, so the developer platform can't sign anyone in".into()));
        }
        Err(e) => {
            return Err((
                1,
                format!(
                    "the developer platform's stored sign-in setup could not follow SILICON_DEVELOPERS_URL: {e}"
                ),
            ));
        }
    }
    println!("accounts-migrate: data steps done");
    Ok(())
}
