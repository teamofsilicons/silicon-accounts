//! `silicon-accounts config …`.

use serde_json::{Value, json};

use crate::cli::{ConfigArgs, ConfigCommand};
use crate::ctx::{Ctx, validate_url};
use crate::error::{CliError, CliResult, EXIT_INVALID};
use crate::home;
use crate::output::{Outcome, kv};

pub async fn config(ctx: &Ctx, args: ConfigArgs) -> CliResult<Outcome> {
    match args.command {
        ConfigCommand::Home { dir, reset } => home_command(ctx, dir, reset),
        ConfigCommand::Get { key } => get(ctx, key.as_deref()),
        ConfigCommand::Set { key, value } => set(ctx, &key, &value),
        ConfigCommand::Unset { key } => unset(ctx, &key),
        ConfigCommand::Telemetry { .. } => Ok(telemetry_removed()),
    }
}

/// What `config telemetry …`, `config get|set|unset telemetry` say: kept so existing scripts
/// still succeed (exit 0) without touching any state.
const TELEMETRY_REMOVED: &str =
    "Telemetry was removed from Silicon Accounts; there is nothing to turn on or off.";

fn telemetry_removed() -> Outcome {
    Outcome::new(
        json!({ "telemetry": false, "message": TELEMETRY_REMOVED }),
        TELEMETRY_REMOVED,
    )
}

fn is_telemetry(key: &str) -> bool {
    key.trim().eq_ignore_ascii_case("telemetry")
}

fn overridden_notice(ctx: &Ctx) {
    if ctx.global.home.is_some() {
        ctx.out.notice(
            "Note: --home is set for this command and takes precedence over the configured home.",
        );
    } else if std::env::var_os("ACCOUNTS_HOME").is_some_and(|v| !v.is_empty()) {
        ctx.out
            .notice("Note: ACCOUNTS_HOME is set and takes precedence over the configured home.");
    }
}

fn home_command(ctx: &Ctx, dir: Option<std::path::PathBuf>, reset: bool) -> CliResult<Outcome> {
    let (base, _) = home::base_home()?;
    let pointer = home::pointer_path(&base);
    if reset {
        let removed = home::remove_file(&pointer)?;
        overridden_notice(ctx);
        let text = if removed {
            format!(
                "Forgot the configured home; the CLI now uses {} (from SILICON_HOME or ~).",
                base.display()
            )
        } else {
            format!("No home was configured; the CLI uses {}.", base.display())
        };
        return Ok(Outcome::new(
            json!({ "home": base.display().to_string(), "configured": false }),
            text,
        ));
    }
    let Some(dir) = dir else {
        let home = ctx.home()?;
        // Where the sign-in for the current backend is kept, signed in or not. None when the
        // address settings are wrong: this command must still show the home then.
        let session_file = ctx
            .saved("session.json")
            .ok()
            .map(|path| path.display().to_string());
        let mut rows = vec![
            ("home", home.dir.display().to_string()),
            ("source", home.source.describe()),
            ("state", home.state_dir().display().to_string()),
        ];
        if let Some(path) = &session_file {
            rows.push(("sign-in file", path.clone()));
        }
        return Ok(Outcome::new(
            json!({ "home": home.dir.display().to_string(), "source": home.source.key(), "state_dir": home.state_dir().display().to_string(), "session_file": session_file }),
            kv(&rows),
        )
        .next("silicon-accounts config home <dir>", "keep the CLI's files somewhere else"));
    };
    if let Err(why) = home::check_dir(&dir) {
        let hint = if why == "it does not exist" {
            format!(
                "Create it first (`mkdir -p {}`), then run this again.",
                dir.display()
            )
        } else {
            "Pass a directory (for example the folder that contains this file).".to_owned()
        };
        return Err(CliError::new(
            EXIT_INVALID,
            "not_a_directory",
            format!("not a directory: {} ({why})", dir.display()),
            hint,
        ));
    }
    let absolute = std::fs::canonicalize(&dir).map_err(|e| CliError::io("resolve", &dir, &e))?;
    home::ensure_private_dir(pointer.parent().unwrap_or(&base))?;
    home::write_private(&pointer, format!("{}\n", absolute.display()).as_bytes())?;
    overridden_notice(ctx);
    let state = absolute.join(home::STATE_DIR);
    Ok(Outcome::new(
        json!({ "home": absolute.display().to_string(), "configured": true, "pointer": pointer.display().to_string(), "state_dir": state.display().to_string() }),
        format!(
            "The CLI now keeps its files in {} (setting stored in {}).\nExisting sessions in the old home are not moved: sign in again, or copy session.json yourself.",
            state.display(),
            pointer.display()
        ),
    ))
}

const KEYS: &str = "accounts-backend-url, home, app";
const BACKEND_URL: &str = "accounts-backend-url";

