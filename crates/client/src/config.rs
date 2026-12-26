//! Optional configuration from environment variables. The client itself never reads the
//! environment; call [`Config::from_env`] when you want to.

use std::time::Duration;

use crate::app::AppClient;
use crate::client::AccountsClient;
use crate::endpoints::DEFAULT_BASE_URL;
use crate::error::{Error, Result};

/// Client configuration read from the environment.
///
/// | variable | meaning |
/// |---|---|
/// | `SILICON_ACCOUNTS_BACKEND_URL` | the Silicon Accounts backend (default [`DEFAULT_BASE_URL`]) |
/// | `ACCOUNTS_APP_ID` / `ACCOUNTS_APP_SECRET` | app credentials |
/// | `ACCOUNTS_TIMEOUT_SECONDS` | request timeout (default 30) |
/// | `ACCOUNTS_ALLOW_INSECURE_HTTP` | `1` allows plain http to hosts other than this machine |
///
/// `ACCOUNTS_URL`, the name before 0.10.0, is not read. When only that one is set,
/// [`Config::from_env`] fails instead of sending your app's secret to the default Accounts.
///
/// Silicon Accounts records no telemetry: `ACCOUNTS_TELEMETRY` is ignored.
#[derive(Clone, PartialEq, Eq)]
pub struct Config {
    /// The address of the Silicon Accounts backend.
    pub base_url: String,
    /// App id, when acting as an app.
    pub app_id: Option<String>,
    /// App secret, when acting as an app.
    pub app_secret: Option<String>,
    /// Ignored: Silicon Accounts records no telemetry. Always false unless set by hand.
    #[deprecated(
        since = "0.6.0",
        note = "Silicon Accounts records no telemetry; this field is ignored"
    )]
    pub telemetry: bool,
    /// Request timeout.
    pub timeout: Duration,
    /// Allow plain http to remote hosts.
    pub allow_insecure_http: bool,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("base_url", &self.base_url)
            .field("app_id", &self.app_id)
            .field("app_secret", &self.app_secret.as_ref().map(|_| "…"))
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl Default for Config {
    #[allow(deprecated)]
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.to_owned(),
            app_id: None,
            app_secret: None,
            telemetry: false,
            timeout: Duration::from_secs(30),
            allow_insecure_http: false,
        }
    }
}

/// Parses a boolean-ish environment value: `1/true/yes/on` → true, `0/false/no/off` → false.
pub fn parse_flag(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

impl Config {
    /// Reads the variables in the table above.
    pub fn from_env() -> Result<Self> {
        Self::read(|name| std::env::var(name).ok())
    }

    fn read(variable: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let get = |name: &str| {
            variable(name)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let mut config = Self::default();
        if let Some(url) = get("SILICON_ACCOUNTS_BACKEND_URL") {
            config.base_url = url;
        } else if get("ACCOUNTS_URL").is_some() {
            return Err(Error::invalid_input(
                "ACCOUNTS_URL is set, but it is no longer read.",
                "Set SILICON_ACCOUNTS_BACKEND_URL to the address of your Silicon Accounts backend instead, or unset ACCOUNTS_URL to use the default one.",
            ));
        }
        config.app_id = get("ACCOUNTS_APP_ID");
        config.app_secret = get("ACCOUNTS_APP_SECRET");
        if let Some(value) = get("ACCOUNTS_TIMEOUT_SECONDS") {
            let seconds: u64 = value.parse().map_err(|_| {
                Error::invalid_input(
                    format!("ACCOUNTS_TIMEOUT_SECONDS is `{value}`, which is not a whole number of seconds."),
                    "Set it to a number such as 30.",
                )
            })?;
            config.timeout = Duration::from_secs(seconds.max(1));
        }
        if let Some(value) = get("ACCOUNTS_ALLOW_INSECURE_HTTP") {
            config.allow_insecure_http = parse_flag(&value).unwrap_or(false);
        }
        Ok(config)
    }

    /// Builds a client from this configuration.
    pub fn client(&self) -> Result<AccountsClient> {
        AccountsClient::builder()
            .base_url(&self.base_url)
            .timeout(self.timeout)
            .allow_insecure_http(self.allow_insecure_http)
            .build()
    }

    /// The app client, when both `app_id` and `app_secret` are set.
    pub fn app_client<'a>(&self, client: &'a AccountsClient) -> Option<AppClient<'a>> {
        match (&self.app_id, &self.app_secret) {
            (Some(id), Some(secret)) => Some(client.as_app(id.clone(), secret.clone())),
            _ => None,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn read(variables: &[(&str, &str)]) -> Result<Config> {
        Config::read(|name| {
            variables
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| (*v).to_owned())
        })
    }

    #[test]
    fn the_backend_address_has_one_name() {
        assert_eq!(read(&[]).unwrap().base_url, DEFAULT_BASE_URL);
        let new = ("SILICON_ACCOUNTS_BACKEND_URL", "https://b.company.example");
        let old = ("ACCOUNTS_URL", "https://accounts.company.example");
        assert_eq!(read(&[new]).unwrap().base_url, new.1);
        assert_eq!(read(&[new, old]).unwrap().base_url, new.1);
        // The old name is never used, and never quietly replaced by the default Accounts.
        let err = read(&[old]).unwrap_err();
        assert!(err.hint().unwrap().contains(new.0), "{err}");
        assert_eq!(
            read(&[("ACCOUNTS_URL", " ")]).unwrap().base_url,
            DEFAULT_BASE_URL
        );
    }
}
