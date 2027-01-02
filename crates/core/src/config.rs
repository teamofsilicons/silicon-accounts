//! Service configuration from environment variables: `ACCOUNTS_*` for this service, `SILICON_<APP>_URL`
//! and `SILICON_<APP>_BACKEND_URL` for where apps live (defaults in [`crate::endpoints`]).
//!
//! [`Settings::from_env`] loads `.env` (outside production), reads every variable, applies the
//! development defaults and refuses unsafe production setups. Every problem is reported at once,
//! each naming the variable, what is wrong and how to fix it.
//!
//! Tests never touch the process environment (setting env vars is `unsafe` in edition 2024):
//! use [`Settings::for_tests`] or [`Settings::from_lookup`] with a map.

use std::collections::BTreeMap;
use std::fmt;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};

use ipnet::IpNet;
use secrecy::{ExposeSecret, SecretString};
use url::Url;

use crate::endpoints;

/// DEV ONLY token pepper (base64url 32 bytes). Production refuses to start with it.
pub const DEV_TOKEN_PEPPER: &str = "MpCAPN8YjuX0SqKr_TERF-YQqhWAYWUuiCf01s2yZT0";
/// Internal tokens .env.example used to publish; they stay in git history, so production refuses them.
const PUBLISHED_DEV_INTERNAL_TOKENS: [&str; 2] = [
    "sa_internal_dev_o-uV-Sg_t0uXiiF6vUWQvqzr4x4bhkmT",
    "si_internal_dev_Uml0ZWN0SW50ZXJmYWNlcw1234567",
];
/// DEV ONLY AES-256-GCM key, keyring version 1. Production refuses to start with it.
pub const DEV_ENCRYPTION_KEY: &str = "p08VPTPd6SNsaUqyQXvLNZsCJzmEAfDr4dfTTWiubZM";
/// DEV ONLY Ed25519 seed for JWT signing (base64url 32 bytes). Production refuses it.
pub const DEV_JWT_SEED: &str = "yiG8SlUChKbHOf56uYdM_CQCM9PJz9TOyIKU61VcuCU";
/// Key id used with the dev JWT key.
pub const DEV_JWT_KEY_ID: &str = "dev-1";

/// Contract values (UNDERSTANDING.md). Production refuses anything else.
pub const CONTRACT_OTP_TTL_SECONDS: i64 = 600;
pub const CONTRACT_OTP_LOCK_SECONDS: i64 = 60;
pub const CONTRACT_ACCESS_TOKEN_TTL_SECONDS: i64 = 1800;

/// Where the published docs live unless ACCOUNTS_DOCS_URL says otherwise.
pub const DEFAULT_DOCS_URL: &str = endpoints::DOCS_SITE;

/// The developer platform in production unless SILICON_DEVELOPERS_URL says otherwise.
pub const DEFAULT_DEVELOPER_URL: &str = endpoints::DEVELOPERS_SITE;

/// The account site and this service outside production (`scripts/dev.sh` sets both for stacks on
/// other ports).
pub const DEV_SITE_URL: &str = "http://localhost:8590";
pub const DEV_BACKEND_URL: &str = "http://localhost:8589";

/// The developer platform's default outside production: silicon-developers on port 8600
/// (scripts/dev.sh sets SILICON_DEVELOPERS_URL for stacks on other ports).
pub const DEV_DEVELOPER_URL: &str = "http://localhost:8600";

/// Where the developer platform receives its sign-in result: the only redirect URI of the
/// first-party app `developer`, compared exactly (`{developer_url}{DEVELOPER_CALLBACK_PATH}`).
pub const DEVELOPER_CALLBACK_PATH: &str = "/auth/callback";

/// Database connections one process opens at most, unless ACCOUNTS_DATABASE_MAX_CONNECTIONS says
/// otherwise. A request uses one at a time.
pub const DEFAULT_DATABASE_CONNECTIONS: u32 = 5;

/// Threads that serve requests, unless ACCOUNTS_SERVER_THREADS says otherwise.
pub const DEFAULT_SERVER_THREADS: usize = 2;

/// Every environment variable the service reads (all documented in `.env.example`).
pub const VARIABLES: &[&str] = &[
    "ACCOUNTS_ACCESS_TOKEN_TTL_SECONDS",
    "ACCOUNTS_APPLE_AUTH_URL",
    "ACCOUNTS_APPLE_ISSUER",
    "ACCOUNTS_APPLE_JWKS_URL",
    "ACCOUNTS_APPLE_KEY_ID",
    "ACCOUNTS_APPLE_PRIVATE_KEY",
    "ACCOUNTS_APPLE_SERVICES_ID",
    "ACCOUNTS_APPLE_TEAM_ID",
    "ACCOUNTS_APPLE_TOKEN_URL",
    "ACCOUNTS_BIND_ADDR",
    "ACCOUNTS_COOKIE_SECURE",
    "ACCOUNTS_DATABASE_MAX_CONNECTIONS",
    "ACCOUNTS_DATABASE_URL",
    "ACCOUNTS_DELIVERY",
    "ACCOUNTS_DOCS_URL",
    "ACCOUNTS_ENCRYPTION_CURRENT_VERSION",
    "ACCOUNTS_ENCRYPTION_KEYRING",
    "ACCOUNTS_ENVIRONMENT",
    "ACCOUNTS_EXPOSE_DEV_OUTBOX",
    "ACCOUNTS_EXTRA_ALLOWED_ORIGINS",
    "ACCOUNTS_PROFILE_DIRECTORY_APP_IDS",
    "ACCOUNTS_FEDERATION_ALLOW_LOOPBACK",
    "ACCOUNTS_GOOGLE_AUTH_URL",
    "ACCOUNTS_GOOGLE_CLIENT_ID",
    "ACCOUNTS_GOOGLE_CLIENT_SECRET",
    "ACCOUNTS_GOOGLE_ISSUERS",
    "ACCOUNTS_GOOGLE_JWKS_URL",
    "ACCOUNTS_GOOGLE_TOKEN_URL",
    "ACCOUNTS_INTERNAL_TOKEN",
    "ACCOUNTS_INTERFACES_INTERNAL_TOKEN",
    "ACCOUNTS_IP_TIMEZONE_HEADERS",
    "ACCOUNTS_IRIS_BASE_URL",
    "ACCOUNTS_JWT_KEY_ID",
    "ACCOUNTS_JWT_PRIVATE_KEY",
    "ACCOUNTS_JWT_PUBLIC_KEYS",
    "ACCOUNTS_LOG_FILTER",
    "ACCOUNTS_MIN_AGE",
    "ACCOUNTS_OTP_LOCK_SECONDS",
    "ACCOUNTS_OTP_TTL_SECONDS",
    "ACCOUNTS_POSTMARK_API_URL",
    "ACCOUNTS_POSTMARK_FROM",
    "ACCOUNTS_POSTMARK_SERVER_TOKEN",
    "ACCOUNTS_PUBLIC_URL",
    "ACCOUNTS_REPORT_RECIPIENTS",
    "ACCOUNTS_SERVER_THREADS",
    "ACCOUNTS_SITE_KEY",
    "ACCOUNTS_SUPPORT_EMAIL",
    "ACCOUNTS_TOKEN_PEPPER",
    "ACCOUNTS_TRUST_FORWARDED_FOR",
    "ACCOUNTS_TWILIO_ACCOUNT_SID",
    "ACCOUNTS_TWILIO_API_URL",
    "ACCOUNTS_TWILIO_AUTH_TOKEN",
    "ACCOUNTS_TWILIO_FROM",
    "ACCOUNTS_TWILIO_MESSAGING_SERVICE_SID",
    "ACCOUNTS_TWILIO_VERIFY_API_URL",
    "ACCOUNTS_TWILIO_VERIFY_SERVICE_SID",
    "ACCOUNTS_WEBHOOK_ALLOW_PRIVATE",
    "ACCOUNTS_WORKER_ENABLED",
    "SILICON_ACCOUNTS_BACKEND_URL",
    "SILICON_APPS_URL",
    "SILICON_DEVELOPERS_URL",
    "SILICON_INTERFACES_BACKEND_URL",
    "SILICON_ORGANIZATIONS_BACKEND_URL",
    "SILICON_ORGANIZATIONS_URL",
    "SILICON_TING_BACKEND_URL",
    "TRUSTED_PROXY_NETWORKS",
];

/// Variables the service no longer reads: the old telemetry settings (Silicon Accounts records no
/// telemetry), the built site's folder (the backend serves no pages), and the names other apps'
/// addresses had before `SILICON_<APP>_URL`. `accounts-api` warns at boot when one is still set, so
/// the deployment can drop or rename it.
pub const RETIRED_VARIABLES: &[&str] = &[
    "ACCOUNTS_DEVELOPER_URL",
    "ACCOUNTS_ORGANIZATIONS_URL",
    "ACCOUNTS_SILICON_APPS_URL",
    "ACCOUNTS_TELEMETRY_ENABLED",
    "ACCOUNTS_TELEMETRY_TABLE_KEY",
    "ACCOUNTS_TING_URL",
    "ACCOUNTS_WEB_DIST",
    "SPACE_STATION_HOME",
    "SPACE_STATION_URL",
];

/// The [`RETIRED_VARIABLES`] that `lookup` finds set (an empty value counts as set).
pub fn retired_variables_set(lookup: impl Fn(&str) -> Option<String>) -> Vec<&'static str> {
    RETIRED_VARIABLES
        .iter()
        .copied()
        .filter(|var| lookup(var).is_some())
        .collect()
}

/// Settings a production server starts without, and what doesn't work then.
const WANTED_IN_PRODUCTION: [(&str, &str); 4] = [
    (
        "ACCOUNTS_SITE_KEY",
        "the account site can't pass on its visitors' addresses, so limits per address count all of them together",
    ),
    (
        "ACCOUNTS_INTERNAL_TOKEN",
        "Silicon Apps can't register or change apps here, nor send its mail",
    ),
    (
        "ACCOUNTS_INTERFACES_INTERNAL_TOKEN",
        "Silicon Interfaces can't register or change interfaces here",
    ),
    (
        "ACCOUNTS_JWT_KEY_ID",
        "access tokens are signed under the name of the development key, and those signed under another name are refused",
    ),
];

