//! GET /.well-known/openid-configuration and /.well-known/jwks.json.

use accounts_core::test_support::{Req, TestContext};
use serde_json::{Value, json};

use crate::common::*;

#[tokio::test]
async fn the_discovery_document_describes_every_endpoint() {
    let ctx = TestContext::new().await;
    let r = ctx
        .call(router(), Req::get("/.well-known/openid-configuration"))
        .await;
    assert_eq!(r.status, 200);
    assert_eq!(header(&r, "cache-control"), "public, max-age=300");
    let d = &r.json;
    // The issuer is the account site's address and stays so wherever the service runs; only the
    // sign-in page is there, everything a program calls is on this service.
    let site = ctx.state.settings.public_url.clone();
    let base = ctx.state.settings.backend_url.clone();
    assert_ne!(site, base);
    assert_eq!(d["issuer"], site.as_str());
    assert_eq!(d["authorization_endpoint"], format!("{site}/authorize"));
    assert_eq!(d["service_documentation"], ctx.state.settings.docs_url);
    for (field, path) in [
        ("token_endpoint", "/v1/oauth/token"),
        ("userinfo_endpoint", "/v1/userinfo"),
        ("jwks_uri", "/.well-known/jwks.json"),
        ("revocation_endpoint", "/v1/oauth/revoke"),
        ("introspection_endpoint", "/v1/oauth/introspect"),
        ("device_authorization_endpoint", "/v1/device/authorize"),
    ] {
        assert_eq!(d[field], format!("{base}{path}"), "{field}");
    }
    assert_eq!(d["response_types_supported"], json!(["code"]));
    assert_eq!(
        d["grant_types_supported"],
        json!([
            "authorization_code",
            "refresh_token",
            "urn:ietf:params:oauth:grant-type:device_code",
            "urn:silicon:params:oauth:grant-type:slt",
            "urn:ietf:params:oauth:grant-type:jwt-bearer",
            "urn:ietf:params:oauth:grant-type:token-exchange"
        ])
    );
    assert_eq!(
        d["code_challenge_methods_supported"],
        json!(["S256", "plain"])
    );
    // EdDSA for apps' id_tokens, RS256 for identity tokens (cloud providers don't take EdDSA).
    assert_eq!(
        d["id_token_signing_alg_values_supported"],
        json!(["EdDSA", "RS256"])
    );
    assert_eq!(d["subject_types_supported"], json!(["public"]));
    assert_eq!(
        d["token_endpoint_auth_methods_supported"],
        json!(["client_secret_basic", "client_secret_post", "none"])
    );
    let scopes: Vec<&str> = d["scopes_supported"]
        .as_array()
        .expect("scopes")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for scope in [
        "openid",
        "profile",
        "email",
        "phone",
        "dob",
        "timezone",
        "offline_access",
    ] {
        assert!(scopes.contains(&scope), "{scope} missing from {scopes:?}");
    }
    let claims = d["claims_supported"].as_array().expect("claims");
    for claim in [
        "sub",
        "email_verified",
        "phone_number",
        "zoneinfo",
        "birthdate",
        "nonce",
    ] {
        assert!(claims.contains(&json!(claim)), "{claim}");
    }
}

#[tokio::test]
async fn the_jwks_publishes_the_signing_key() {
    let ctx = TestContext::new().await;
    let r = ctx.call(router(), Req::get("/.well-known/jwks.json")).await;
    assert_eq!(r.status, 200);
    assert_eq!(header(&r, "cache-control"), "public, max-age=300");
    let keys = r.json["keys"].as_array().expect("keys");
    // The Ed25519 key first, then the RS256 key of identity tokens.
    assert_eq!(keys.len(), 2);
    assert_eq!(keys[1]["kty"], "RSA");
    assert_eq!(keys[1]["alg"], "RS256");
    assert!(keys[1].get("d").is_none(), "never the private key");
    let k = &keys[0];
    assert_eq!(k["kty"], "OKP");
    assert_eq!(k["crv"], "Ed25519");
    assert_eq!(k["alg"], "EdDSA");
    assert_eq!(k["use"], "sig");
    assert_eq!(k["kid"], ctx.state.settings.jwt_key_id.as_str());
    assert_eq!(s(k, "x").len(), 43, "base64url of 32 bytes");
    assert!(k.get("d").is_none(), "never the private key");
}

/// The account site answers the discovery document itself at the issuer, from a file in `web/`
/// (`web/lib/server/openid-configuration.ts` fills in the two addresses). Both must say the same.
#[tokio::test]
async fn the_account_site_serves_the_same_document() {
    let ctx = TestContext::new().await;
    let settings = &ctx.state.settings;
    assert_eq!(settings.docs_url, accounts_core::endpoints::DOCS_SITE);
    let site = include_str!("../../../../web/lib/server/openid-configuration.json")
        .replace("{site}", &settings.public_url)
        .replace("{backend}", &settings.backend_url);
    let site: Value = serde_json::from_str(&site).expect("the site's document");
    for name in ["openid-configuration", "oauth-authorization-server"] {
        let r = ctx
            .call(router(), Req::get(&format!("/.well-known/{name}")))
            .await;
        assert_eq!(r.json, site, "{name}");
    }
}
