//! Per-invocation context: resolved home, settings, the client, the stored session (with
//! automatic refresh) and app credentials. The CLI records no telemetry.

use std::cell::OnceCell;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use silicon_accounts_client::{
    AccountKind, AccountsClient, AppClient, Me, TokenResponse, parse_flag,
};
use time::OffsetDateTime;
use url::Url;

use crate::cli::GlobalArgs;
use crate::endpoints::{ACCOUNTS_BACKEND, ACCOUNTS_SITE};
use crate::error::{CliError, CliResult, EXIT_AUTH, EXIT_INVALID};
use crate::home::{self, Home};
use crate::output::Output;

/// Refresh the access token when less than this is left.
const REFRESH_MARGIN: time::Duration = time::Duration::seconds(60);

/// `{home}/.accounts/config.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FileConfig {
    /// The Silicon Accounts backend (`silicon-accounts config set accounts-backend-url`).
    #[serde(
        default,
        rename = "accounts-backend-url",
        skip_serializing_if = "Option::is_none"
    )]
    pub accounts_backend_url: Option<String>,
    /// The address CLI 0.8 and older saved. Never used; kept so an older CLI still finds it.
    #[serde(default, rename = "url", skip_serializing_if = "Option::is_none")]
    pub old_url: Option<String>,
    /// Never read: Silicon Accounts records no telemetry. Written as `false` so an older
    /// silicon-accounts reading this home sends nothing either.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telemetry: Option<bool>,
    /// The app chosen with `silicon-accounts app use`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

/// `session.json` in the folder of its backend (see [`Ctx::saved`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredSession {
    /// The backend this session belongs to; its tokens are never sent anywhere else.
    pub url: String,
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub refresh_expires_at: Option<OffsetDateTime>,
    pub kind: AccountKind,
    pub account: StoredAccount,
    #[serde(with = "time::serde::rfc3339")]
    pub signed_in_at: OffsetDateTime,
    /// `device`, `email`, `phone`, `silicon_stk`, `silicon_key` or `federated`.
    #[serde(default)]
    pub method: String,
    /// For `federated`: where a fresh outside token comes from, so the CLI signs in again on
    /// its own when the sign-in ends with the outside token it came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub federation: Option<StoredFederation>,
}

/// How a federated session gets a fresh outside token: never the token itself.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredFederation {
    /// The Silicon's si:id.
    pub silicon: String,
    /// `github-actions`, `env:NAME` or `@path`.
    pub source: String,
    /// The audience asked for (`github-actions`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audience: Option<String>,
}

impl StoredFederation {
    /// The token source this describes.
    pub fn token_source(&self) -> Option<silicon_accounts_client::TokenSource> {
        use silicon_accounts_client::TokenSource;
        match self.source.as_str() {
            "github-actions" => Some(TokenSource::GithubActions {
                audience: self.audience.clone().unwrap_or_default(),
            }),
            other if other.starts_with("env:") || other.starts_with('@') => {
                Some(TokenSource::parse(other))
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredAccount {
    pub uuid: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub display_name: String,
}

impl StoredSession {
    fn needs_refresh(&self) -> bool {
        self.expires_at - OffsetDateTime::now_utc() < REFRESH_MARGIN
    }

    /// `si:scout` (or the uuid when the id is unknown).
    pub fn who(&self) -> &str {
        if self.account.id.is_empty() {
            &self.account.uuid
        } else {
            &self.account.id
        }
    }
}

/// `apps/<app_id>.json` in the folder of its backend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredApp {
    pub app_id: String,
    #[serde(default)]
    pub app_secret: Option<String>,
    /// The backend that issued the secret.
    pub url: String,
    #[serde(with = "time::serde::rfc3339")]
    pub saved_at: OffsetDateTime,
}

/// `{home}/.accounts/requests/<id>.json`: lets `silicon-accounts silicon request status` poll later.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredRequest {
    pub request_id: String,
    pub request_token: String,
    pub silicon_uuid: String,
    pub silicon_id: String,
    pub custodian: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    /// The backend the request was made at; its token is never sent anywhere else.
    pub url: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// `login-challenge.json` in the folder of its backend: a code sign-in waiting for its code.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredChallenge {
    pub challenge_id: String,
    /// The email or phone as typed (lowercased).
    pub contact: String,
    pub destination: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
}

/// Where the backend address came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressSource {
    Flag,
    Env,
    Config,
    Default,
}

impl AddressSource {
    pub fn key(self) -> &'static str {
        match self {
            Self::Flag => "flag",
            Self::Env => "env:SILICON_ACCOUNTS_BACKEND_URL",
            Self::Config => "config",
            Self::Default => "default",
        }
    }
}

