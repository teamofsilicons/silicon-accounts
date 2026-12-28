//! The client is given one address, the backend. The issuer and the pages people open are on
//! other addresses, which it reads from the backend and never builds itself.

#![allow(clippy::unwrap_used)]

mod common;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::{Mock, Reply};
use ed25519_dalek::SigningKey;
use ed25519_dalek::pkcs8::EncodePrivateKey;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde_json::{Value, json};
use silicon_accounts_client::{
    AccountsClient, AuthorizeParams, DEFAULT_BASE_URL, Error, SiliconSigningKey, TokenError,
    VerifyOptions, verify_access_token,
};

const DISCOVERY: &str = "/.well-known/openid-configuration";
/// A company's own Accounts: its pages, and the name in its tokens.
const COMPANY: &str = "https://accounts.company.example";

fn discovery(mock: &Mock, site: &str) -> Reply {
    Reply::json(
        200,
        json!({
            "issuer": site,
            "authorization_endpoint": format!("{site}/authorize"),
            "token_endpoint": format!("{}/v1/oauth/token", mock.url),
            "jwks_uri": format!("{}/.well-known/jwks.json", mock.url),
        }),
    )
}

/// The mock is the backend, on 127.0.0.1; its pages and its issuer are on `COMPANY`.
async fn company() -> (Mock, AccountsClient) {
    let mock = Mock::start().await;
    mock.on("GET", DISCOVERY, discovery(&mock, COMPANY));
    let client = AccountsClient::new(&mock.url).unwrap();
    (mock, client)
}

fn access_token(key: &SigningKey, issuer: &str) -> String {
    let der = key.to_pkcs8_der().unwrap();
    let mut header = Header::new(Algorithm::EdDSA);
    header.kid = Some("k1".into());
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let claims = json!({ "iss": issuer, "sub": "a8K", "aud": "briefcase", "exp": now + 600,
        "fid": "f1", "mid": "briefcase:a8K" });
    encode(&header, &claims, &EncodingKey::from_ed_der(der.as_bytes())).unwrap()
}

fn key_set(key: &SigningKey) -> Reply {
    let x = URL_SAFE_NO_PAD.encode(key.verifying_key().as_bytes());
    Reply::json(
        200,
        json!({ "keys": [{ "kty": "OKP", "crv": "Ed25519", "kid": "k1", "x": x }] }),
    )
}

#[test]
fn the_default_is_the_backend() {
    assert_eq!(
        DEFAULT_BASE_URL,
        "https://backend.accounts.teamofsilicons.com"
    );
    let client = AccountsClient::builder().build().unwrap();
    assert_eq!(
        client.base_url().host_str(),
        Some("backend.accounts.teamofsilicons.com")
    );
}

#[tokio::test]
async fn a_company_sets_only_the_backend_address() {
    let (mock, client) = company().await;

    let page = client
        .authorize_url(&AuthorizeParams::new("briefcase", "https://b.example/cb").state("s1"))
        .await
        .unwrap();
    assert_eq!(
        page.as_str(),
        "https://accounts.company.example/authorize?response_type=code&app_id=briefcase&redirect_uri=https%3A%2F%2Fb.example%2Fcb&state=s1"
    );
    let page = client
        .as_interface("potato", None)
        .authorize_url("https://potato.example/cb", "s1", "c1")
        .await
        .unwrap();
    assert_eq!(
        page.as_str(),
        "https://accounts.company.example/interface-authorize?interface_id=potato&redirect_uri=https%3A%2F%2Fpotato.example%2Fcb&state=s1&code_challenge=c1&code_challenge_method=S256"
    );
    assert_eq!(client.issuer().await.unwrap(), COMPANY);

    // A signed assertion is for this Accounts by name, so no other Accounts accepts it.
    mock.on(
        "POST",
        "/v1/silicons/login",
        Reply::json(200, json!({ "access_token": "at", "expires_in": 1800 })),
    );
    client
        .silicon_login_with_key("si:scout", &SiliconSigningKey::generate(), None, None)
        .await
        .unwrap();
    let body = mock.requests_to("POST", "/v1/silicons/login")[0].json();
    let claims = body["assertion"].as_str().unwrap().split('.').nth(1);
    let claims: Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims.unwrap()).unwrap()).unwrap();
    assert_eq!(claims["aud"], COMPANY);

    // Everything above, and every clone, needed one read of the document.
    client.clone().issuer().await.unwrap();
    assert_eq!(mock.requests_to("GET", DISCOVERY).len(), 1);
}

