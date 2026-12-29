//! OIDC discovery (`/.well-known/openid-configuration`), the same document as OAuth 2.0
//! authorization server metadata (`/.well-known/oauth-authorization-server`, RFC 8414), the
//! JWKS (`/.well-known/jwks.json`) and the SPIFFE bundle (`/.well-known/spiffe-bundle.json`).
//!
//! The issuer is `ACCOUNTS_PUBLIC_URL`, a name that stays the same wherever the service runs. The
//! sign-in page is on the account site; every other endpoint is on this service
//! (`SILICON_ACCOUNTS_BACKEND_URL`). Standard libraries look for the document at the issuer, so the
//! account site answers it too, from `web/lib/server/openid-configuration.json`; a test here keeps
//! that file and [`document`] the same, so change both. Access tokens and
//! `id_tokens` are `EdDSA` (Ed25519) JWTs whose `kid` names the key in the JWKS. Identity tokens
//! (a Silicon's OIDC tokens for outside services such as AWS STS, Google Cloud and Microsoft
//! Entra, which don't accept EdDSA) are RS256 with their own key, published in the same JWKS
//! after the Ed25519 key. Both documents are public and may be cached for 5 minutes (CORS `*`
//! comes from the server's middleware).

use accounts_core::AppState;
use accounts_core::models::Scope;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::respond::cacheable;
use crate::token::{
    DEVICE_CODE_GRANT_TYPE, JWT_BEARER_GRANT_TYPE, SLT_GRANT_TYPE, TOKEN_EXCHANGE_GRANT_TYPE,
};

/// Seconds clients may cache discovery and the JWKS.
const CACHE_SECONDS: u32 = 300;

/// `GET /.well-known/openid-configuration`.
pub(crate) async fn openid_configuration(State(state): State<AppState>) -> Response {
    cacheable(&document(&state), CACHE_SECONDS)
}

/// `GET /.well-known/jwks.json`: the Ed25519 keys, the one that signs first, then the RS256
/// identity-token key. When that one can't be read (the database is down), the others are still served,
/// but not for long: outside verifiers would cache a set without the RS256 key.
pub(crate) async fn jwks(State(state): State<AppState>) -> Response {
    let mut keys = state.keys.jwt.jwks();
    match state.identity_signer().await {
        Ok(signer) => keys.push(signer.jwk().clone()),
        Err(e) => {
            tracing::error!(error = %e.message, "the identity-token key could not be loaded for the JWKS");
            return cacheable(&json!({ "keys": keys }), 10);
        }
    }
    cacheable(&json!({ "keys": keys }), CACHE_SECONDS)
}

/// `GET /.well-known/oauth-authorization-server` (RFC 8414): the discovery document under the
/// name OAuth clients and identity providers that don't speak OpenID Connect look for.
pub(crate) async fn authorization_server(State(state): State<AppState>) -> Response {
    cacheable(&document(&state), CACHE_SECONDS)
}

/// `GET /.well-known/spiffe-bundle.json`: the SPIFFE bundle of this deployment's trust domain
/// (the host of its public URL), for services that take a Silicon's identity token as a
/// JWT-SVID. It holds the identity-token key marked `use: jwt-svid`; readers of a bundle
/// ignore keys marked any other way, which is why the JWKS itself won't do. When the key
/// can't be read the answer is that error (503 `database_unavailable` when the database is
/// down), never an empty bundle: an empty bundle tells readers every SVID of the trust domain
/// is revoked.
pub(crate) async fn spiffe_bundle(State(state): State<AppState>) -> Response {
    match state.identity_signer().await {
        Ok(signer) => cacheable(&signer.spiffe_bundle(), CACHE_SECONDS),
        Err(e) => {
            tracing::error!(error = %e.message, "the identity-token key could not be loaded for the SPIFFE bundle");
            e.into_response()
        }
    }
}

/// The discovery document.
fn document(state: &AppState) -> Value {
    let s = &state.settings;
    let client_auth = ["client_secret_basic", "client_secret_post"];
    json!({
        "issuer": s.issuer(),
        "authorization_endpoint": s.page("/authorize"),
        "token_endpoint": s.backend("/v1/oauth/token"),
        "userinfo_endpoint": s.backend("/v1/userinfo"),
        "jwks_uri": s.backend("/.well-known/jwks.json"),
        "revocation_endpoint": s.backend("/v1/oauth/revoke"),
        "introspection_endpoint": s.backend("/v1/oauth/introspect"),
        "device_authorization_endpoint": s.backend("/v1/device/authorize"),
        "service_documentation": s.docs_url,
        "response_types_supported": ["code"],
        "response_modes_supported": ["query"],
        "grant_types_supported": [
            "authorization_code",
            "refresh_token",
            DEVICE_CODE_GRANT_TYPE,
            SLT_GRANT_TYPE,
            JWT_BEARER_GRANT_TYPE,
            TOKEN_EXCHANGE_GRANT_TYPE,
        ],
        "subject_types_supported": ["public"],
        // EdDSA: id_tokens for apps. RS256: identity tokens for outside services.
        "id_token_signing_alg_values_supported": ["EdDSA", "RS256"],
        "scopes_supported": Scope::ALL.iter().map(Scope::as_str).collect::<Vec<_>>(),
        "claims_supported": [
            "iss", "sub", "aud", "exp", "iat", "auth_time", "nonce",
            "name", "picture", "preferred_username",
            "email", "email_verified", "phone_number", "phone_number_verified",
            "zoneinfo", "birthdate",
        ],
        // `none`: public clients (the first-party CLI, and apps' tools with `device_flow` or
        // `public_client` on) send client_id alone.
        "token_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post", "none"],
        "revocation_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post", "none"],
        "introspection_endpoint_auth_methods_supported": client_auth,
        "code_challenge_methods_supported": ["S256", "plain"],
        "prompt_values_supported": ["none", "login", "consent", "select_account"],
        "claims_parameter_supported": false,
        "request_parameter_supported": false,
        "request_uri_parameter_supported": false,
    })
}