/// One spelling per address, so a sign-in is found again however the address was typed.
fn normalize_url(url: &str) -> String {
    let url = url.trim();
    let parsed = Url::parse(url).map(String::from);
    parsed
        .as_deref()
        .unwrap_or(url)
        .trim_end_matches('/')
        .to_owned()
}

/// The folder name for a backend: `backend.accounts.teamofsilicons.com`. Anything but https
/// keeps its scheme, so two addresses never share a folder.
fn folder_name(url: &str) -> String {
    let name = url.strip_prefix("https://").unwrap_or(url);
    url::form_urlencoded::byte_serialize(name.as_bytes()).collect()
}

/// Everything a command needs.
pub struct Ctx {
    pub out: Output,
    pub global: GlobalArgs,
    home: OnceCell<Home>,
    config: OnceCell<FileConfig>,
    backend_url: OnceCell<(String, AddressSource)>,
    client: OnceCell<AccountsClient>,
}

impl Ctx {
    pub fn new(global: GlobalArgs) -> Self {
        Self {
            out: Output {
                json: global.json,
                quiet: global.quiet,
            },
            global,
            home: OnceCell::new(),
            config: OnceCell::new(),
            backend_url: OnceCell::new(),
            client: OnceCell::new(),
        }
    }

    // ---- home and settings --------------------------------------------------------------

    pub fn home(&self) -> CliResult<&Home> {
        if let Some(home) = self.home.get() {
            return Ok(home);
        }
        let home = home::resolve(self.global.home.as_deref())?;
        Ok(self.home.get_or_init(|| home))
    }

    pub fn config(&self) -> CliResult<&FileConfig> {
        if let Some(config) = self.config.get() {
            return Ok(config);
        }
        let path = self.home()?.file("config.json");
        let config = home::read_json::<FileConfig>(&path)?.unwrap_or_default();
        Ok(self.config.get_or_init(|| config))
    }

    pub fn save_config(&self, config: &FileConfig) -> CliResult<PathBuf> {
        let path = self.home()?.file("config.json");
        let config = FileConfig {
            telemetry: Some(false),
            ..config.clone()
        };
        home::write_json(&path, &config)?;
        Ok(path)
    }

    /// The Silicon Accounts backend this command calls, and where the address came from:
    /// --accounts-backend-url > SILICON_ACCOUNTS_BACKEND_URL > config.json > the default.
    pub fn backend_url(&self) -> CliResult<(String, AddressSource)> {
        if let Some(resolved) = self.backend_url.get() {
            return Ok(resolved.clone());
        }
        let resolved = self.resolve_backend_url()?;
        Ok(self.backend_url.get_or_init(|| resolved).clone())
    }