#[tokio::test]
async fn a_token_of_another_accounts_is_refused() {
    let (mock, client) = company().await;
    let key = SigningKey::from_bytes(&[7; 32]);
    mock.on("GET", "/.well-known/jwks.json", key_set(&key));
    let jwks = client.jwks().await.unwrap();
    assert_eq!(jwks.issuer.as_deref(), Some(COMPANY));

    let app = client.as_app("briefcase", "sa_app_x");
    let own = access_token(&key, COMPANY);
    assert_eq!(
        app.verify_access_token_locally(&jwks, &own).unwrap().sub,
        "a8K"
    );

    // Signed with the same key, so the issuer is all that tells them apart. The backend's own
    // address is not the issuer either.
    for issuer in ["https://accounts.teamofsilicons.com", mock.url.as_str()] {
        let other = access_token(&key, issuer);
        for result in [
            app.verify_access_token_locally(&jwks, &other),
            verify_access_token(&jwks, &other, &VerifyOptions::for_app("briefcase")),
        ] {
            let err = result.unwrap_err();
            assert!(
                matches!(&err, Error::Token(TokenError::WrongIssuer { expected }) if expected == COMPANY),
                "{err}"
            );
        }
    }
}

#[tokio::test]
async fn the_issuer_stays_the_one_read_first() {
    let mock = Mock::start().await;
    mock.on("GET", DISCOVERY, discovery(&mock, COMPANY));
    mock.on("GET", DISCOVERY, discovery(&mock, "https://evil.example"));
    let key = SigningKey::from_bytes(&[7; 32]);
    mock.on("GET", "/.well-known/jwks.json", key_set(&key));
    let client = AccountsClient::new(&mock.url).unwrap();

    assert_eq!(client.issuer().await.unwrap(), COMPANY);
    assert_eq!(client.oidc_discovery().await.unwrap().issuer, COMPANY);
    let jwks = client.jwks().await.unwrap();
    let evil = access_token(&key, "https://evil.example");
    assert!(
        client
            .as_app("briefcase", "sa_app_x")
            .verify_access_token_locally(&jwks, &evil)
            .is_err()
    );
}

#[tokio::test]
async fn an_unencrypted_document_is_refused_and_not_kept() {
    let mock = Mock::start().await;
    mock.on(
        "GET",
        DISCOVERY,
        discovery(&mock, "http://accounts.company.example"),
    );
    mock.on("GET", DISCOVERY, discovery(&mock, COMPANY));
    let client = AccountsClient::new(&mock.url).unwrap();

    let params = AuthorizeParams::new("briefcase", "https://b.example/cb");
    let err = client.authorize_url(&params).await.unwrap_err();
    assert_eq!(err.code(), "unexpected_response");
    assert!(err.message().contains("isn't https"), "{err}");
    // The next call reads it again.
    let page = client.authorize_url(&params).await.unwrap();
    assert!(page.as_str().starts_with(COMPANY));
}

#[test]
fn http_is_only_for_this_machine() {
    for refused in [
        "http://backend.accounts.teamofsilicons.com",
        "http://192.168.1.10:8589",
        "http://localhost.company.example",
        "ws://localhost:8589",
    ] {
        assert!(AccountsClient::new(refused).is_err(), "{refused}");
    }
    for accepted in [
        "https://backend.accounts.company.example",
        "http://localhost:8589",
        "http://127.0.0.1:8589",
        "http://[::1]:8589",
    ] {
        assert!(AccountsClient::new(accepted).is_ok(), "{accepted}");
    }
}