/// The [`WANTED_IN_PRODUCTION`] settings that `lookup` finds missing or empty, each with what
/// doesn't work without it.
pub fn missing_in_production(
    lookup: impl Fn(&str) -> Option<String>,
) -> Vec<(&'static str, &'static str)> {
    WANTED_IN_PRODUCTION
        .iter()
        .copied()
        .filter(|(var, _)| lookup(var).is_none_or(|v| v.trim().is_empty()))
        .collect()
}

/// Where the service runs. Production enables every safety check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Environment {
    Development,
    Test,
    Production,
}

impl Environment {
    pub fn as_str(&self) -> &'static str {
        match self {
            Environment::Development => "development",
            Environment::Test => "test",
            Environment::Production => "production",
        }
    }

    pub fn is_production(&self) -> bool {
        matches!(self, Environment::Production)
    }

    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "development" | "dev" => Some(Environment::Development),
            "test" => Some(Environment::Test),
            "production" | "prod" => Some(Environment::Production),
            _ => None,
        }
    }
}

impl fmt::Display for Environment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How OTP codes and other messages leave the service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryMode {
    /// Never send; store messages in `outbound_messages` with status `local` (dev outbox).
    Local,
    /// Send email through Postmark and SMS through Twilio.
    Providers,
}

impl DeliveryMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            DeliveryMode::Local => "local",
            DeliveryMode::Providers => "providers",
        }
    }
}

/// Postmark (email) settings.
#[derive(Debug, Clone)]
pub struct PostmarkSettings {
    pub server_token: Option<SecretString>,
    pub from: String,
    /// Base URL; the sender POSTs to `{api_url}/email`.
    pub api_url: String,
}

/// Twilio (SMS) settings. `verify_service_sid` (Twilio Verify) is preferred for SMS OTPs;
/// otherwise Programmable Messaging uses `messaging_service_sid` over `from`.
#[derive(Debug, Clone)]
pub struct TwilioSettings {
    pub account_sid: Option<String>,
    pub auth_token: Option<SecretString>,
    /// Twilio Verify service SID (`VA...`). When set, SMS OTPs are sent and checked via Verify.
    pub verify_service_sid: Option<String>,
    /// Base URL for Verify; POSTs to `{verify_api_url}/v2/Services/{sid}/Verifications` and
    /// `.../VerificationCheck`.
    pub verify_api_url: String,
    pub messaging_service_sid: Option<String>,
    pub from: Option<String>,
    /// Base URL; the sender POSTs to `{api_url}/2010-04-01/Accounts/{sid}/Messages.json`.
    pub api_url: String,
}

impl TwilioSettings {
    /// True when Twilio Verify (preferred for SMS OTP) is configured.
    pub fn verify_configured(&self) -> bool {
        self.account_sid.is_some() && self.auth_token.is_some() && self.verify_service_sid.is_some()
    }

    /// True when Twilio Programmable Messaging is configured.
    pub fn messaging_configured(&self) -> bool {
        self.account_sid.is_some()
            && self.auth_token.is_some()
            && (self.messaging_service_sid.is_some() || self.from.is_some())
    }

    /// True when SMS can actually be sent.
    pub fn configured(&self) -> bool {
        self.verify_configured() || self.messaging_configured()
    }
}

/// Managed ("one click") Google sign-in settings.
#[derive(Debug, Clone)]
pub struct GoogleSettings {
    pub client_id: Option<String>,
    pub client_secret: Option<SecretString>,
    pub auth_url: String,
    pub token_url: String,
    pub jwks_url: String,
    /// Accepted `iss` values of Google id_tokens.
    pub issuers: Vec<String>,
}

impl GoogleSettings {
    /// True when managed Google credentials exist (one-click Google can be offered).
    pub fn managed_configured(&self) -> bool {
        self.client_id.is_some() && self.client_secret.is_some()
    }
}

/// Managed ("one click") Sign in with Apple settings.
#[derive(Debug, Clone)]
pub struct AppleSettings {
    pub services_id: Option<String>,
    pub team_id: Option<String>,
    pub key_id: Option<String>,
    /// The `.p8` private key (PEM).
    pub private_key: Option<SecretString>,
    pub auth_url: String,
    pub token_url: String,
    pub jwks_url: String,
    pub issuer: String,
}

impl AppleSettings {
    /// True when managed Apple credentials exist (one-click Apple can be offered).
    pub fn managed_configured(&self) -> bool {
        self.services_id.is_some()
            && self.team_id.is_some()
            && self.key_id.is_some()
            && self.private_key.is_some()
    }
}

/// Every setting of the service. Field docs name the environment variable.
#[derive(Debug, Clone)]
pub struct Settings {
    /// ACCOUNTS_ENVIRONMENT (development | test | production).
    pub environment: Environment,
    /// ACCOUNTS_BIND_ADDR. Default `127.0.0.1:8589`.
    pub bind_addr: SocketAddr,
    /// ACCOUNTS_PUBLIC_URL without a trailing slash: the account site, where people open pages. It
    /// is also the token issuer, a name that never changes with [`Settings::backend_url`].
    pub public_url: String,
    /// SILICON_ACCOUNTS_BACKEND_URL without a trailing slash: where this service answers. Every API
    /// address the service hands out is on it.
    pub backend_url: String,
    /// ACCOUNTS_SITE_KEY: proves that a request came through the account site's own server, so its
    /// `X-Accounts-Visitor-Address` names the visitor (see [`crate::http::meta`]).
    pub site_key: Option<SecretString>,
    /// Origin (`scheme://host[:port]`) of `public_url`.
    pub public_origin: String,
    /// ACCOUNTS_EXTRA_ALLOWED_ORIGINS, normalized to origins.
    pub extra_allowed_origins: Vec<String>,
    /// ACCOUNTS_PROFILE_DIRECTORY_APP_IDS. Explicitly trusted apps allowed to read the
    /// display name/photo of active, registered Accounts identities, and to list the Silicons
    /// of their own active users. Empty by default.
    pub profile_directory_app_ids: Vec<String>,
    /// ACCOUNTS_DATABASE_URL.
    pub database_url: SecretString,
    /// ACCOUNTS_DATABASE_MAX_CONNECTIONS. Several small copies of the service share one database, so
    /// each takes few.
    pub database_max_connections: u32,
    /// ACCOUNTS_SERVER_THREADS: threads that serve requests.
    pub server_threads: usize,
    /// ACCOUNTS_TOKEN_PEPPER (base64url 32 bytes).
    pub token_pepper: SecretString,
    /// ACCOUNTS_ENCRYPTION_KEYRING (JSON version → base64url 32-byte key).
    pub encryption_keyring: SecretString,
    /// ACCOUNTS_ENCRYPTION_CURRENT_VERSION.
    pub encryption_current_version: u8,
    /// ACCOUNTS_JWT_PRIVATE_KEY (PKCS#8 PEM or base64url 32-byte seed).
    pub jwt_private_key: SecretString,
    /// ACCOUNTS_JWT_KEY_ID.
    pub jwt_key_id: String,
    /// ACCOUNTS_JWT_PUBLIC_KEYS (JSON key id → base64url 32-byte Ed25519 public key): keys that are
    /// published and accepted but sign nothing. The next one before a change of the signing key, the
    /// last one after it.
    pub jwt_public_keys: BTreeMap<String, [u8; 32]>,
    /// ACCOUNTS_COOKIE_SECURE (cookie names get the `__Host-` prefix when true).
    pub cookie_secure: bool,
    /// ACCOUNTS_DELIVERY.
    pub delivery: DeliveryMode,
    /// ACCOUNTS_POSTMARK_*.
    pub postmark: PostmarkSettings,
    /// ACCOUNTS_TWILIO_*.
    pub twilio: TwilioSettings,
    /// ACCOUNTS_EXPOSE_DEV_OUTBOX (never true in production).
    pub expose_dev_outbox: bool,
    /// ACCOUNTS_GOOGLE_*.
    pub google: GoogleSettings,
    /// ACCOUNTS_APPLE_*.
    pub apple: AppleSettings,
    /// ACCOUNTS_IRIS_BASE_URL without a trailing slash.
    pub iris_base_url: String,
    /// ACCOUNTS_IP_TIMEZONE_HEADERS (lowercase header names).
    pub ip_timezone_headers: Vec<String>,
    /// ACCOUNTS_TRUST_FORWARDED_FOR; ignored when `trusted_proxy_networks` is set.
    pub trust_forwarded_for: bool,
    /// TRUSTED_PROXY_NETWORKS: only a request that comes from one of these networks may name its
    /// visitor in `X-Forwarded-For`. `None` when it isn't set.
    pub trusted_proxy_networks: Option<Vec<IpNet>>,
    /// SILICON_APPS_URL.
    pub silicon_apps_url: String,
    pub organizations_url: String,
    /// SILICON_ORGANIZATIONS_BACKEND_URL without a trailing slash.
    pub organizations_backend_url: String,
    /// SILICON_INTERFACES_BACKEND_URL without a trailing slash. Saved links to files of interfaces
    /// (logos, backgrounds) are shown with it ([`Settings::interface_file`]).
    pub interfaces_backend_url: String,
    /// Ting API origin for Silicon account delivery.
    pub ting_url: String,
    /// ACCOUNTS_DOCS_URL: where the published docs live (`GET /v1/meta` `docs_url`).
    pub docs_url: String,
    /// SILICON_DEVELOPERS_URL without a trailing slash: the developer platform
    /// (`GET /v1/meta` `developer_url`). The first-party app `developer` may only redirect to
    /// `{developer_url}/auth/callback`.
    pub developer_url: String,
    /// Origin (`scheme://host[:port]`) of `developer_url`.
    pub developer_origin: String,
    /// ACCOUNTS_INTERNAL_TOKEN (service token for `/v1/internal/*`).
    pub internal_token: Option<SecretString>,
    /// Dedicated service credential for `/v1/internal/interfaces/*` only.
    pub interfaces_internal_token: Option<SecretString>,
    /// ACCOUNTS_REPORT_RECIPIENTS.
    pub report_recipients: Vec<String>,
    /// ACCOUNTS_WORKER_ENABLED.
    pub worker_enabled: bool,
    /// ACCOUNTS_WEBHOOK_ALLOW_PRIVATE (allow http and private/loopback webhook targets).
    pub webhook_allow_private: bool,
    /// ACCOUNTS_FEDERATION_ALLOW_LOOPBACK (tests and local runs only): lets a trusted OIDC
    /// issuer live on a loopback address over http, so a mock issuer can stand in for GitHub.
    /// Private, link-local and other addresses stay refused. Never true in production.
    pub federation_allow_loopback: bool,
    /// ACCOUNTS_LOG_FILTER.
    pub log_filter: String,
    /// ACCOUNTS_OTP_TTL_SECONDS (contract: 600).
    pub otp_ttl_seconds: i64,
    /// ACCOUNTS_MIN_AGE: how old somebody has to be to make an account, in years (1 to 21). `None` =
    /// any age.
    pub min_age: Option<u8>,
    /// ACCOUNTS_SUPPORT_EMAIL: where somebody writes who typed a wrong date of birth. `None` = the
    /// pages and errors don't name an address.
    pub support_email: Option<String>,
    /// ACCOUNTS_OTP_LOCK_SECONDS — cooldown after 10 wrong codes (contract: 60; tests may shorten
    /// it outside production).
    pub otp_lock_seconds: i64,
    /// ACCOUNTS_ACCESS_TOKEN_TTL_SECONDS (contract: 1800).
    pub access_token_ttl_seconds: i64,
}