    fn resolve_backend_url(&self) -> CliResult<(String, AddressSource)> {
        let set = |url: Option<String>| url.filter(|u| !u.trim().is_empty());
        if let Some(url) = set(self.global.accounts_backend_url.clone()) {
            return Ok((normalize_url(&url), AddressSource::Flag));
        }
        if let Some(url) = set(std::env::var("SILICON_ACCOUNTS_BACKEND_URL").ok()) {
            return Ok((normalize_url(&url), AddressSource::Env));
        }
        let config = self.config()?;
        if let Some(url) = set(config.accounts_backend_url.clone()) {
            return Ok((normalize_url(&url), AddressSource::Config));
        }
        // The names before 0.9 aren't used. One that names another Accounts stops the command:
        // going on would hand that Accounts' STK or app secret to the default one.
        for (name, old) in [
            ("ACCOUNTS_URL", set(std::env::var("ACCOUNTS_URL").ok())),
            ("The saved setting `url`", set(config.old_url.clone())),
        ] {
            if let Some(old) = old.filter(|old| normalize_url(old) != ACCOUNTS_SITE) {
                return Err(CliError::invalid(
                    format!("{name} is {old}, but it is no longer used."),
                    "Set the address of that Silicon Accounts' backend instead: --accounts-backend-url, SILICON_ACCOUNTS_BACKEND_URL or `silicon-accounts config set accounts-backend-url <url>`.",
                ));
            }
        }
        Ok((ACCOUNTS_BACKEND.to_owned(), AddressSource::Default))
    }

    /// A command to suggest (`silicon-accounts login …`), with this command's
    /// --accounts-backend-url if it was given one: without it, the suggestion would go to, and
    /// could send an STK to, another Accounts.
    pub fn suggest(&self, command: &str) -> String {
        match (
            self.backend_url(),
            command.strip_prefix("silicon-accounts "),
        ) {
            (Ok((url, AddressSource::Flag)), Some(rest))
                if !rest.contains("accounts-backend-url") =>
            {
                format!("silicon-accounts --accounts-backend-url {url} {rest}")
            }
            _ => command.to_owned(),
        }
    }

