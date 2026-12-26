//! What a Silicon Accounts backend says about itself: the token issuer and the sign-in page.
//!
//! Both live on other addresses than the backend, and the issuer is a name that is never built
//! from the backend address. The client reads `/.well-known/openid-configuration` once, checks
//! it, and keeps it for as long as the client lives, so the issuer can't change under a running
//! app.

use url::Url;

use crate::client::{AccountsClient, Auth, sent_encrypted};
use crate::error::{Error, Result};
use crate::types::OidcDiscovery;

impl AccountsClient {
    /// `GET /.well-known/openid-configuration`: the issuer and the addresses of this Accounts.
    ///
    /// Read once and kept: later calls, and clones of this client, get the same document without
    /// a request. A document whose issuer or endpoints aren't https (http is fine on this
    /// machine) is refused, and nothing is kept until a good one was read.
    pub async fn oidc_discovery(&self) -> Result<OidcDiscovery> {
        self.discovery().await.cloned()
    }

    /// The issuer: `iss` of every token of this Accounts, e.g.
    /// `https://accounts.teamofsilicons.com`. It is a name, not the address the client calls.
    pub async fn issuer(&self) -> Result<&str> {
        Ok(&self.discovery().await?.issuer)
    }

    async fn discovery(&self) -> Result<&OidcDiscovery> {
        self.discovery
            .get_or_try_init(|| async {
                let url = self.endpoint(&[".well-known", "openid-configuration"]);
                let document: OidcDiscovery = self.get(url, Auth::None).await?;
                check(&document, self.allow_insecure_http)?;
                Ok(document)
            })
            .await
    }

    /// The hosted sign-in page (`authorization_endpoint`).
    pub(crate) async fn sign_in_page(&self) -> Result<Url> {
        let page = &self.discovery().await?.authorization_endpoint;
        Url::parse(page).map_err(|e| refused("authorization_endpoint", page, &e.to_string()))
    }

    /// The page called `name` next to the sign-in page.
    pub(crate) async fn page_beside_sign_in(&self, name: &str) -> Result<Url> {
        let mut page = self.sign_in_page().await?;
        page.set_query(None);
        if let Ok(mut path) = page.path_segments_mut() {
            path.pop_if_empty().pop().push(name);
        }
        Ok(page)
    }
}

/// Refuses a document that would send people or tokens somewhere unencrypted.
fn check(document: &OidcDiscovery, allow_insecure_http: bool) -> Result<()> {
    let required = [
        ("issuer", &document.issuer),
        ("authorization_endpoint", &document.authorization_endpoint),
        ("token_endpoint", &document.token_endpoint),
        ("jwks_uri", &document.jwks_uri),
    ];
    let optional = [
        ("userinfo_endpoint", &document.userinfo_endpoint),
        ("revocation_endpoint", &document.revocation_endpoint),
        ("introspection_endpoint", &document.introspection_endpoint),
        (
            "device_authorization_endpoint",
            &document.device_authorization_endpoint,
        ),
    ];
    let given = optional
        .into_iter()
        .filter_map(|(name, value)| value.as_ref().map(|value| (name, value)));
    for (name, value) in required.into_iter().chain(given) {
        let url = Url::parse(value).map_err(|e| refused(name, value, &e.to_string()))?;
        if !sent_encrypted(&url, allow_insecure_http) {
            return Err(refused(name, value, "it isn't https"));
        }
        if url.host().is_none() || !url.username().is_empty() || url.password().is_some() {
            return Err(refused(name, value, "it must be a plain web address"));
        }
        if url.fragment().is_some() || (name == "issuer" && url.query().is_some()) {
            return Err(refused(name, value, "it has a query string or fragment"));
        }
    }
    Ok(())
}

fn refused(name: &str, value: &str, why: &str) -> Error {
    Error::decode(
        format!(
            "Silicon Accounts names `{value}` as its {name}, which this client refuses: {why}."
        ),
        "Make sure the address is a Silicon Accounts backend, and that it is set up with https addresses (http only works on this machine).",
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn document() -> Value {
        json!({
            "issuer": "https://accounts.company.example",
            "authorization_endpoint": "https://accounts.company.example/authorize",
            "token_endpoint": "https://backend.accounts.company.example/v1/oauth/token",
            "jwks_uri": "https://backend.accounts.company.example/.well-known/jwks.json"
        })
    }

    fn checked(name: &str, value: &str, allow_insecure_http: bool) -> Result<()> {
        let mut document = document();
        document[name] = json!(value);
        check(
            &serde_json::from_value(document).unwrap(),
            allow_insecure_http,
        )
    }

    #[test]
    fn every_address_must_be_https_except_on_this_machine() {
        check(&serde_json::from_value(document()).unwrap(), false).unwrap();
        for name in [
            "issuer",
            "authorization_endpoint",
            "token_endpoint",
            "jwks_uri",
            "userinfo_endpoint",
            "revocation_endpoint",
            "introspection_endpoint",
            "device_authorization_endpoint",
        ] {
            let err = checked(name, "http://accounts.company.example/x", false).unwrap_err();
            assert!(err.message().contains(name), "{err}");
            assert!(err.message().contains("isn't https"), "{err}");
            for local in [
                "http://localhost:8590/x",
                "http://127.0.0.1:8590/x",
                "http://[::1]:8590/x",
            ] {
                checked(name, local, false).unwrap();
            }
            for bad in [
                "",
                "accounts.company.example",
                "javascript:alert(1)",
                "ftp://accounts.company.example/x",
                "https://user:pass@accounts.company.example/x",
                "https://accounts.company.example/x#y",
                // Only the host counts, not what it looks like.
                "http://localhost.company.example/x",
                "http://127.0.0.1.company.example/x",
            ] {
                assert!(checked(name, bad, false).is_err(), "{name} = {bad}");
            }
            // The switch for a trusted network covers these addresses too.
            checked(name, "http://accounts.internal/x", true).unwrap();
        }
        assert!(checked("issuer", "https://accounts.company.example?x=1", false).is_err());
    }
}