/// One configuration problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigProblem {
    pub var: String,
    pub message: String,
}

/// Every configuration problem found, reported together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    pub problems: Vec<ConfigProblem>,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "Silicon Accounts can't start: {} configuration problem(s):",
            self.problems.len()
        )?;
        for p in &self.problems {
            writeln!(f, "  - {}: {}", p.var, p.message)?;
        }
        Ok(())
    }
}

impl std::error::Error for ConfigError {}

struct Reader<'a> {
    lookup: &'a dyn Fn(&str) -> Option<String>,
    problems: Vec<ConfigProblem>,
}

impl Reader<'_> {
    fn raw(&self, var: &str) -> Option<String> {
        (self.lookup)(var)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }

    fn problem(&mut self, var: &str, message: impl Into<String>) {
        self.problems.push(ConfigProblem {
            var: var.to_string(),
            message: message.into(),
        });
    }

    fn string(&self, var: &str, default: &str) -> String {
        self.raw(var).unwrap_or_else(|| default.to_string())
    }

    fn opt(&self, var: &str) -> Option<String> {
        self.raw(var)
    }

    fn secret(&self, var: &str) -> Option<SecretString> {
        self.raw(var).map(SecretString::from)
    }

    fn bool(&mut self, var: &str, default: bool) -> bool {
        match self.raw(var) {
            None => default,
            Some(v) => match v.to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => true,
                "false" | "0" | "no" | "off" => false,
                _ => {
                    self.problem(var, format!("'{v}' is not a boolean; use true or false"));
                    default
                }
            },
        }
    }

    fn int(&mut self, var: &str, default: i64, min: i64, max: i64) -> i64 {
        match self.raw(var) {
            None => default,
            Some(v) => match v.parse::<i64>() {
                Ok(n) if (min..=max).contains(&n) => n,
                Ok(n) => {
                    self.problem(
                        var,
                        format!("{n} is out of range; use a whole number from {min} to {max}"),
                    );
                    default
                }
                Err(_) => {
                    self.problem(
                        var,
                        format!("'{v}' is not a whole number; use a number from {min} to {max}"),
                    );
                    default
                }
            },
        }
    }

    fn list(&self, var: &str, default: &str) -> Vec<String> {
        let raw = self.raw(var).unwrap_or_else(|| default.to_string());
        raw.split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }

    /// Networks separated by commas; a single address is a network of one.
    fn networks(&mut self, var: &str) -> Option<Vec<IpNet>> {
        let raw = self.raw(var)?;
        let mut networks = Vec::new();
        for part in raw.split(',').map(str::trim) {
            let network = part
                .parse::<IpNet>()
                .or_else(|_| part.parse::<IpAddr>().map(IpNet::from));
            match network {
                // Visitors' IPv4 addresses are compared as IPv4, so this would never match.
                Ok(IpNet::V6(n)) if n.addr().to_ipv4_mapped().is_some() => self.problem(
                    var,
                    format!("'{part}' is IPv4 written as IPv6; write it as IPv4, like 10.0.0.0/16"),
                ),
                Ok(n) => networks.push(n),
                Err(_) => self.problem(
                    var,
                    format!("'{part}' is not a network; write networks like 10.0.0.0/16 or 2001:db8::/32, separated by commas"),
                ),
            }
        }
        Some(networks)
    }

    fn http_url(&mut self, var: &str, default: &str) -> String {
        let v = self.string(var, default);
        match Url::parse(&v) {
            Ok(u) if (u.scheme() == "http" || u.scheme() == "https") && u.host_str().is_some() => {
                v.trim_end_matches('/').to_string()
            }
            _ => {
                self.problem(
                    var,
                    format!("'{v}' is not an absolute http(s) URL like https://example.com"),
                );
                default.trim_end_matches('/').to_string()
            }
        }
    }
}

/// Returns `scheme://host[:port]` of an absolute http(s) URL (default ports omitted).
pub fn origin_of(url: &str) -> Option<String> {
    let u = Url::parse(url.trim()).ok()?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return None;
    }
    let origin = u.origin();
    if !origin.is_tuple() {
        return None;
    }
    Some(origin.ascii_serialization())
}

/// Decodes a 32-byte key written as base64url (padding optional; standard base64 also accepted).
pub fn decode_key32(value: &str) -> Result<[u8; 32], String> {
    use base64::Engine as _;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD};
    let v = value.trim();
    let bytes = URL_SAFE_NO_PAD
        .decode(v)
        .or_else(|_| URL_SAFE.decode(v))
        .or_else(|_| STANDARD.decode(v))
        .map_err(|_| "is not base64url; generate one with `openssl rand -base64 32 | tr '+/' '-_' | tr -d '='`".to_string())?;
    <[u8; 32]>::try_from(bytes.as_slice()).map_err(|_| {
        format!(
            "decodes to {} bytes but must be exactly 32; generate one with `openssl rand -base64 32 | tr '+/' '-_' | tr -d '='`",
            bytes.len()
        )
    })
}

/// Parses ACCOUNTS_ENCRYPTION_KEYRING: `{"1":"<base64url 32 bytes>", "2": "..."}`.
pub fn parse_keyring(json: &str) -> Result<BTreeMap<u8, [u8; 32]>, String> {
    let map: BTreeMap<String, String> = serde_json::from_str(json).map_err(|e| {
        format!(
            "is not a JSON object of version → key, like {{\"1\":\"<base64url 32 bytes>\"}} ({e})"
        )
    })?;
    if map.is_empty() {
        return Err("has no keys; add at least {\"1\":\"<base64url 32 bytes>\"}".into());
    }
    let mut out = BTreeMap::new();
    for (version, key) in map {
        let v: u8 = version.parse().ok().filter(|v| *v >= 1).ok_or_else(|| {
            format!("has version '{version}', but versions must be numbers from 1 to 255")
        })?;
        let k = decode_key32(&key).map_err(|e| format!("key version {v} {e}"))?;
        out.insert(v, k);
    }
    Ok(out)
}