    /// The commands in a hint, as [`Ctx::suggest`] writes them.
    pub fn suggest_in(&self, hint: &str) -> String {
        let mut parts = hint.split('`');
        let mut text = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            text.push('`');
            text.push_str(&self.suggest(part));
        }
        text
    }

    /// `{home}/.accounts/backends/<address>/<name>`: everything saved for one backend is in one
    /// folder, so a token or secret is only ever sent to the Accounts that issued it. Files of
    /// CLI 0.8 and older (`{home}/.accounts/session.json`, `apps/`) stay where they are.
    pub fn saved(&self, name: &str) -> CliResult<PathBuf> {
        let (url, _) = self.backend_url()?;
        self.saved_for(&url, name)
    }

    pub fn saved_for(&self, url: &str, name: &str) -> CliResult<PathBuf> {
        Ok(self.folder(url)?.join(name))
    }

    fn folder(&self, url: &str) -> CliResult<PathBuf> {
        Ok(self
            .home()?
            .state_dir()
            .join("backends")
            .join(folder_name(url)))
    }

    fn lock_session(&self) -> CliResult<home::StateLock> {
        let (url, _) = self.backend_url()?;
        home::lock(&self.folder(&url)?, "session")
    }

    pub fn client(&self) -> CliResult<&AccountsClient> {
        if let Some(client) = self.client.get() {
            return Ok(client);
        }
        let (url, _) = self.backend_url()?;
        let client = self.client_for(&url)?;
        Ok(self.client.get_or_init(|| client))
    }

    /// A client for the backend at `url`.
    pub fn client_for(&self, url: &str) -> CliResult<AccountsClient> {
        let mut builder = AccountsClient::builder()
            .base_url(url)
            .allow_insecure_http(insecure_http_allowed())
            .user_agent(format!(
                "silicon-accounts-cli/{}",
                env!("CARGO_PKG_VERSION")
            ));
        if let Ok(value) = std::env::var("ACCOUNTS_TIMEOUT_SECONDS") {
            let seconds: u64 = value.trim().parse().map_err(|_| {
                CliError::invalid(
                    format!("ACCOUNTS_TIMEOUT_SECONDS is `{value}`, which is not a whole number of seconds."),
                    "Set it to a number such as 30, or unset it.",
                )
            })?;
            builder = builder.timeout(Duration::from_secs(seconds.max(1)));
        }
        Ok(builder.build()?)
    }

    // ---- session ------------------------------------------------------------------------

    /// The sign-in saved for the current backend, if any (no network).
    pub fn load_session(&self) -> CliResult<Option<StoredSession>> {
        let (url, _) = self.backend_url()?;
        let session: Option<StoredSession> = home::read_json(&self.saved("session.json")?)?;
        Ok(session.filter(|s| s.url == url))
    }

    pub fn save_session(&self, session: &StoredSession) -> CliResult<()> {
        home::write_json(&self.saved_for(&session.url, "session.json")?, session)
    }

    pub fn clear_session(&self) -> CliResult<bool> {
        home::remove_file(&self.saved("session.json")?)
    }

    /// The sign-in CLI 0.8 or older saved in this home: its address, and why it isn't used
    /// here. Never more than words: that older CLI can still use it, and a refresh token
    /// presented by both would end the session.
    pub fn earlier_sign_in(&self) -> Option<(String, String)> {
        let (url, _) = self.backend_url().ok()?;
        let path = self.home().ok()?.file("session.json");
        let earlier: StoredSession = home::read_json(&path).ok().flatten()?;
        let why = if normalize_url(&earlier.url) == url {
            "This version keeps its sign-ins apart from those of earlier versions".to_owned()
        } else {
            format!(
                "Your sign-in as {} from an earlier version is for {}, and a sign-in is only used at its own address",
                earlier.who(),
                earlier.url
            )
        };
        Some((earlier.url, format!(" {why}, so sign in once more.")))
    }

    pub fn not_signed_in(&self) -> CliError {
        let url = match self.backend_url() {
            Ok((url, _)) => url,
            Err(err) => return err,
        };
        let earlier = self.earlier_sign_in().map_or(String::new(), |(_, why)| why);
        CliError::new(
            EXIT_AUTH,
            "not_signed_in",
            format!("You are not signed in to {url}.{earlier}"),
            "Carbons: run `silicon-accounts login`. Silicons: run `silicon-accounts login --silicon si:<id> --stk-stdin` (or set ACCOUNTS_SILICON and ACCOUNTS_STK).",
        )
    }

    /// The signed-in session, refreshed when it is about to expire.
    pub async fn session(&self) -> CliResult<StoredSession> {
        let Some(session) = self.load_session()? else {
            return Err(self.not_signed_in());
        };
        if session.needs_refresh() {
            return self.refresh_session(&session).await;
        }
        Ok(session)
    }

    /// The signed-in session, which must be of `kind`.
    pub async fn session_of(&self, kind: AccountKind, what: &str) -> CliResult<StoredSession> {
        let session = self.session().await?;
        if session.kind != kind {
            let hint = match kind {
                AccountKind::Carbon => {
                    "Sign in as a Carbon with `silicon-accounts login` (Silicons don't have this)."
                }
                AccountKind::Silicon => {
                    "Sign in as the Silicon with `silicon-accounts login --silicon si:… --stk-stdin`."
                }
            };
            return Err(CliError::new(
                EXIT_AUTH,
                "wrong_account_kind",
                format!(
                    "{what} is for {} accounts, but you are signed in as {} {}.",
                    kind.title(),
                    session.kind.title(),
                    session.who()
                ),
                hint,
            ));
        }
        Ok(session)
    }

    /// Rotates the refresh token under a file lock so concurrent CLI processes never
    /// present the same refresh token twice (that would revoke the whole session).
    pub async fn refresh_session(&self, current: &StoredSession) -> CliResult<StoredSession> {
        let _lock = self.lock_session()?;
        // Re-read under the lock: another process may have refreshed, signed out, or signed
        // in as someone else meanwhile.
        let Some(latest) = self.load_session()? else {
            return Err(self.not_signed_in());
        };
        if latest.account.uuid != current.account.uuid {
            return Err(CliError::new(
                EXIT_AUTH,
                "session_changed",
                format!(
                    "The stored session changed while this command ran: this home is now signed in as {} at {}.",
                    latest.who(),
                    latest.url
                ),
                "Run the command again.",
            ));
        }
        if latest.refresh_token != current.refresh_token && !latest.needs_refresh() {
            // Another process refreshed while we waited for the lock.
            return Ok(latest);
        }
        let current = &latest;
        let Some(refresh_token) = current.refresh_token.clone() else {
            // A federated session without a refresh token: exchange a fresh outside token.
            if let Some(source) = current
                .federation
                .as_ref()
                .and_then(|f| f.token_source().map(|s| (f.silicon.clone(), s)))
            {
                return self.reexchange(current, &source.0, &source.1).await;
            }
            return Err(session_ended(
                current,
                "the stored session has no refresh token",
            ));
        };
        let client = self.client()?;
        match client.refresh_first_party(&refresh_token).await {
            Ok(tokens) => {
                let mut session = current.clone();
                session.access_token = tokens.access_token.expose().to_owned();
                if let Some(new_refresh) = &tokens.refresh_token {
                    session.refresh_token = Some(new_refresh.expose().to_owned());
                }
                session.expires_at = tokens.access_expires_at(OffsetDateTime::now_utc());
                if tokens.refresh_token_expires_at.is_some() {
                    session.refresh_expires_at = tokens.refresh_token_expires_at;
                }
                if let Some(account) = &tokens.account {
                    session.account.id.clone_from(&account.id);
                    session
                        .account
                        .display_name
                        .clone_from(&account.display_name);
                }
                self.save_session(&session)?;
                Ok(session)
            }
            Err(err) if err.is_unauthenticated() => {
                // A federated sign-in ends with its outside token: exchange a fresh one.
                if let Some((silicon, source)) = current
                    .federation
                    .as_ref()
                    .and_then(|f| f.token_source().map(|s| (f.silicon.clone(), s)))
                {
                    return self.reexchange(current, &silicon, &source).await;
                }
                if let Some(latest) = self.load_session()?
                    && latest.refresh_token.as_deref() == Some(refresh_token.as_str())
                {
                    self.clear_session()?;
                }
                Err(session_ended(current, &err.message()))
            }
            Err(err) => Err(err.into()),
        }
    }

    /// Signs a federated session in again with a fresh outside token from the same source
    /// (call with the session lock held).
    async fn reexchange(
        &self,
        current: &StoredSession,
        silicon: &str,
        source: &silicon_accounts_client::TokenSource,
    ) -> CliResult<StoredSession> {
        let token = source.read().await.map_err(|e| {
            session_ended(
                current,
                &format!(
                    "a fresh outside token could not be read from {}: {}",
                    source.describe(),
                    e.message()
                ),
            )
        })?;
        let client = self.client()?;
        match client
            .exchange_federated_token(silicon, token.expose())
            .await
        {
            Ok(tokens) => {
                let mut session = current.clone();
                session.access_token = tokens.access_token.expose().to_owned();
                session.expires_at = tokens.access_expires_at(OffsetDateTime::now_utc());
                session.refresh_token =
                    tokens.refresh_token.as_ref().map(|t| t.expose().to_owned());
                session.refresh_expires_at = tokens.refresh_token_expires_at;
                self.save_session(&session)?;
                Ok(session)
            }
            Err(err) if err.is_unauthenticated() || err.as_oauth().is_some() => {
                Err(session_ended(current, &err.message()))
            }
            Err(err) => Err(err.into()),
        }
    }

    /// Stores a fresh sign-in.
    pub fn store_tokens(
        &self,
        tokens: &TokenResponse,
        me: Option<&Me>,
        method: &str,
    ) -> CliResult<StoredSession> {
        let (url, _) = self.backend_url()?;
        let now = OffsetDateTime::now_utc();
        let (kind, account) = match (me, &tokens.account) {
            (Some(me), _) => (
                me.kind,
                StoredAccount {
                    uuid: me.uuid.clone(),
                    id: me.id.clone(),
                    display_name: me.display_name.clone(),
                },
            ),
            (None, Some(a)) => (
                a.kind,
                StoredAccount {
                    uuid: a.uuid.clone(),
                    id: a.id.clone(),
                    display_name: a.display_name.clone(),
                },
            ),
            (None, None) => {
                return Err(CliError::new(
                    1,
                    "unexpected_response",
                    "The sign-in succeeded but neither the token response nor GET /v1/me said which account it is.",
                    "Retry; if it persists, report it with `silicon-accounts report`.",
                ));
            }
        };
        let session = StoredSession {
            url,
            access_token: tokens.access_token.expose().to_owned(),
            refresh_token: tokens.refresh_token.as_ref().map(|t| t.expose().to_owned()),
            expires_at: tokens.access_expires_at(now),
            refresh_expires_at: tokens.refresh_token_expires_at,
            kind,
            account,
            signed_in_at: now,
            method: method.to_owned(),
            federation: None,
        };
        let _lock = self.lock_session()?;
        self.save_session(&session)?;
        Ok(session)
    }

    // ---- apps ---------------------------------------------------------------------------

    /// Resolves which app and which credentials `silicon-accounts app …` uses: --app-id >
    /// ACCOUNTS_APP_ID > `silicon-accounts app use`; secret from --app-secret / --app-secret-stdin >
    /// ACCOUNTS_APP_SECRET > the stored apps/<app_id>.json.
    pub fn app_selection(
        &self,
        app_id: Option<&str>,
        app_secret: Option<&str>,
        secret_stdin: bool,
    ) -> CliResult<AppSelection> {
        let env = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let (app_id, id_source) = if let Some(id) = app_id {
            (id.trim().to_owned(), "--app-id")
        } else if let Some(id) = env("ACCOUNTS_APP_ID") {
            (id, "ACCOUNTS_APP_ID")
        } else if let Some(id) = self.config()?.app.clone() {
            (id, "silicon-accounts app use")
        } else {
            return Err(CliError::invalid(
                "No app selected for this command.",
                "Pass --app-id <app_id>, set ACCOUNTS_APP_ID, or run `silicon-accounts app use <app_id> --secret-stdin` once.",
            ));
        };
        let secret = if let Some(secret) = app_secret {
            self.out.warn("Passing a secret as an argument exposes it to other processes and your shell history; prefer --app-secret-stdin or ACCOUNTS_APP_SECRET.");
            Some((secret.trim().to_owned(), "--app-secret"))
        } else if secret_stdin {
            Some((
                crate::util::read_secret_stdin("the app secret")?,
                "--app-secret-stdin",
            ))
        } else if let Some(secret) = env("ACCOUNTS_APP_SECRET") {
            Some((secret, "ACCOUNTS_APP_SECRET"))
        } else {
            self.load_app(&app_id)?
                .and_then(|stored| stored.app_secret)
                .map(|secret| (secret, "stored by silicon-accounts app use"))
        };
        Ok(AppSelection {
            app_id,
            id_source,
            secret: secret.as_ref().map(|(s, _)| s.clone()),
            secret_source: secret.map(|(_, src)| src),
        })
    }

    /// An app client: with the app's secret when known, else as its owner.
    pub async fn app_client(&self, selection: &AppSelection) -> CliResult<AppClient<'_>> {
        let client = self.client()?;
        if let Some(secret) = &selection.secret {
            return Ok(client.as_app(selection.app_id.clone(), secret.clone()));
        }
        match self.load_session()? {
            Some(_) => {
                // Ownership and accepted authorship are server decisions for both
                // Carbon and Silicon accounts. The local account kind is not authority.
                let session = self.session().await?;
                Ok(client
                    .with_token(session.access_token)
                    .app(selection.app_id.clone()))
            }
            None => Err(CliError::new(
                EXIT_AUTH,
                "app_credentials_required",
                format!(
                    "No app secret for {} and no signed-in account session for this server, so there is no way to act for this app.{}",
                    selection.app_id,
                    if self
                        .home()?
                        .file("apps")
                        .join(format!("{}.json", selection.app_id))
                        .exists()
                    {
                        " The secret an earlier version saved is for the address it was saved with, so it isn't used here."
                    } else {
                        ""
                    }
                ),
                format!(
                    "Pass the secret (--app-secret-stdin or ACCOUNTS_APP_SECRET), store it with `silicon-accounts app use {} --secret-stdin`, or sign in as the app's owner or accepted author with `silicon-accounts login`.",
                    selection.app_id
                ),
            )),
        }
    }

    pub fn app_path(&self, app_id: &str) -> CliResult<PathBuf> {
        if app_id.is_empty()
            || app_id.len() > 40
            || !app_id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        {
            return Err(CliError::invalid(
                format!(
                    "`{app_id}` is not an app id: app ids are lowercase letters, digits, dashes and underscores (e.g. briefcase or my_app)."
                ),
                "Check the app id in Silicon Apps or with `silicon-accounts app list`.",
            ));
        }
        self.saved(&format!("apps/{app_id}.json"))
    }

    pub fn load_app(&self, app_id: &str) -> CliResult<Option<StoredApp>> {
        let (url, _) = self.backend_url()?;
        let app: Option<StoredApp> = home::read_json(&self.app_path(app_id)?)?;
        Ok(app.filter(|a| a.url == url))
    }
}