/// `url` was the name before 0.9: it isn't taken, only answered.
fn unknown_key(key: &str, known: &str) -> CliError {
    if key == "url" {
        return CliError::invalid(
            "`url` is no longer used.",
            "Set the address of the Silicon Accounts backend with `silicon-accounts config set accounts-backend-url <url>`.",
        );
    }
    CliError::invalid(
        format!("`{key}` is not a setting."),
        format!("Settings: {known}."),
    )
}

fn get(ctx: &Ctx, key: Option<&str>) -> CliResult<Outcome> {
    if key.is_some_and(is_telemetry) {
        return Ok(telemetry_removed());
    }
    let (url, url_source) = ctx.backend_url()?;
    let home = ctx.home()?;
    let env_app = std::env::var("ACCOUNTS_APP_ID")
        .ok()
        .filter(|v| !v.trim().is_empty());
    let (app, app_source) = match (env_app, ctx.config()?.app.clone()) {
        (Some(app), _) => (Some(app), "env:ACCOUNTS_APP_ID"),
        (None, Some(app)) => (Some(app), "config"),
        (None, None) => (None, "unset"),
    };
    let session = ctx.load_session()?;
    let all = json!({
        BACKEND_URL: { "value": url, "source": url_source.key() },
        "home": { "value": home.dir.display().to_string(), "source": home.source.key(), "state_dir": home.state_dir().display().to_string() },
        "app": { "value": app, "source": app_source },
        "session": session.as_ref().map(|s| json!({ "id": s.account.id, "kind": s.kind.as_str(), "url": s.url })),
        "version": env!("CARGO_PKG_VERSION"),
    });
    if let Some(key) = key {
        let key = key.trim().to_ascii_lowercase();
        let Some(value) = all
            .get(&key)
            .filter(|_| [BACKEND_URL, "home", "app"].contains(&key.as_str()))
        else {
            return Err(unknown_key(&key, KEYS));
        };
        let text = match value.get("value") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(other) => other.to_string(),
        };
        return Ok(Outcome::new(value.clone(), text));
    }
    let text = kv(&[
        (BACKEND_URL, format!("{url}  (from {})", url_source.key())),
        (
            "home",
            format!("{}  (from {})", home.dir.display(), home.source.describe()),
        ),
        ("state dir", home.state_dir().display().to_string()),
        (
            "app",
            app.map(|a| format!("{a}  (from {app_source})"))
                .unwrap_or_else(|| "none".to_owned()),
        ),
        (
            "signed in",
            session
                .map(|s| format!("{} at {}", s.who(), s.url))
                .unwrap_or_else(|| "no".to_owned()),
        ),
        ("version", env!("CARGO_PKG_VERSION").to_owned()),
    ]);
    Ok(Outcome::new(all, text))
}

fn set(ctx: &Ctx, key: &str, value: &str) -> CliResult<Outcome> {
    if is_telemetry(key) {
        return Ok(telemetry_removed());
    }
    let mut config = ctx.config()?.clone();
    let key = key.trim().to_ascii_lowercase();
    let shown = match key.as_str() {
        BACKEND_URL => {
            let url = validate_url(value)?;
            config.accounts_backend_url = Some(url.clone());
            if std::env::var("SILICON_ACCOUNTS_BACKEND_URL").is_ok_and(|v| !v.trim().is_empty()) {
                ctx.out.notice("Note: SILICON_ACCOUNTS_BACKEND_URL is set and takes precedence over this setting.");
            }
            if !ctx.saved_for(&url, "session.json")?.exists() {
                ctx.out.notice(&format!(
                    "Note: you are not signed in at {url} yet; run `silicon-accounts login`."
                ));
            }
            url
        }
        "app" => {
            let app = value.trim().to_owned();
            ctx.app_path(&app)?;
            config.app = Some(app.clone());
            app
        }
        "home" => {
            return Err(CliError::invalid(
                "The home is not stored in config.json (config.json lives inside it).",
                "Use `silicon-accounts config home <dir>`.",
            ));
        }
        other => return Err(unknown_key(other, "accounts-backend-url, app")),
    };
    let path = ctx.save_config(&config)?;
    Ok(Outcome::new(
        json!({ "key": key, "value": shown, "file": path.display().to_string() }),
        format!("Set {key} = {shown} (in {}).", path.display()),
    ))
}

fn unset(ctx: &Ctx, key: &str) -> CliResult<Outcome> {
    if is_telemetry(key) {
        return Ok(telemetry_removed());
    }
    let mut config = ctx.config()?.clone();
    let key = key.trim().to_ascii_lowercase();
    match key.as_str() {
        BACKEND_URL => config.accounts_backend_url = None,
        "app" => config.app = None,
        "home" => {
            return Err(CliError::invalid(
                "The home is reset with `silicon-accounts config home --reset`.",
                "Run that instead.",
            ));
        }
        other => return Err(unknown_key(other, "accounts-backend-url, app")),
    }
    let path = ctx.save_config(&config)?;
    Ok(Outcome::new(
        json!({ "key": key, "unset": true }),
        format!(
            "Removed {key} from {}; the default applies again.",
            path.display()
        ),
    ))
}