impl Settings {
    /// Built-in defaults for an environment (development defaults include the DEV ONLY secrets).
    pub fn defaults(environment: Environment) -> Settings {
        let prod = environment.is_production();
        Settings {
            environment,
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 8589)),
            public_url: DEV_SITE_URL.into(),
            backend_url: DEV_BACKEND_URL.into(),
            site_key: None,
            public_origin: "http://localhost:8590".into(),
            extra_allowed_origins: Vec::new(),
            profile_directory_app_ids: Vec::new(),
            database_url: SecretString::from("postgres://postgres@127.0.0.1:5444/silicon_accounts"),
            database_max_connections: DEFAULT_DATABASE_CONNECTIONS,
            server_threads: DEFAULT_SERVER_THREADS,
            token_pepper: SecretString::from(DEV_TOKEN_PEPPER),
            encryption_keyring: SecretString::from(format!("{{\"1\":\"{DEV_ENCRYPTION_KEY}\"}}")),
            encryption_current_version: 1,
            jwt_private_key: SecretString::from(DEV_JWT_SEED),
            jwt_key_id: DEV_JWT_KEY_ID.into(),
            jwt_public_keys: BTreeMap::new(),
            cookie_secure: prod,
            delivery: DeliveryMode::Local,
            postmark: PostmarkSettings {
                server_token: None,
                from: "accounts@teamofsilicons.com".into(),
                api_url: "https://api.postmarkapp.com".into(),
            },
            twilio: TwilioSettings {
                account_sid: None,
                auth_token: None,
                verify_service_sid: None,
                verify_api_url: "https://verify.twilio.com".into(),
                messaging_service_sid: None,
                from: None,
                api_url: "https://api.twilio.com".into(),
            },
            expose_dev_outbox: false,
            google: GoogleSettings {
                client_id: None,
                client_secret: None,
                auth_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
                token_url: "https://oauth2.googleapis.com/token".into(),
                jwks_url: "https://www.googleapis.com/oauth2/v3/certs".into(),
                issuers: vec![
                    "https://accounts.google.com".into(),
                    "accounts.google.com".into(),
                ],
            },
            apple: AppleSettings {
                services_id: None,
                team_id: None,
                key_id: None,
                private_key: None,
                auth_url: "https://appleid.apple.com/auth/authorize".into(),
                token_url: "https://appleid.apple.com/auth/token".into(),
                jwks_url: "https://appleid.apple.com/auth/keys".into(),
                issuer: "https://appleid.apple.com".into(),
            },
            iris_base_url: endpoints::IRIS.into(),
            ip_timezone_headers: vec![
                "cloudfront-viewer-time-zone".into(),
                "x-vercel-ip-timezone".into(),
            ],
            trust_forwarded_for: false,
            trusted_proxy_networks: None,
            silicon_apps_url: endpoints::APPS_SITE.into(),
            organizations_url: endpoints::ORGANIZATIONS_SITE.into(),
            organizations_backend_url: endpoints::ORGANIZATIONS_BACKEND.into(),
            interfaces_backend_url: endpoints::INTERFACES_BACKEND.into(),
            ting_url: endpoints::TING_BACKEND.into(),
            docs_url: DEFAULT_DOCS_URL.into(),
            developer_url: if prod {
                DEFAULT_DEVELOPER_URL
            } else {
                DEV_DEVELOPER_URL
            }
            .into(),
            developer_origin: if prod {
                DEFAULT_DEVELOPER_URL
            } else {
                DEV_DEVELOPER_URL
            }
            .into(),
            internal_token: None,
            interfaces_internal_token: None,
            report_recipients: vec![
                "saketdev12@gmail.com".into(),
                "shubhastro2@gmail.com".into(),
                "bugs@teamofsilicons.com".into(),
            ],
            worker_enabled: true,
            webhook_allow_private: !prod,
            federation_allow_loopback: false,
            // Debug lines name accounts and the apps that looked them up: never in production.
            log_filter: if prod { "info" } else { "info,accounts=debug" }.into(),
            min_age: None,
            support_email: None,
            otp_ttl_seconds: CONTRACT_OTP_TTL_SECONDS,
            otp_lock_seconds: CONTRACT_OTP_LOCK_SECONDS,
            access_token_ttl_seconds: CONTRACT_ACCESS_TOKEN_TTL_SECONDS,
        }
    }

    /// Settings for tests: environment `test`, local delivery, dev keys, dev outbox exposed,
    /// worker disabled. Override fields as needed.
    pub fn for_tests() -> Settings {
        let mut s = Settings::defaults(Environment::Test);
        s.expose_dev_outbox = true;
        s.worker_enabled = false;
        s.log_filter = "warn".into();
        s
    }

    /// Reads the process environment. Loads `.env` (current directory or a parent) first unless
    /// the process environment already says ACCOUNTS_ENVIRONMENT=production.
    pub fn from_env() -> Result<Settings, ConfigError> {
        let env_says_production = std::env::var("ACCOUNTS_ENVIRONMENT")
            .ok()
            .and_then(|v| Environment::parse(&v))
            .is_some_and(|e| e.is_production());
        if !env_says_production {
            // A missing .env is normal; a malformed one is reported by the variables it breaks.
            let _ = dotenvy::dotenv();
        }
        Settings::from_lookup(|k| std::env::var(k).ok())
    }

    /// Builds settings from any variable lookup (tests pass a map).
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Settings, ConfigError> {
        let mut r = Reader {
            lookup: &lookup,
            problems: Vec::new(),
        };

        let environment = match r.raw("ACCOUNTS_ENVIRONMENT") {
            None => Environment::Development,
            Some(v) => match Environment::parse(&v) {
                Some(e) => e,
                None => {
                    r.problem(
                        "ACCOUNTS_ENVIRONMENT",
                        format!("'{v}' is not one of development, test, production"),
                    );
                    Environment::Development
                }
            },
        };
        let prod = environment.is_production();
        let mut s = Settings::defaults(environment);

        if let Some(v) = r.raw("ACCOUNTS_BIND_ADDR") {
            match v
                .parse::<SocketAddr>()
                .ok()
                .or_else(|| v.to_socket_addrs().ok().and_then(|mut a| a.next()))
            {
                Some(addr) => s.bind_addr = addr,
                None => r.problem(
                    "ACCOUNTS_BIND_ADDR",
                    format!("'{v}' is not a host:port address like 127.0.0.1:8589"),
                ),
            }
        }

        s.public_url = r.http_url("ACCOUNTS_PUBLIC_URL", DEV_SITE_URL);
        s.backend_url = r.http_url("SILICON_ACCOUNTS_BACKEND_URL", DEV_BACKEND_URL);
        s.site_key = r.secret("ACCOUNTS_SITE_KEY");
        if let Some(key) = &s.site_key
            && key.expose_secret().len() < 32
        {
            r.problem(
                "ACCOUNTS_SITE_KEY",
                "must be at least 32 characters: whoever knows it can claim any visitor address",
            );
        }
        s.public_origin = origin_of(&s.public_url).unwrap_or_else(|| s.public_url.clone());

        let mut extras = Vec::new();
        for o in r.list("ACCOUNTS_EXTRA_ALLOWED_ORIGINS", "") {
            match origin_of(&o) {
                Some(origin) => extras.push(origin),
                None => r.problem(
                    "ACCOUNTS_EXTRA_ALLOWED_ORIGINS",
                    format!("'{o}' is not an http(s) origin like http://localhost:5190"),
                ),
            }
        }
        s.extra_allowed_origins = extras;
        s.profile_directory_app_ids = r.list("ACCOUNTS_PROFILE_DIRECTORY_APP_IDS", "");
        for app_id in &s.profile_directory_app_ids {
            if let Err(message) = crate::ids::validate_app_id(app_id) {
                r.problem("ACCOUNTS_PROFILE_DIRECTORY_APP_IDS", message);
            }
        }
        s.profile_directory_app_ids.sort();
        s.profile_directory_app_ids.dedup();

        if let Some(v) = r.secret("ACCOUNTS_DATABASE_URL") {
            s.database_url = v;
        }
        s.database_max_connections = r.int(
            "ACCOUNTS_DATABASE_MAX_CONNECTIONS",
            i64::from(DEFAULT_DATABASE_CONNECTIONS),
            1,
            1000,
        ) as u32;
        s.server_threads = r.int(
            "ACCOUNTS_SERVER_THREADS",
            DEFAULT_SERVER_THREADS as i64,
            1,
            256,
        ) as usize;

        // Secrets: dev defaults outside production; required (and never the dev values) in production.
        let pepper_given = r.raw("ACCOUNTS_TOKEN_PEPPER").is_some();
        match r.secret("ACCOUNTS_TOKEN_PEPPER") {
            Some(v) => s.token_pepper = v,
            None if prod => r.problem(
                "ACCOUNTS_TOKEN_PEPPER",
                "is required in production (base64url 32 bytes); generate one with `openssl rand -base64 32 | tr '+/' '-_' | tr -d '='`",
            ),
            None => {}
        }
        // Compared as decoded bytes: padded base64url and standard base64 spell the same key.
        match decode_key32(s.token_pepper.expose_secret()) {
            Err(e) => r.problem("ACCOUNTS_TOKEN_PEPPER", e),
            Ok(pepper)
                if prod
                    && pepper_given
                    && decode_key32(DEV_TOKEN_PEPPER).is_ok_and(|dev| dev == pepper) =>
            {
                r.problem(
                    "ACCOUNTS_TOKEN_PEPPER",
                    "is the DEV ONLY value from .env.example; generate a new secret for production",
                )
            }
            Ok(_) => {}
        }

        let keyring_given = r.raw("ACCOUNTS_ENCRYPTION_KEYRING").is_some();
        match r.secret("ACCOUNTS_ENCRYPTION_KEYRING") {
            Some(v) => s.encryption_keyring = v,
            None if prod => r.problem(
                "ACCOUNTS_ENCRYPTION_KEYRING",
                "is required in production, e.g. {\"1\":\"<base64url 32 bytes>\"}",
            ),
            None => {}
        }
        s.encryption_current_version =
            r.int("ACCOUNTS_ENCRYPTION_CURRENT_VERSION", 1, 1, 255) as u8;
        match parse_keyring(s.encryption_keyring.expose_secret()) {
            Ok(ring) => {
                if !ring.contains_key(&s.encryption_current_version) {
                    r.problem(
                        "ACCOUNTS_ENCRYPTION_CURRENT_VERSION",
                        format!(
                            "is {} but ACCOUNTS_ENCRYPTION_KEYRING has no key with that version (it has {})",
                            s.encryption_current_version,
                            ring.keys().map(|k| k.to_string()).collect::<Vec<_>>().join(", ")
                        ),
                    );
                }
                if prod
                    && keyring_given
                    && let Ok(dev) = decode_key32(DEV_ENCRYPTION_KEY)
                    && ring.values().any(|k| *k == dev)
                {
                    r.problem(
                        "ACCOUNTS_ENCRYPTION_KEYRING",
                        "contains the DEV ONLY key from .env.example; generate new keys for production",
                    );
                }
            }
            Err(e) => r.problem("ACCOUNTS_ENCRYPTION_KEYRING", e),
        }

        let jwt_given = r.raw("ACCOUNTS_JWT_PRIVATE_KEY").is_some();
        match r.secret("ACCOUNTS_JWT_PRIVATE_KEY") {
            Some(v) => s.jwt_private_key = v,
            None if prod => r.problem(
                "ACCOUNTS_JWT_PRIVATE_KEY",
                "is required in production: an Ed25519 private key as PKCS#8 PEM (`openssl genpkey -algorithm ed25519`) or a base64url 32-byte seed",
            ),
            None => {}
        }
        match crate::jwt::parse_private_key(s.jwt_private_key.expose_secret()) {
            Ok(key) => {
                if prod
                    && jwt_given
                    && let Ok(dev) = crate::jwt::parse_private_key(DEV_JWT_SEED)
                    && key.to_bytes() == dev.to_bytes()
                {
                    r.problem(
                        "ACCOUNTS_JWT_PRIVATE_KEY",
                        "is the DEV ONLY key from .env.example; generate a new key for production",
                    );
                }
            }
            Err(e) => r.problem("ACCOUNTS_JWT_PRIVATE_KEY", e),
        }
        s.jwt_key_id = r.string("ACCOUNTS_JWT_KEY_ID", DEV_JWT_KEY_ID);
        if let Err(e) = crate::jwt::check_key_id(&s.jwt_key_id) {
            r.problem("ACCOUNTS_JWT_KEY_ID", e);
        }
        if let Some(v) = r.raw("ACCOUNTS_JWT_PUBLIC_KEYS") {
            match crate::jwt::parse_public_keys(&v) {
                Ok(keys) if keys.contains_key(&s.jwt_key_id) => r.problem(
                    "ACCOUNTS_JWT_PUBLIC_KEYS",
                    "names the key in ACCOUNTS_JWT_KEY_ID: every key needs an id of its own, and the signing key is always published",
                ),
                Ok(keys)
                    if prod
                        && crate::jwt::parse_private_key(DEV_JWT_SEED).is_ok_and(|dev| {
                            keys.values().any(|k| *k == dev.verifying_key().to_bytes())
                        }) =>
                {
                    r.problem(
                        "ACCOUNTS_JWT_PUBLIC_KEYS",
                        "holds the DEV ONLY key from .env.example: anyone could sign tokens with it",
                    );
                }
                Ok(keys) => s.jwt_public_keys = keys,
                Err(e) => r.problem("ACCOUNTS_JWT_PUBLIC_KEYS", e),
            }
        }

        s.cookie_secure = r.bool("ACCOUNTS_COOKIE_SECURE", prod);

        s.delivery = match r.raw("ACCOUNTS_DELIVERY") {
            None => DeliveryMode::Local,
            Some(v) => match v.to_ascii_lowercase().as_str() {
                "local" => DeliveryMode::Local,
                "providers" => DeliveryMode::Providers,
                _ => {
                    r.problem(
                        "ACCOUNTS_DELIVERY",
                        format!("'{v}' is not one of local, providers"),
                    );
                    DeliveryMode::Local
                }
            },
        };
        s.postmark.server_token = r.secret("ACCOUNTS_POSTMARK_SERVER_TOKEN");
        s.postmark.from = r.string("ACCOUNTS_POSTMARK_FROM", "accounts@teamofsilicons.com");
        s.postmark.api_url = r.http_url("ACCOUNTS_POSTMARK_API_URL", "https://api.postmarkapp.com");
        s.twilio.account_sid = r.opt("ACCOUNTS_TWILIO_ACCOUNT_SID");
        s.twilio.auth_token = r.secret("ACCOUNTS_TWILIO_AUTH_TOKEN");
        s.twilio.verify_service_sid = r.opt("ACCOUNTS_TWILIO_VERIFY_SERVICE_SID");
        s.twilio.verify_api_url = r.http_url(
            "ACCOUNTS_TWILIO_VERIFY_API_URL",
            "https://verify.twilio.com",
        );
        s.twilio.messaging_service_sid = r.opt("ACCOUNTS_TWILIO_MESSAGING_SERVICE_SID");
        s.twilio.from = r.opt("ACCOUNTS_TWILIO_FROM");
        s.twilio.api_url = r.http_url("ACCOUNTS_TWILIO_API_URL", "https://api.twilio.com");

        s.expose_dev_outbox = r.bool("ACCOUNTS_EXPOSE_DEV_OUTBOX", false);

        s.google.client_id = r.opt("ACCOUNTS_GOOGLE_CLIENT_ID");
        s.google.client_secret = r.secret("ACCOUNTS_GOOGLE_CLIENT_SECRET");
        s.google.auth_url = r.http_url(
            "ACCOUNTS_GOOGLE_AUTH_URL",
            "https://accounts.google.com/o/oauth2/v2/auth",
        );
        s.google.token_url = r.http_url(
            "ACCOUNTS_GOOGLE_TOKEN_URL",
            "https://oauth2.googleapis.com/token",
        );
        s.google.jwks_url = r.http_url(
            "ACCOUNTS_GOOGLE_JWKS_URL",
            "https://www.googleapis.com/oauth2/v3/certs",
        );
        s.google.issuers = r.list(
            "ACCOUNTS_GOOGLE_ISSUERS",
            "https://accounts.google.com,accounts.google.com",
        );
        if s.google.client_id.is_some() != s.google.client_secret.is_some() {
            r.problem(
                "ACCOUNTS_GOOGLE_CLIENT_SECRET",
                "managed Google needs both ACCOUNTS_GOOGLE_CLIENT_ID and ACCOUNTS_GOOGLE_CLIENT_SECRET (set both or neither)",
            );
        }

        s.apple.services_id = r.opt("ACCOUNTS_APPLE_SERVICES_ID");
        s.apple.team_id = r.opt("ACCOUNTS_APPLE_TEAM_ID");
        s.apple.key_id = r.opt("ACCOUNTS_APPLE_KEY_ID");
        s.apple.private_key = r
            .raw("ACCOUNTS_APPLE_PRIVATE_KEY")
            .map(|v| SecretString::from(v.replace("\\n", "\n")));
        s.apple.auth_url = r.http_url(
            "ACCOUNTS_APPLE_AUTH_URL",
            "https://appleid.apple.com/auth/authorize",
        );
        s.apple.token_url = r.http_url(
            "ACCOUNTS_APPLE_TOKEN_URL",
            "https://appleid.apple.com/auth/token",
        );
        s.apple.jwks_url = r.http_url(
            "ACCOUNTS_APPLE_JWKS_URL",
            "https://appleid.apple.com/auth/keys",
        );
        s.apple.issuer = r.string("ACCOUNTS_APPLE_ISSUER", "https://appleid.apple.com");
        let apple_parts = [
            s.apple.services_id.is_some(),
            s.apple.team_id.is_some(),
            s.apple.key_id.is_some(),
            s.apple.private_key.is_some(),
        ];
        if apple_parts.iter().any(|p| *p) && !apple_parts.iter().all(|p| *p) {
            r.problem(
                "ACCOUNTS_APPLE_SERVICES_ID",
                "managed Apple needs all four of ACCOUNTS_APPLE_SERVICES_ID, _TEAM_ID, _KEY_ID and _PRIVATE_KEY (set all or none)",
            );
        }

        s.iris_base_url = r.http_url("ACCOUNTS_IRIS_BASE_URL", endpoints::IRIS);
        s.ip_timezone_headers = r
            .list(
                "ACCOUNTS_IP_TIMEZONE_HEADERS",
                "cloudfront-viewer-time-zone,x-vercel-ip-timezone",
            )
            .into_iter()
            .map(|h| h.to_ascii_lowercase())
            .collect();
        s.trust_forwarded_for = r.bool("ACCOUNTS_TRUST_FORWARDED_FOR", false);
        s.trusted_proxy_networks = r.networks("TRUSTED_PROXY_NETWORKS");
        s.organizations_url =
            r.http_url("SILICON_ORGANIZATIONS_URL", endpoints::ORGANIZATIONS_SITE);
        s.organizations_backend_url = r.http_url(
            "SILICON_ORGANIZATIONS_BACKEND_URL",
            endpoints::ORGANIZATIONS_BACKEND,
        );
        // Browsers load the links this address goes into, so a wrong one must stop the start.
        if let Some(v) = r.opt("SILICON_INTERFACES_BACKEND_URL") {
            let url = v.trim_end_matches('/');
            if origin_of(url).as_deref() == Some(url) && (!prod || url.starts_with("https://")) {
                s.interfaces_backend_url = url.to_string();
            } else {
                r.problem(
                    "SILICON_INTERFACES_BACKEND_URL",
                    "must be an origin like https://backend.interfaces.example.com, without a path; production requires https",
                );
            }
        }
        s.silicon_apps_url = r.http_url("SILICON_APPS_URL", endpoints::APPS_SITE);
        s.docs_url = r.http_url("ACCOUNTS_DOCS_URL", DEFAULT_DOCS_URL);
        let developer_default = if prod {
            DEFAULT_DEVELOPER_URL
        } else {
            DEV_DEVELOPER_URL
        };
        s.developer_url = r.http_url("SILICON_DEVELOPERS_URL", developer_default);
        s.developer_origin = origin_of(&s.developer_url).unwrap_or_else(|| s.developer_url.clone());
        s.internal_token = r.secret("ACCOUNTS_INTERNAL_TOKEN");
        for (var, token) in [
            ("ACCOUNTS_INTERNAL_TOKEN", &s.internal_token),
            (
                "ACCOUNTS_INTERFACES_INTERNAL_TOKEN",
                &r.secret("ACCOUNTS_INTERFACES_INTERNAL_TOKEN"),
            ),
        ] {
            if prod
                && token
                    .as_ref()
                    .is_some_and(|t| PUBLISHED_DEV_INTERNAL_TOKENS.contains(&t.expose_secret()))
            {
                r.problem(
                    var,
                    "is a published development token; set a new random value in production",
                );
            }
        }
        if let Some(t) = &s.internal_token
            && t.expose_secret().len() < 32
        {
            r.problem(
                "ACCOUNTS_INTERNAL_TOKEN",
                "must be at least 32 characters so it can't be guessed",
            );
        }
        s.interfaces_internal_token = r.secret("ACCOUNTS_INTERFACES_INTERNAL_TOKEN");
        if let Some(t) = &s.interfaces_internal_token {
            if t.expose_secret().len() < 32 {
                r.problem(
                    "ACCOUNTS_INTERFACES_INTERNAL_TOKEN",
                    "must be at least 32 characters so it can't be guessed",
                );
            }
            if prod
                && s.internal_token
                    .as_ref()
                    .is_some_and(|apps| apps.expose_secret() == t.expose_secret())
            {
                r.problem(
                    "ACCOUNTS_INTERFACES_INTERNAL_TOKEN",
                    "must differ from ACCOUNTS_INTERNAL_TOKEN in production",
                );
            }
        }
        s.report_recipients = r.list(
            "ACCOUNTS_REPORT_RECIPIENTS",
            "saketdev12@gmail.com,shubhastro2@gmail.com,bugs@teamofsilicons.com",
        );
        for rcpt in s.report_recipients.clone() {
            if crate::normalize::normalize_email(&rcpt).is_err() {
                r.problem(
                    "ACCOUNTS_REPORT_RECIPIENTS",
                    format!("'{rcpt}' is not a valid email address"),
                );
            }
        }
        s.support_email = r.raw("ACCOUNTS_SUPPORT_EMAIL");
        if let Some(address) = &s.support_email
            && crate::normalize::normalize_email(address).is_err()
        {
            r.problem(
                "ACCOUNTS_SUPPORT_EMAIL",
                format!("'{address}' is not a valid email address"),
            );
        }
        s.ting_url = r.http_url("SILICON_TING_BACKEND_URL", endpoints::TING_BACKEND);
        if let Ok(url) = Url::parse(&s.ting_url) {
            if !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
                || url.path() != "/"
                || (prod && url.scheme() != "https")
            {
                r.problem("SILICON_TING_BACKEND_URL", "must be an origin without credentials, path, query or fragment; production requires HTTPS");
            }
        }
        s.worker_enabled = r.bool("ACCOUNTS_WORKER_ENABLED", true);
        s.webhook_allow_private = r.bool("ACCOUNTS_WEBHOOK_ALLOW_PRIVATE", !prod);
        s.federation_allow_loopback = r.bool("ACCOUNTS_FEDERATION_ALLOW_LOOPBACK", false);
        s.log_filter = r.string("ACCOUNTS_LOG_FILTER", &s.log_filter);
        if r.raw("ACCOUNTS_MIN_AGE").is_some() {
            let (youngest, oldest) = (
                i64::from(crate::birth_date::YOUNGEST_LIMIT),
                i64::from(crate::birth_date::OLDEST_LIMIT),
            );
            s.min_age = u8::try_from(r.int("ACCOUNTS_MIN_AGE", 0, youngest, oldest)).ok();
        }
        s.otp_ttl_seconds = r.int(
            "ACCOUNTS_OTP_TTL_SECONDS",
            CONTRACT_OTP_TTL_SECONDS,
            30,
            86_400,
        );
        s.otp_lock_seconds = r.int(
            "ACCOUNTS_OTP_LOCK_SECONDS",
            CONTRACT_OTP_LOCK_SECONDS,
            1,
            3_600,
        );
        s.access_token_ttl_seconds = r.int(
            "ACCOUNTS_ACCESS_TOKEN_TTL_SECONDS",
            CONTRACT_ACCESS_TOKEN_TTL_SECONDS,
            60,
            86_400,
        );

        if prod {
            if s.delivery == DeliveryMode::Local {
                r.problem(
                    "ACCOUNTS_DELIVERY",
                    "is 'local' (codes are never sent); production must use ACCOUNTS_DELIVERY=providers",
                );
            }
            if s.delivery == DeliveryMode::Providers && s.postmark.server_token.is_none() {
                r.problem(
                    "ACCOUNTS_POSTMARK_SERVER_TOKEN",
                    "is required in production: email codes are sent through Postmark",
                );
            }
            if s.expose_dev_outbox {
                r.problem(
                    "ACCOUNTS_EXPOSE_DEV_OUTBOX",
                    "must be false in production: it would expose sign-in codes",
                );
            }
            if s.webhook_allow_private {
                r.problem(
                    "ACCOUNTS_WEBHOOK_ALLOW_PRIVATE",
                    "must be false in production: it turns off the SSRF guard, so anyone who can set a webhook URL could make the service call private, loopback and cloud-metadata addresses",
                );
            }
            if s.federation_allow_loopback {
                r.problem(
                    "ACCOUNTS_FEDERATION_ALLOW_LOOPBACK",
                    "must be false in production: it lets a trusted OIDC issuer live on a loopback address over http, which only a test's mock issuer needs",
                );
            }
            if !s.public_url.starts_with("https://") {
                r.problem(
                    "ACCOUNTS_PUBLIC_URL",
                    format!(
                        "is '{}' but production must be served over https",
                        s.public_url
                    ),
                );
            }
            if !s.backend_url.starts_with("https://") {
                r.problem(
                    "SILICON_ACCOUNTS_BACKEND_URL",
                    format!(
                        "is '{}' but production must hand out https addresses for this service, for example {}",
                        s.backend_url,
                        endpoints::ACCOUNTS_BACKEND
                    ),
                );
            }
            if !s.developer_url.starts_with("https://") {
                r.problem(
                    "SILICON_DEVELOPERS_URL",
                    format!(
                        "is '{}' but production must send developer sign-ins to an https site (its tokens travel on that redirect)",
                        s.developer_url
                    ),
                );
            }
            if !s.cookie_secure {
                r.problem(
                    "ACCOUNTS_COOKIE_SECURE",
                    "must be true in production so session cookies never travel over http",
                );
            }
            if s.otp_ttl_seconds != CONTRACT_OTP_TTL_SECONDS {
                r.problem(
                    "ACCOUNTS_OTP_TTL_SECONDS",
                    format!("must be the contract value {CONTRACT_OTP_TTL_SECONDS} in production"),
                );
            }
            if s.otp_lock_seconds != CONTRACT_OTP_LOCK_SECONDS {
                r.problem(
                    "ACCOUNTS_OTP_LOCK_SECONDS",
                    format!("must be the contract value {CONTRACT_OTP_LOCK_SECONDS} in production"),
                );
            }
            if s.access_token_ttl_seconds != CONTRACT_ACCESS_TOKEN_TTL_SECONDS {
                r.problem(
                    "ACCOUNTS_ACCESS_TOKEN_TTL_SECONDS",
                    format!("must be the contract value {CONTRACT_ACCESS_TOKEN_TTL_SECONDS} in production"),
                );
            }
        }

        if r.problems.is_empty() {
            Ok(s)
        } else {
            Err(ConfigError {
                problems: r.problems,
            })
        }
    }

    /// Token issuer (`iss`): the public URL.
    pub fn issuer(&self) -> &str {
        &self.public_url
    }

    /// Absolute URL of a page on the account site, e.g. `settings.page("/device")`.
    pub fn page(&self, path: &str) -> String {
        if path.starts_with('/') {
            format!("{}{}", self.public_url, path)
        } else {
            format!("{}/{}", self.public_url, path)
        }
    }

    /// Absolute URL on this service, e.g. `settings.backend("/v1/oauth/token")`.
    pub fn backend(&self, path: &str) -> String {
        format!("{}/{}", self.backend_url, path.trim_start_matches('/'))
    }

    /// The link to show for a saved link to a file of Silicon Interfaces (a logo, a sign-in
    /// background): its old address becomes `SILICON_INTERFACES_BACKEND_URL`.
    /// The saved link stays as it is, and so does a link to anywhere else.
    pub fn interface_file(&self, saved: &str) -> String {
        match saved
            .strip_prefix(crate::endpoints::OLD_INTERFACES_BACKEND)
            .filter(|path| path.starts_with("/v1/"))
        {
            Some(path) => format!("{}{path}", self.interfaces_backend_url),
            None => saved.to_string(),
        }
    }

    /// [`Settings::interface_file`] for an interface's logo and the three files its saved branding
    /// can name.
    pub fn interface_files(
        &self,
        logo_url: Option<String>,
        mut branding: serde_json::Value,
    ) -> (Option<String>, serde_json::Value) {
        for key in ["logo_url", "logo_dark_url", "background_image_url"] {
            if let Some(link) = branding.get_mut(key)
                && let Some(saved) = link.as_str()
            {
                *link = self.interface_file(saved).into();
            }
        }
        (logo_url.map(|l| self.interface_file(&l)), branding)
    }

    /// The public origin plus ACCOUNTS_EXTRA_ALLOWED_ORIGINS.
    pub fn allowed_origins(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.public_origin.as_str())
            .chain(self.extra_allowed_origins.iter().map(String::as_str))
    }

    /// The only redirect URI of the first-party app `developer`:
    /// `{SILICON_DEVELOPERS_URL}/auth/callback`.
    pub fn developer_callback_url(&self) -> String {
        format!("{}{DEVELOPER_CALLBACK_PATH}", self.developer_url)
    }

    /// True when `uri` is exactly the developer platform's callback (the redirect rule of the
    /// first-party app `developer`; surrounding whitespace is ignored, nothing else is).
    pub fn developer_redirect_allowed(&self, uri: &str) -> bool {
        uri.trim() == self.developer_callback_url()
    }

    /// True when `origin` (an Origin header value) is the site or an extra allowed origin.
    pub fn is_allowed_origin(&self, origin: &str) -> bool {
        let o = origin.trim().trim_end_matches('/');
        self.allowed_origins().any(|a| a.eq_ignore_ascii_case(o))
    }

    /// True when outbound email can be sent (Postmark configured and delivery = providers).
    pub fn email_delivery_configured(&self) -> bool {
        self.delivery == DeliveryMode::Local || self.postmark.server_token.is_some()
    }

    /// True when SMS can be sent (Twilio configured, or local delivery that never sends).
    pub fn sms_delivery_configured(&self) -> bool {
        self.delivery == DeliveryMode::Local || self.twilio.configured()
    }

    /// True when SMS OTPs are sent and checked through Twilio Verify.
    pub fn sms_uses_twilio_verify(&self) -> bool {
        self.delivery == DeliveryMode::Providers && self.twilio.verify_configured()
    }

    /// True when the dev outbox endpoint may be served.
    pub fn dev_outbox_enabled(&self) -> bool {
        self.expose_dev_outbox && !self.environment.is_production()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn development_defaults_work_out_of_the_box() {
        let s = Settings::from_lookup(lookup(&[])).expect("defaults are valid");
        assert_eq!(s.environment, Environment::Development);
        // The API listens on 8589 behind the account site, which serves the public 8590.
        assert_eq!(s.bind_addr, SocketAddr::from(([127, 0, 0, 1], 8589)));
        assert_eq!(
            s.docs_url,
            "https://developers.teamofsilicons.com/docs/accounts"
        );
        assert_eq!(s.developer_url, "http://localhost:8600");
        assert_eq!(
            s.developer_callback_url(),
            "http://localhost:8600/auth/callback"
        );
        assert_eq!(s.public_url, "http://localhost:8590");
        assert_eq!(s.public_origin, "http://localhost:8590");
        assert_eq!(s.backend_url, "http://localhost:8589");
        assert!(s.site_key.is_none());
        assert!(!s.cookie_secure);
        assert!(s.webhook_allow_private);
        assert_eq!(s.delivery, DeliveryMode::Local);
        assert_eq!(s.report_recipients.len(), 3);
        assert!(s.is_allowed_origin("http://localhost:8590"));
        assert!(!s.is_allowed_origin("http://localhost:5190"));
        assert!(s.profile_directory_app_ids.is_empty());
    }

    #[test]
    fn extra_public_keys_are_checked() {
        let (_, seed) = crate::jwt::JwtKeys::generate("x", "http://localhost").unwrap();
        let key = crate::jwt::parse_private_key(&seed).unwrap();
        let public = crate::crypto::b64url(&key.verifying_key().to_bytes());
        let read =
            |value: &str| Settings::from_lookup(lookup(&[("ACCOUNTS_JWT_PUBLIC_KEYS", value)]));
        let s = read(&format!(r#"{{"2027-01":"{public}"}}"#)).unwrap();
        assert_eq!(s.jwt_public_keys["2027-01"], key.verifying_key().to_bytes());
        assert!(read("").unwrap().jwt_public_keys.is_empty());
        for wrong in [
            "2027-01".to_string(),
            r#"{"2027-01":"short"}"#.to_string(),
            // A point that accepts signatures nobody made.
            format!(r#"{{"2027-01":"{}"}}"#, crate::crypto::b64url(&[0; 32])),
            format!(r#"{{"a key":"{public}"}}"#),
            format!(r#"{{"{DEV_JWT_KEY_ID}":"{public}"}}"#),
        ] {
            assert!(read(&wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn directory_access_requires_explicit_app_ids() {
        let s = Settings::from_lookup(lookup(&[(
            "ACCOUNTS_PROFILE_DIRECTORY_APP_IDS",
            " silicon-contacts, silicon-contacts ",
        )]))
        .unwrap();
        assert_eq!(s.profile_directory_app_ids, ["silicon-contacts"]);
        assert!(
            Settings::from_lookup(lookup(&[("ACCOUNTS_PROFILE_DIRECTORY_APP_IDS", "*")])).is_err()
        );
    }

    #[test]
    fn parses_values_and_reports_every_problem() {
        let s = Settings::from_lookup(lookup(&[
            ("ACCOUNTS_PUBLIC_URL", "https://account.example.test/"),
            (
                "ACCOUNTS_EXTRA_ALLOWED_ORIGINS",
                "http://localhost:5190, http://127.0.0.1:5190/",
            ),
            ("ACCOUNTS_DELIVERY", "providers"),
            ("ACCOUNTS_IP_TIMEZONE_HEADERS", "X-Test-TZ"),
            ("ACCOUNTS_DOCS_URL", "https://docs.example.test/accounts/"),
            ("SILICON_DEVELOPERS_URL", "http://localhost:8600/"),
        ]))
        .expect("valid");
        assert_eq!(s.docs_url, "https://docs.example.test/accounts");
        assert_eq!(s.developer_url, "http://localhost:8600");
        assert_eq!(s.developer_origin, "http://localhost:8600");
        assert!(s.developer_redirect_allowed("http://localhost:8600/auth/callback"));
        assert!(s.developer_redirect_allowed(" http://localhost:8600/auth/callback "));
        assert!(!s.developer_redirect_allowed("http://localhost:8600/auth/callback?x=1"));
        assert!(!s.developer_redirect_allowed("http://localhost:8601/auth/callback"));
        assert!(!s.developer_redirect_allowed("http://localhost:8600/"));
        assert!(
            !s.is_allowed_origin("http://localhost:8600"),
            "the developer platform is a server-side client: it never needs the cookie CSRF allowance"
        );
        assert_eq!(s.public_url, "https://account.example.test");
        assert_eq!(
            s.extra_allowed_origins,
            vec!["http://localhost:5190", "http://127.0.0.1:5190"]
        );
        assert!(s.is_allowed_origin("http://localhost:5190"));
        assert_eq!(s.ip_timezone_headers, vec!["x-test-tz"]);

        let err = Settings::from_lookup(lookup(&[
            ("ACCOUNTS_COOKIE_SECURE", "maybe"),
            ("ACCOUNTS_BIND_ADDR", "nope"),
            ("ACCOUNTS_TOKEN_PEPPER", "short"),
        ]))
        .expect_err("invalid");
        let vars: Vec<_> = err.problems.iter().map(|p| p.var.as_str()).collect();
        assert!(vars.contains(&"ACCOUNTS_COOKIE_SECURE"));
        assert!(vars.contains(&"ACCOUNTS_BIND_ADDR"));
        assert!(vars.contains(&"ACCOUNTS_TOKEN_PEPPER"));
        assert!(err.to_string().contains("ACCOUNTS_BIND_ADDR"));
    }

    #[test]
    fn production_refuses_dev_secrets_and_local_delivery() {
        let err = Settings::from_lookup(lookup(&[
            ("ACCOUNTS_ENVIRONMENT", "production"),
            ("ACCOUNTS_TOKEN_PEPPER", DEV_TOKEN_PEPPER),
            (
                "ACCOUNTS_ENCRYPTION_KEYRING",
                &format!("{{\"1\":\"{DEV_ENCRYPTION_KEY}\"}}"),
            ),
            ("ACCOUNTS_JWT_PRIVATE_KEY", DEV_JWT_SEED),
            ("ACCOUNTS_EXPOSE_DEV_OUTBOX", "true"),
            ("ACCOUNTS_WEBHOOK_ALLOW_PRIVATE", "true"),
            ("SILICON_DEVELOPERS_URL", "http://localhost:8600"),
            ("ACCOUNTS_INTERNAL_TOKEN", PUBLISHED_DEV_INTERNAL_TOKENS[0]),
            (
                "ACCOUNTS_INTERFACES_INTERNAL_TOKEN",
                PUBLISHED_DEV_INTERNAL_TOKENS[1],
            ),
        ]))
        .expect_err("must refuse");
        let vars: Vec<_> = err.problems.iter().map(|p| p.var.as_str()).collect();
        for v in [
            "ACCOUNTS_TOKEN_PEPPER",
            "ACCOUNTS_ENCRYPTION_KEYRING",
            "ACCOUNTS_JWT_PRIVATE_KEY",
            "ACCOUNTS_DELIVERY",
            "ACCOUNTS_EXPOSE_DEV_OUTBOX",
            "ACCOUNTS_PUBLIC_URL",
            "ACCOUNTS_WEBHOOK_ALLOW_PRIVATE",
            "SILICON_DEVELOPERS_URL",
            "ACCOUNTS_INTERNAL_TOKEN",
            "ACCOUNTS_INTERFACES_INTERNAL_TOKEN",
        ] {
            assert!(vars.contains(&v), "expected a problem for {v}: {err}");
        }

        let missing = Settings::from_lookup(lookup(&[("ACCOUNTS_ENVIRONMENT", "production")]))
            .expect_err("refuse");
        let vars: Vec<_> = missing.problems.iter().map(|p| p.var.as_str()).collect();
        assert!(vars.contains(&"ACCOUNTS_TOKEN_PEPPER"));
        assert!(vars.contains(&"ACCOUNTS_ENCRYPTION_KEYRING"));
        assert!(vars.contains(&"ACCOUNTS_JWT_PRIVATE_KEY"));
    }

    #[test]
    fn production_refuses_every_spelling_of_the_dev_pepper() {
        let padded = format!("{DEV_TOKEN_PEPPER}=");
        let standard = padded.replace('-', "+").replace('_', "/");
        assert_ne!(standard, padded, "the dev pepper has - or _ to respell");
        for spelling in [
            padded.as_str(),
            standard.as_str(),
            &format!(" {DEV_TOKEN_PEPPER} "),
        ] {
            assert_eq!(
                decode_key32(spelling).ok(),
                decode_key32(DEV_TOKEN_PEPPER).ok(),
                "{spelling} is the same key"
            );
            let err = Settings::from_lookup(lookup(&[
                ("ACCOUNTS_ENVIRONMENT", "production"),
                ("ACCOUNTS_TOKEN_PEPPER", spelling),
            ]))
            .expect_err("must refuse");
            assert!(
                err.problems
                    .iter()
                    .any(|p| p.var == "ACCOUNTS_TOKEN_PEPPER" && p.message.contains("DEV ONLY")),
                "{spelling}: {err}"
            );
        }
    }

    #[test]
    fn production_accepts_real_secrets() {
        let s = Settings::from_lookup(lookup(&[
            ("ACCOUNTS_ENVIRONMENT", "production"),
            ("ACCOUNTS_PUBLIC_URL", "https://accounts.teamofsilicons.com"),
            ("SILICON_ACCOUNTS_BACKEND_URL", endpoints::ACCOUNTS_BACKEND),
            (
                "ACCOUNTS_TOKEN_PEPPER",
                "ZGVmZ2hpamtsbW5vcHFyc3R1dnd4eXp7fH1-f4CBgoM",
            ),
            (
                "ACCOUNTS_ENCRYPTION_KEYRING",
                "{\"2\":\"yMnKy8zNzs_Q0dLT1NXW19jZ2tvc3d7f4OHi4-Tl5uc\"}",
            ),
            ("ACCOUNTS_ENCRYPTION_CURRENT_VERSION", "2"),
            (
                "ACCOUNTS_JWT_PRIVATE_KEY",
                "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8",
            ),
            ("ACCOUNTS_DELIVERY", "providers"),
            ("ACCOUNTS_POSTMARK_SERVER_TOKEN", "pm-token"),
        ]))
        .expect("valid production settings");
        // Debug lines name accounts and the apps that looked them up.
        assert_eq!(s.log_filter, "info");
        assert_eq!(s.developer_url, "https://developers.teamofsilicons.com");
        assert_eq!(s.issuer(), "https://accounts.teamofsilicons.com");
        assert_eq!(
            s.backend("/v1/oauth/token"),
            "https://backend.accounts.teamofsilicons.com/v1/oauth/token"
        );
        assert_eq!(
            s.page("/device"),
            "https://accounts.teamofsilicons.com/device"
        );
        assert!(s.cookie_secure);
        assert!(!s.webhook_allow_private);
        assert_eq!(s.encryption_current_version, 2);
    }

    #[test]
    fn saved_interface_links_are_shown_with_the_new_address() {
        use serde_json::json;
        const OLD: &str = "https://api.interfaces.teamofsilicons.com/v1/files";
        const NEW: &str = "https://backend.interfaces.acme.test/v1/files";
        let own = "https://cdn.example/https://api.interfaces.teamofsilicons.com/v1/files/x.png";
        let logo = Some(format!("{OLD}/a.png?v=2"));
        let branding = json!({"logo_url":format!("{OLD}/b.png"),"logo_dark_url":own,
            "background_image_url":format!("{OLD}/d.png"),"primary_color":"#112233"});

        let mut s = Settings::for_tests();
        assert_eq!(
            s.interface_files(logo.clone(), json!({})).0.as_deref(),
            Some("https://backend.interfaces.teamofsilicons.com/v1/files/a.png?v=2"),
            "with the address every deployment has unless it sets its own"
        );
        s.interfaces_backend_url = "https://backend.interfaces.acme.test".into();
        let shown = s.interface_files(logo, branding);
        assert_eq!(
            shown,
            (
                Some(format!("{NEW}/a.png?v=2")),
                json!({"logo_url":format!("{NEW}/b.png"),"logo_dark_url":own,
                    "background_image_url":format!("{NEW}/d.png"),"primary_color":"#112233"}),
            )
        );
        assert_eq!(s.interface_files(shown.0.clone(), shown.1.clone()), shown);
        let other = "https://api.interfaces.teamofsilicons.com.example/v1/f.png";
        assert_eq!(s.interface_file(other), other);
        assert_eq!(s.interface_files(None, json!({})), (None, json!({})));
    }

    #[test]
    fn production_needs_an_https_backend_address() {
        let production = |extra: &[(&str, &str)]| {
            let mut pairs = vec![
                ("ACCOUNTS_ENVIRONMENT", "production"),
                ("ACCOUNTS_PUBLIC_URL", "https://accounts.example.test"),
            ];
            pairs.extend_from_slice(extra);
            Settings::from_lookup(lookup(&pairs))
                .expect_err("the secrets are missing")
                .problems
                .into_iter()
                .any(|p| p.var == "SILICON_ACCOUNTS_BACKEND_URL")
        };
        assert!(production(&[]), "forgotten");
        assert!(production(&[(
            "SILICON_ACCOUNTS_BACKEND_URL",
            "http://backend.example.test"
        )]));
        assert!(!production(&[(
            "SILICON_ACCOUNTS_BACKEND_URL",
            "https://backend.example.test"
        )]));
    }

    /// A company runs everything on its own domain: nothing keeps a teamofsilicons.com address
    /// once its setting is given.
    #[test]
    fn every_address_can_be_changed() {
        let s = Settings::from_lookup(lookup(&[
            ("ACCOUNTS_PUBLIC_URL", "https://accounts.acme.test"),
            (
                "SILICON_ACCOUNTS_BACKEND_URL",
                "https://backend.accounts.acme.test/",
            ),
            ("SILICON_DEVELOPERS_URL", "https://developers.acme.test"),
            ("SILICON_APPS_URL", "https://apps.acme.test"),
            ("SILICON_ORGANIZATIONS_URL", "https://orgs.acme.test"),
            (
                "SILICON_ORGANIZATIONS_BACKEND_URL",
                "https://backend.orgs.acme.test",
            ),
            ("SILICON_TING_BACKEND_URL", "https://backend.ting.acme.test"),
            ("ACCOUNTS_IRIS_BASE_URL", "https://iris.acme.test"),
            ("ACCOUNTS_DOCS_URL", "https://docs.acme.test"),
        ]))
        .expect("valid");
        assert_eq!(s.issuer(), "https://accounts.acme.test");
        assert_eq!(
            s.backend("v1/me"),
            "https://backend.accounts.acme.test/v1/me"
        );
        for (address, host) in [
            (&s.developer_url, "developers"),
            (&s.silicon_apps_url, "apps"),
            (&s.organizations_url, "orgs"),
            (&s.organizations_backend_url, "backend.orgs"),
            (&s.ting_url, "backend.ting"),
            (&s.iris_base_url, "iris"),
            (&s.docs_url, "docs"),
        ] {
            assert_eq!(*address, format!("https://{host}.acme.test"));
        }
    }

    #[test]
    fn the_interfaces_backend_is_an_origin() {
        let read = |value: &str| {
            Settings::from_lookup(lookup(&[("SILICON_INTERFACES_BACKEND_URL", value)]))
                .map(|s| s.interfaces_backend_url)
        };
        assert_eq!(
            Settings::from_lookup(lookup(&[]))
                .expect("valid")
                .interfaces_backend_url,
            "https://backend.interfaces.teamofsilicons.com"
        );
        assert_eq!(
            read("https://backend.interfaces.acme.test/").expect("valid"),
            "https://backend.interfaces.acme.test"
        );
        for wrong in ["backend.interfaces.acme.test", "https://acme.test/v1"] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_site_key_must_be_long() {
        let key = "k".repeat(32);
        let s = Settings::from_lookup(lookup(&[("ACCOUNTS_SITE_KEY", &key)])).expect("valid");
        assert!(s.site_key.is_some());
        let err = Settings::from_lookup(lookup(&[("ACCOUNTS_SITE_KEY", "short")]))
            .expect_err("too short");
        assert_eq!(err.problems[0].var, "ACCOUNTS_SITE_KEY");
        assert!(!err.to_string().contains("short"), "never shows the value");
    }

    #[test]
    fn production_refuses_loopback_federation_issuers() {
        let err = Settings::from_lookup(lookup(&[
            ("ACCOUNTS_ENVIRONMENT", "production"),
            ("ACCOUNTS_PUBLIC_URL", "https://accounts.teamofsilicons.com"),
            ("SILICON_ACCOUNTS_BACKEND_URL", endpoints::ACCOUNTS_BACKEND),
            (
                "ACCOUNTS_TOKEN_PEPPER",
                "ZGVmZ2hpamtsbW5vcHFyc3R1dnd4eXp7fH1-f4CBgoM",
            ),
            (
                "ACCOUNTS_ENCRYPTION_KEYRING",
                "{\"2\":\"yMnKy8zNzs_Q0dLT1NXW19jZ2tvc3d7f4OHi4-Tl5uc\"}",
            ),
            ("ACCOUNTS_ENCRYPTION_CURRENT_VERSION", "2"),
            (
                "ACCOUNTS_JWT_PRIVATE_KEY",
                "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8",
            ),
            ("ACCOUNTS_DELIVERY", "providers"),
            ("ACCOUNTS_POSTMARK_SERVER_TOKEN", "pm-token"),
            ("ACCOUNTS_FEDERATION_ALLOW_LOOPBACK", "true"),
        ]))
        .expect_err("must refuse");
        let vars: Vec<_> = err.problems.iter().map(|p| p.var.as_str()).collect();
        assert_eq!(vars, vec!["ACCOUNTS_FEDERATION_ALLOW_LOOPBACK"], "{err}");
        assert!(!Settings::for_tests().federation_allow_loopback);
    }

    #[test]
    fn keyring_and_key_parsing_messages_are_precise() {
        assert!(parse_keyring("{}").expect_err("empty").contains("no keys"));
        assert!(
            parse_keyring("{\"0\":\"x\"}")
                .expect_err("version 0")
                .contains("versions must be numbers")
        );
        assert!(
            decode_key32("AAEC")
                .expect_err("short")
                .contains("exactly 32")
        );
        assert!(decode_key32(DEV_TOKEN_PEPPER).is_ok());
    }

    #[test]
    fn a_broken_network_list_stops_the_start() {
        let read = |v: &str| Settings::from_lookup(lookup(&[("TRUSTED_PROXY_NETWORKS", v)]));
        assert_eq!(read(" ").expect("not set").trusted_proxy_networks, None);
        let networks = read("10.0.0.0/16, 2001:db8::/32,192.0.2.7")
            .expect("valid")
            .trusted_proxy_networks
            .expect("set");
        assert_eq!(networks.len(), 3);
        assert!(networks[2].contains(&IpAddr::from([192, 0, 2, 7])));
        for broken in [
            "10.0.0.0/33",
            "10.0.0.0/16,",
            ",",
            "vpc",
            "10.0.0.0/16 10.1.0.0/16",
            "::ffff:10.0.0.0/104",
        ] {
            let e = read(broken).expect_err(broken).to_string();
            assert!(e.contains("TRUSTED_PROXY_NETWORKS"), "{broken}: {e}");
        }
    }

    #[test]
    fn retired_variables_are_found_and_never_read() {
        for var in RETIRED_VARIABLES {
            assert!(!VARIABLES.contains(var), "{var} is both read and retired");
        }
        let set: HashMap<&str, &str> = [
            ("ACCOUNTS_TELEMETRY_ENABLED", "true"),
            ("SPACE_STATION_HOME", ""),
            ("ACCOUNTS_PUBLIC_URL", "http://localhost:8590"),
        ]
        .into_iter()
        .collect();
        let lookup = |k: &str| set.get(k).map(|v| (*v).to_owned());
        assert_eq!(
            retired_variables_set(lookup),
            vec!["ACCOUNTS_TELEMETRY_ENABLED", "SPACE_STATION_HOME"]
        );
        // A deployment that still sets them starts as before.
        let with_old = |k: &str| match k {
            "ACCOUNTS_TELEMETRY_ENABLED" => Some("true".to_owned()),
            "ACCOUNTS_TELEMETRY_TABLE_KEY" => Some("old-key".to_owned()),
            _ => None,
        };
        assert!(Settings::from_lookup(with_old).is_ok());
        assert!(retired_variables_set(|_| None).is_empty());
    }

    #[test]
    fn production_names_what_is_missing() {
        let names = |lookup: &dyn Fn(&str) -> Option<String>| -> Vec<&'static str> {
            missing_in_production(lookup)
                .into_iter()
                .map(|(var, _)| var)
                .collect()
        };
        assert_eq!(names(&|_| None).len(), WANTED_IN_PRODUCTION.len());
        assert!(names(&|_| Some("set".to_owned())).is_empty());
        let empty_key =
            |k: &str| Some(if k == "ACCOUNTS_SITE_KEY" { " " } else { "set" }.to_owned());
        assert_eq!(names(&empty_key), ["ACCOUNTS_SITE_KEY"]);
        for (var, _) in WANTED_IN_PRODUCTION {
            assert!(VARIABLES.contains(&var), "{var} is not a setting");
        }
    }

    #[test]
    fn env_example_is_valid_and_complete() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.env.example");
        let mut map = HashMap::new();
        for item in dotenvy::from_path_iter(&path).expect("read .env.example") {
            let (k, v) = item.expect("valid .env.example line");
            map.insert(k, v);
        }
        for var in VARIABLES {
            assert!(map.contains_key(*var), "{var} is missing from .env.example");
        }
        for key in map.keys() {
            assert!(
                VARIABLES.contains(&key.as_str()),
                "{key} in .env.example is not a known variable"
            );
        }
        let s = Settings::from_lookup(|k| map.get(k).cloned()).expect(".env.example parses");
        assert_eq!(s.environment, Environment::Development);
        assert_eq!(s.token_pepper.expose_secret(), DEV_TOKEN_PEPPER);
        assert_eq!(s.extra_allowed_origins, vec!["http://127.0.0.1:8590"]);
        assert_eq!(s.bind_addr.port(), 8589);
        assert!(s.dev_outbox_enabled());
    }

    #[test]
    fn twilio_verify_config_enables_sms_without_messaging_service() {
        let s = Settings::from_lookup(lookup(&[
            ("ACCOUNTS_DELIVERY", "providers"),
            ("ACCOUNTS_TWILIO_ACCOUNT_SID", "AC1234"),
            ("ACCOUNTS_TWILIO_AUTH_TOKEN", "secret"),
            ("ACCOUNTS_TWILIO_VERIFY_SERVICE_SID", "VA1234"),
            ("ACCOUNTS_TWILIO_VERIFY_API_URL", "http://127.0.0.1:9999/"),
        ]))
        .expect("valid verify settings");
        assert!(s.twilio.verify_configured());
        assert!(!s.twilio.messaging_configured());
        assert!(s.twilio.configured());
        assert!(s.sms_delivery_configured());
        assert!(s.sms_uses_twilio_verify());
        assert_eq!(s.twilio.verify_api_url, "http://127.0.0.1:9999");

        // Local delivery never uses Twilio Verify even when the SID is set.
        let local = Settings::from_lookup(lookup(&[
            ("ACCOUNTS_DELIVERY", "local"),
            ("ACCOUNTS_TWILIO_ACCOUNT_SID", "AC1234"),
            ("ACCOUNTS_TWILIO_AUTH_TOKEN", "secret"),
            ("ACCOUNTS_TWILIO_VERIFY_SERVICE_SID", "VA1234"),
        ]))
        .expect("valid local settings");
        assert!(!local.sms_uses_twilio_verify());
    }
}