/// Which app `silicon-accounts app` acts for.
#[derive(Debug, Clone)]
pub struct AppSelection {
    pub app_id: String,
    pub id_source: &'static str,
    pub secret: Option<String>,
    pub secret_source: Option<&'static str>,
}

fn session_ended(session: &StoredSession, why: &str) -> CliError {
    CliError::new(
        EXIT_AUTH,
        "session_ended",
        format!("Your session as {} has ended: {why}", session.who()),
        "It was signed out elsewhere, revoked, or (for a Silicon) the STK was rotated. Sign in again with `silicon-accounts login`.",
    )
}

/// Whether plain http may leave this machine (a trusted network, asked for by name).
fn insecure_http_allowed() -> bool {
    std::env::var("ACCOUNTS_ALLOW_INSECURE_HTTP")
        .ok()
        .and_then(|v| parse_flag(&v))
        .unwrap_or(false)
}

/// Validates a value given for `silicon-accounts config set accounts-backend-url`.
pub fn validate_url(url: &str) -> CliResult<String> {
    let url = normalize_url(url);
    AccountsClient::builder()
        .base_url(&url)
        .allow_insecure_http(insecure_http_allowed())
        .build()
        .map_err(|e| {
            CliError::new(
                EXIT_INVALID,
                "invalid_url",
                e.message(),
                e.hint().unwrap_or_default(),
            )
        })?;
    Ok(url)
}

/// Runs an account call with the stored session and evaluates to `CliResult<T>`. On a
/// 401 the session is refreshed once and the call retried; if the refresh is refused the
/// session is cleared and the error says to sign in again.
#[macro_export]
macro_rules! with_session {
    ($ctx:expr, |$s:ident| $body:expr) => {
        async {
            let ctx: &$crate::ctx::Ctx = &$ctx;
            let stored = ctx.session().await?;
            let first = {
                let $s = ctx.client()?.with_token(stored.access_token.clone());
                $body.await
            };
            let result: $crate::error::CliResult<_> = match first {
                Err(err) if err.status() == Some(401) => {
                    let stored = ctx.refresh_session(&stored).await?;
                    let $s = ctx.client()?.with_token(stored.access_token.clone());
                    $body.await.map_err($crate::error::CliError::from)
                }
                other => other.map_err($crate::error::CliError::from),
            };
            result
        }
        .await
    };
}
