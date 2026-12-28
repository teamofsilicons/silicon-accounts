//! Workload identity federation against a mock OIDC issuer on a loopback port (the test-only
//! ACCOUNTS_FEDERATION_ALLOW_LOOPBACK): a custodian trusts the issuer for tokens whose claims
//! match, a CI job exchanges its token at the token endpoint (RFC 8693) for the Silicon's
//! access token, and every refusal: wrong audience, wrong claim, expired, replayed jti, unknown
//! key, removed trust, private-address issuer.

use std::sync::{Arc, Mutex};

use accounts_core::test_support::{Req, Resp, TestContext, call, test_settings};
use axum::routing::get;
use base64::Engine as _;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use p256::elliptic_curve::sec1::ToSec1Point;
use p256::pkcs8::EncodePrivateKey;
use rsa::pkcs8::DecodePrivateKey;
use rsa::traits::PublicKeyParts;
use serde_json::{Value, json};

const EXCHANGE: &str = "urn:ietf:params:oauth:grant-type:token-exchange";
const JWT_TYPE: &str = "urn:ietf:params:oauth:token-type:jwt";
const RSA_PEM: &str = include_str!("fixtures/mock-issuer-rsa.pem");

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// A signing key of the mock issuer and its public JWK.
struct IssuerKey {
    kid: String,
    alg: Algorithm,
    encoding: EncodingKey,
    jwk: Value,
}

fn ec_key(seed: u8, kid: &str) -> IssuerKey {
    let secret = p256::SecretKey::from_slice(&[seed; 32]).expect("p256 key");
    let der = secret.to_pkcs8_der().expect("pkcs8");
    let point = secret.public_key().to_sec1_point(false);
    IssuerKey {
        kid: kid.into(),
        alg: Algorithm::ES256,
        encoding: EncodingKey::from_ec_der(der.as_bytes()),
        jwk: json!({
            "kty": "EC", "crv": "P-256", "kid": kid, "use": "sig", "alg": "ES256",
            "x": b64(point.x().expect("x")), "y": b64(point.y().expect("y")),
        }),
    }
}

fn rsa_key(kid: &str) -> IssuerKey {
    let key = rsa::PrivateKey::from_pkcs8_pem(RSA_PEM).expect("rsa pem");
    let public = key.to_public_key();
    IssuerKey {
        kid: kid.into(),
        alg: Algorithm::RS256,
        encoding: EncodingKey::from_rsa_pem(RSA_PEM.as_bytes()).expect("rsa encoding"),
        jwk: json!({
            "kty": "RSA", "kid": kid, "use": "sig", "alg": "RS256",
            "n": b64(&public.n().to_be_bytes_trimmed_vartime()),
            "e": b64(&public.e().to_be_bytes_trimmed_vartime()),
        }),
    }
}

/// A mock OIDC issuer: discovery and a JWKS whose keys a test can change.
struct MockIssuer {
    url: String,
    keys: Arc<Mutex<Vec<Value>>>,
    fetches: Arc<Mutex<u32>>,
}

impl MockIssuer {
    async fn start() -> MockIssuer {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let url = format!("http://{}", listener.local_addr().expect("addr"));
        let keys: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
        let fetches = Arc::new(Mutex::new(0u32));
        let (doc_url, jwks_keys, jwks_fetches) = (url.clone(), keys.clone(), fetches.clone());
        let app = axum::Router::new()
            .route(
                "/.well-known/openid-configuration",
                get(move || {
                    let url = doc_url.clone();
                    async move {
                        axum::Json(json!({
                            "issuer": url,
                            "jwks_uri": format!("{url}/jwks"),
                            "response_types_supported": ["id_token"],
                            "subject_types_supported": ["public"],
                            "id_token_signing_alg_values_supported": ["RS256", "ES256"],
                        }))
                    }
                }),
            )
            .route(
                "/jwks",
                get(move || {
                    let keys = jwks_keys.clone();
                    let fetches = jwks_fetches.clone();
                    async move {
                        *fetches.lock().expect("lock") += 1;
                        let keys = keys.lock().expect("lock").clone();
                        axum::Json(json!({ "keys": keys }))
                    }
                }),
            );
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        MockIssuer { url, keys, fetches }
    }

    fn publish(&self, key: &IssuerKey) {
        self.keys.lock().expect("lock").push(key.jwk.clone());
    }

    fn fetches(&self) -> u32 {
        *self.fetches.lock().expect("lock")
    }

    /// A token like a CI job gets: GitHub-style claims, overridable.
    fn token(&self, key: &IssuerKey, overrides: Value) -> String {
        let mut claims = json!({
            "iss": self.url,
            "aud": "http://localhost:8590",
            "sub": "repo:acme/scout:ref:refs/heads/main",
            "repository": "acme/scout",
            "ref": "refs/heads/main",
            "iat": now(),
            "nbf": now() - 5,
            "exp": now() + 300,
            "jti": format!("jti-{}", uuid::Uuid::new_v4()),
        });
        if let (Some(c), Some(o)) = (claims.as_object_mut(), overrides.as_object()) {
            for (k, v) in o {
                if v.is_null() {
                    c.remove(k);
                } else {
                    c.insert(k.clone(), v.clone());
                }
            }
        }
        let mut header = Header::new(key.alg);
        header.kid = Some(key.kid.clone());
        jsonwebtoken::encode(&header, &claims, &key.encoding).expect("sign")
    }
}

async fn send(ctx: &TestContext, req: Req) -> Resp {
    call(accounts_server::build_router(ctx.state.clone()), req).await
}

async fn context() -> TestContext {
    let mut settings = test_settings();
    settings.federation_allow_loopback = true;
    TestContext::with_settings(settings).await
}

async fn exchange(ctx: &TestContext, silicon: &str, token: &str) -> Resp {
    send(
        ctx,
        Req::post("/v1/oauth/token").form(&[
            ("grant_type", EXCHANGE),
            ("subject_token", token),
            ("subject_token_type", JWT_TYPE),
            ("silicon", silicon),
        ]),
    )
    .await
}

fn description(r: &Resp) -> String {
    r.json["error_description"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

async fn trust(ctx: &TestContext, token: &str, silicon: &str, body: Value) -> Resp {
    send(
        ctx,
        Req::post(&format!("/v1/silicons/{silicon}/federations"))
            .bearer(token)
            .json(body),
    )
    .await
}

async fn signins(ctx: &TestContext, uuid: &str) -> Vec<(String, String)> {
    sqlx::query_as("select method, outcome from signin_history where account_uuid = $1 order by id")
        .bind(uuid)
        .fetch_all(&ctx.state.db)
        .await
        .expect("history")
}

#[tokio::test]
async fn a_ci_job_signs_a_silicon_in_with_its_own_token() {
    let ctx = context().await;
    let issuer = MockIssuer::start().await;
    let ec = ec_key(7, "ec-1");
    issuer.publish(&ec);
    let custodian = ctx.carbon().await;
    let (silicon, _stk) = ctx.silicon(&custodian.uuid).await;
    let handle = silicon.handle.clone().expect("si:id");
    let custodian_token = ctx.first_party_tokens(&custodian).await.access_token;

    // The custodian trusts the issuer for one repository and branch.
    let r = trust(
        &ctx,
        &custodian_token,
        &handle,
        json!({"issuer": issuer.url, "conditions": {"repository": "acme/scout", "ref": "refs/heads/main"}, "name": "deploys"}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.json);
    let federation_id = r.json["id"].as_str().expect("id").to_string();
    assert_eq!(
        r.json["audience"], "http://localhost:8590",
        "the default audience is our URL"
    );
    assert_eq!(r.json["conditions"]["repository"], "acme/scout");
    assert_eq!(r.json["created_by"], custodian.uuid.as_str());
    // The same trust again is a conflict, and the Silicon sees its trusts.
    let again = trust(
        &ctx,
        &custodian_token,
        &handle,
        json!({"issuer": issuer.url, "conditions": {"ref": "refs/heads/main", "repository": "acme/scout"}}),
    )
    .await;
    assert_eq!(again.status, 409, "{}", again.json);
    assert_eq!(again.error_code(), Some("federation_exists"));
    // Its webhook and stream hear about it.
    let added: i64 = sqlx::query_scalar(
        "select count(*) from webhook_events where target_kind = 'silicon' and target_id = $1 and type = 'silicon.federation.added'",
    )
    .bind(&silicon.uuid)
    .fetch_one(&ctx.state.db)
    .await
    .expect("events");
    assert_eq!(added, 1);

    // The job exchanges its token. Its token lives 5 minutes, so the sign-in is one access
    // token long (30 minutes): it never outlives the outside token by more than that.
    let r = exchange(&ctx, &handle, &issuer.token(&ec, json!({}))).await;
    assert_eq!(r.status, 200, "{}", r.json);
    assert_eq!(
        r.json["issued_token_type"],
        "urn:ietf:params:oauth:token-type:access_token"
    );
    assert_eq!(r.json["token_type"], "Bearer");
    // One access token: it expires with the sign-in, whose end the database set a moment
    // before the token was signed (so a second may have passed).
    let expires_in = r.json["expires_in"].as_i64().expect("expires_in");
    assert!((1795..=1800).contains(&expires_in), "{}", r.json);
    assert!(r.json["refresh_token"].is_string(), "{}", r.json);
    let ends = time::OffsetDateTime::parse(
        r.json["refresh_token_expires_at"].as_str().expect("ends"),
        &time::format_description::well_known::Rfc3339,
    )
    .expect("rfc3339")
    .unix_timestamp();
    assert!((ends - (now() + 1800)).abs() <= 5, "{}", r.json);
    assert_eq!(header(&r, "cache-control"), Some("no-store"));
    let access = r.json["access_token"].as_str().expect("token").to_string();
    let me = send(&ctx, Req::get("/v1/me").bearer(&access)).await;
    assert_eq!(me.status, 200, "{}", me.json);
    assert_eq!(me.json["uuid"], silicon.uuid.as_str());
    assert_eq!(
        signins(&ctx, &silicon.uuid).await,
        vec![("federated".to_string(), "success".to_string())]
    );
    let sessions = send(&ctx, Req::get("/v1/me/sessions").bearer(&access)).await;
    let current = sessions.json["items"]
        .as_array()
        .and_then(|items| items.iter().find(|s| s["current"] == true))
        .cloned()
        .expect("current session");
    assert_eq!(current["origin"], "federated");
    let listed = send(
        &ctx,
        Req::get(&format!("/v1/silicons/{handle}/federations")).bearer(&access),
    )
    .await;
    assert!(
        listed.json["items"][0]["last_used_at"].is_string(),
        "{}",
        listed.json
    );

    // A session from an outside token acts as the Silicon, but never adds a way in.
    let r = trust(
        &ctx,
        &access,
        &handle,
        json!({"issuer": issuer.url, "conditions": {"repository": "acme/other"}}),
    )
    .await;
    assert_eq!(r.status, 403, "{}", r.json);
    assert_eq!(r.error_code(), Some("federated_session"));
    let r = send(
        &ctx,
        Req::post(&format!("/v1/silicons/{handle}/keys"))
            .bearer(&access)
            .json(json!({"public_key": b64(&[3u8; 32])})),
    )
    .await;
    assert_eq!(r.status, 403, "{}", r.json);

    // The custodian's allow-list of apps still decides short-lived tokens.
    let (app, _) = ctx.app("remind").await;
    let r = send(
        &ctx,
        Req::put(&format!("/v1/me/silicons/{}/allowed-apps", silicon.uuid))
            .bearer(&custodian_token)
            .json(json!({"allowed_apps": []})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.json);
    let r = send(
        &ctx,
        Req::post("/v1/me/short-lived-tokens")
            .bearer(&access)
            .json(json!({"app_id": app.app_id})),
    )
    .await;
    assert_eq!(r.status, 403, "{}", r.json);
    assert_eq!(r.error_code(), Some("app_not_allowed"));

    // Removing the trust ends the sign-in it started and refuses new tokens.
    let r = send(
        &ctx,
        Req::delete(&format!(
            "/v1/silicons/{handle}/federations/{federation_id}"
        ))
        .bearer(&custodian_token),
    )
    .await;
    assert_eq!(r.status, 204, "{}", r.json);
    let me = send(&ctx, Req::get("/v1/me").bearer(&access)).await;
    assert_eq!(me.status, 401, "{}", me.json);
    let r = exchange(&ctx, &handle, &issuer.token(&ec, json!({}))).await;
    assert_eq!(r.status, 400, "{}", r.json);
    assert_eq!(r.json["error"], "invalid_grant");
    assert!(
        description(&r).contains("doesn't trust tokens from"),
        "{}",
        r.json
    );
    let removed: i64 = sqlx::query_scalar(
        "select count(*) from webhook_events where target_kind = 'silicon' and target_id = $1 and type = 'silicon.federation.removed'",
    )
    .bind(&silicon.uuid)
    .fetch_one(&ctx.state.db)
    .await
    .expect("events");
    assert_eq!(removed, 1);
}

fn header<'a>(r: &'a Resp, name: &str) -> Option<&'a str> {
    r.headers.get(name).and_then(|v| v.to_str().ok())
}

#[tokio::test]
async fn every_part_of_the_token_is_checked() {
    let ctx = context().await;
    let issuer = MockIssuer::start().await;
    let ec = ec_key(9, "ec-1");
    let rs = rsa_key("rsa-1");
    issuer.publish(&ec);
    issuer.publish(&rs);
    let custodian = ctx.carbon().await;
    let (silicon, _stk) = ctx.silicon(&custodian.uuid).await;
    let handle = silicon.handle.clone().expect("si:id");
    let silicon_token = ctx.first_party_tokens(&silicon).await.access_token;

    // The Silicon itself may trust an issuer too, with its own audience.
    let r = trust(
        &ctx,
        &silicon_token,
        &silicon.uuid,
        json!({"issuer": format!("{}/", issuer.url), "audience": "https://accounts.teamofsilicons.com", "conditions": {"repository": "acme/scout", "environment": "production"}}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.json);
    assert_eq!(
        r.json["issuer"],
        issuer.url.as_str(),
        "stored without the trailing slash"
    );
    let good = json!({"aud": "https://accounts.teamofsilicons.com", "environment": "production"});

    // Good, signed with RS256 like GitHub Actions does.
    let r = exchange(&ctx, &handle, &issuer.token(&rs, good.clone())).await;
    assert_eq!(r.status, 200, "{}", r.json);

    let refused = |r: &Resp, needle: &str| {
        assert_eq!(r.status, 400, "{}", r.json);
        assert_eq!(r.json["error"], "invalid_grant", "{}", r.json);
        assert!(
            description(r).contains(needle),
            "expected '{needle}' in {}",
            r.json
        );
    };
    // Wrong audience.
    let mut wrong_aud = good.clone();
    wrong_aud["aud"] = json!("https://elsewhere.example");
    let r = exchange(&ctx, &handle, &issuer.token(&ec, wrong_aud)).await;
    refused(&r, "aud");
    // Wrong claim value, and a missing one.
    let mut wrong_claim = good.clone();
    wrong_claim["repository"] = json!("mallory/scout");
    let r = exchange(&ctx, &handle, &issuer.token(&ec, wrong_claim)).await;
    refused(&r, "'repository' (the token has 'mallory/scout')");
    let mut missing = good.clone();
    missing["environment"] = Value::Null;
    let r = exchange(&ctx, &handle, &issuer.token(&ec, missing)).await;
    refused(&r, "'environment' (the token has none)");
    // Expired (beyond the 30 seconds of skew).
    let mut expired = good.clone();
    expired["iat"] = json!(now() - 600);
    expired["nbf"] = json!(now() - 600);
    expired["exp"] = json!(now() - 120);
    let r = exchange(&ctx, &handle, &issuer.token(&ec, expired)).await;
    refused(&r, "expired");
    // Issued in the future.
    let mut future = good.clone();
    future["iat"] = json!(now() + 600);
    let r = exchange(&ctx, &handle, &issuer.token(&ec, future)).await;
    refused(&r, "future");
    // Replayed jti.
    let mut once = good.clone();
    once["jti"] = json!("job-42");
    let token = issuer.token(&ec, once);
    let r = exchange(&ctx, &handle, &token).await;
    assert_eq!(r.status, 200, "{}", r.json);
    let r = exchange(&ctx, &handle, &token).await;
    refused(&r, "exchanged before");
    // A token without jti still works (the brief: single use when present).
    let mut no_jti = good.clone();
    no_jti["jti"] = Value::Null;
    let r = exchange(&ctx, &handle, &issuer.token(&ec, no_jti)).await;
    assert_eq!(r.status, 200, "{}", r.json);
    // Unknown key: the keys are fetched again (once the cache is old enough), still unknown.
    let stranger = ec_key(11, "ec-unknown");
    ctx.state.federation.age_cache();
    let before = issuer.fetches();
    let r = exchange(&ctx, &handle, &issuer.token(&stranger, good.clone())).await;
    refused(&r, "doesn't publish");
    assert_eq!(
        issuer.fetches(),
        before + 1,
        "an unknown kid fetches the JWKS again"
    );
    // A rotated key the issuer starts publishing is picked up the same way.
    let rotated = ec_key(12, "ec-2");
    issuer.publish(&rotated);
    ctx.state.federation.age_cache();
    let r = exchange(&ctx, &handle, &issuer.token(&rotated, good.clone())).await;
    assert_eq!(r.status, 200, "{}", r.json);
    // A forged signature (right kid, wrong key).
    let mut forged = ec_key(13, "ec-1");
    forged.kid = "ec-1".into();
    let r = exchange(&ctx, &handle, &issuer.token(&forged, good.clone())).await;
    refused(&r, "signature");
    // An issuer the Silicon doesn't trust: refused before anything is fetched.
    let other = MockIssuer::start().await;
    other.publish(&ec);
    let r = exchange(&ctx, &handle, &other.token(&ec, good.clone())).await;
    refused(&r, "doesn't trust tokens from");
    assert_eq!(other.fetches(), 0);
    // Unsafe algorithms never get that far.
    let hs = jsonwebtoken::encode(
        &Header::new(Algorithm::HS256),
        &json!({"iss": issuer.url, "exp": now() + 60}),
        &EncodingKey::from_secret(b"secret").expect("secret"),
    )
    .expect("hs");
    let r = exchange(&ctx, &handle, &hs).await;
    refused(&r, "alg");

    // Failures from the trusted issuer are in the Silicon's history; forged ones aren't.
    let history = signins(&ctx, &silicon.uuid).await;
    let failed = history.iter().filter(|(_, o)| o == "failed").count();
    let ok = history.iter().filter(|(_, o)| o == "success").count();
    assert_eq!(ok, 4, "{history:?}");
    assert_eq!(
        failed, 4,
        "wrong aud, wrong claim, missing claim, replay: {history:?}"
    );
    assert!(history.iter().all(|(m, _)| m == "federated"));
}

#[tokio::test]
async fn requests_are_checked_before_any_token_is() {
    let ctx = context().await;
    let custodian = ctx.carbon().await;
    let (silicon, _stk) = ctx.silicon(&custodian.uuid).await;
    let handle = silicon.handle.clone().expect("si:id");
    let form = |pairs: &[(&str, &str)]| Req::post("/v1/oauth/token").form(pairs);
    let r = send(
        &ctx,
        form(&[
            ("grant_type", EXCHANGE),
            ("subject_token_type", JWT_TYPE),
            ("silicon", &handle),
        ]),
    )
    .await;
    assert_eq!(r.status, 400);
    assert!(
        description(&r).contains("subject_token is required"),
        "{}",
        r.json
    );
    let r = send(
        &ctx,
        form(&[
            ("grant_type", EXCHANGE),
            ("subject_token", "a.b.c"),
            ("silicon", &handle),
        ]),
    )
    .await;
    assert!(
        description(&r).contains("subject_token_type is required"),
        "{}",
        r.json
    );
    let r = send(
        &ctx,
        form(&[
            ("grant_type", EXCHANGE),
            ("subject_token", "a.b.c"),
            (
                "subject_token_type",
                "urn:ietf:params:oauth:token-type:access_token",
            ),
            ("silicon", &handle),
        ]),
    )
    .await;
    assert!(
        description(&r).contains("User verification proof"),
        "{}",
        r.json
    );
    let r = send(
        &ctx,
        form(&[
            ("grant_type", EXCHANGE),
            ("subject_token", "a.b.c"),
            ("subject_token_type", JWT_TYPE),
        ]),
    )
    .await;
    assert!(
        description(&r).contains("silicon is required"),
        "{}",
        r.json
    );
    // Only the first-party client exchanges.
    let (app, secret) = ctx.app("briefcase").await;
    let r = send(
        &ctx,
        form(&[
            ("grant_type", EXCHANGE),
            ("subject_token", "a.b.c"),
            ("subject_token_type", JWT_TYPE),
            ("silicon", &handle),
        ])
        .basic(&app.app_id, &secret),
    )
    .await;
    assert_eq!(r.status, 400, "{}", r.json);
    assert_eq!(r.json["error"], "unauthorized_client");
    // Discovery advertises the grant and both signing algorithms.
    let d = send(&ctx, Req::get("/.well-known/openid-configuration")).await;
    assert!(
        d.json["grant_types_supported"]
            .as_array()
            .is_some_and(|g| g.iter().any(|v| v == EXCHANGE))
    );
    assert_eq!(
        d.json["id_token_signing_alg_values_supported"],
        json!(["EdDSA", "RS256"])
    );
}

#[tokio::test]
async fn trusts_are_validated_and_private_issuers_refused() {
    let ctx = context().await;
    let custodian = ctx.carbon().await;
    let (silicon, _stk) = ctx.silicon(&custodian.uuid).await;
    let handle = silicon.handle.clone().expect("si:id");
    let token = ctx.first_party_tokens(&custodian).await.access_token;
    let check = |r: &Resp, field: &str, needle: &str| {
        assert_eq!(r.status, 422, "{}", r.json);
        let fields = &r.json["error"]["details"]["fields"];
        let text = fields[field].as_str().unwrap_or_default();
        assert!(
            text.contains(needle),
            "{field}: expected '{needle}' in {}",
            r.json
        );
    };
    // A whole issuer is never trusted, and GitHub needs a repository (or owner) condition.
    let r = trust(
        &ctx,
        &token,
        &handle,
        json!({"issuer": "https://token.actions.githubusercontent.com", "conditions": {}}),
    )
    .await;
    check(&r, "conditions", "at least one condition");
    let r = trust(&ctx, &token, &handle, json!({"issuer": "https://token.actions.githubusercontent.com", "conditions": {"ref": "refs/heads/main"}})).await;
    check(&r, "conditions", "repository");
    let r = trust(
        &ctx,
        &token,
        &handle,
        json!({"issuer": "https://gitlab.com", "conditions": {"ref": "main"}}),
    )
    .await;
    check(&r, "conditions", "project_path");
    // Private, link-local and plain-http issuers are refused, even with the test flag (it only
    // lets loopback through).
    for issuer in [
        "https://10.0.0.8",
        "http://169.254.169.254",
        "https://192.168.1.10/oidc",
        "http://ci.example.com",
    ] {
        let r = trust(
            &ctx,
            &token,
            &handle,
            json!({"issuer": issuer, "conditions": {"repository": "acme/scout"}}),
        )
        .await;
        assert_eq!(r.status, 422, "{issuer}: {}", r.json);
    }
    // Without the flag, loopback is refused like any private address.
    let strict = TestContext::new().await;
    let custodian2 = strict.carbon().await;
    let (silicon2, _) = strict.silicon(&custodian2.uuid).await;
    let issuer = MockIssuer::start().await;
    let token2 = strict.first_party_tokens(&custodian2).await.access_token;
    let r = send(
        &strict,
        Req::post(&format!("/v1/silicons/{}/federations", silicon2.uuid))
            .bearer(&token2)
            .json(json!({"issuer": issuer.url, "conditions": {"repository": "acme/scout"}})),
    )
    .await;
    assert_eq!(r.status, 422, "{}", r.json);
    // A trust whose issuer resolves to a private address (it was stored directly) is refused
    // at exchange time before anything is fetched.
    sqlx::query(
        "insert into silicon_federations (id, silicon_uuid, name, issuer, audience, conditions, created_by) \
         values ($1, $2, 'private', 'https://10.1.2.3', 'http://localhost:8590', '{\"repository\": \"acme/scout\"}', $3)",
    )
    .bind(uuid::Uuid::now_v7())
    .bind(&silicon.uuid)
    .bind(&custodian.uuid)
    .execute(&ctx.state.db)
    .await
    .expect("insert");
    let ec = ec_key(5, "k");
    let e = |v: &Value| b64(v.to_string().as_bytes());
    let unsigned = format!(
        "{}.{}.{}",
        e(&json!({"alg": "ES256", "kid": "k"})),
        e(&json!({"iss": "https://10.1.2.3", "exp": now() + 60})),
        b64(b"sig")
    );
    let _ = ec;
    let r = exchange(&ctx, &handle, &unsigned).await;
    assert_eq!(r.status, 400, "{}", r.json);
    assert!(
        description(&r).contains("private or reserved"),
        "{}",
        r.json
    );
    // An unreachable issuer can't be trusted.
    let r = trust(
        &ctx,
        &token,
        &handle,
        json!({"issuer": "http://127.0.0.1:9", "conditions": {"repository": "acme/scout"}}),
    )
    .await;
    assert_eq!(r.status, 422, "{}", r.json);
    assert_eq!(r.error_code(), Some("issuer_unreachable"));
    // Someone else's Silicon is not found.
    let stranger = ctx.carbon().await;
    let stranger_token = ctx.first_party_tokens(&stranger).await.access_token;
    let r = send(
        &ctx,
        Req::get(&format!("/v1/silicons/{handle}/federations")).bearer(&stranger_token),
    )
    .await;
    assert_eq!(r.status, 404, "{}", r.json);
}

#[tokio::test]
async fn a_sign_in_lasts_as_long_as_the_outside_token_and_refreshes_within_it() {
    let ctx = context().await;
    let issuer = MockIssuer::start().await;
    let ec = ec_key(21, "ec-1");
    issuer.publish(&ec);
    let custodian = ctx.carbon().await;
    let (silicon, _stk) = ctx.silicon(&custodian.uuid).await;
    let handle = silicon.handle.clone().expect("si:id");
    let custodian_token = ctx.first_party_tokens(&custodian).await.access_token;
    let r = trust(
        &ctx,
        &custodian_token,
        &handle,
        json!({"issuer": issuer.url, "conditions": {"project_path": "acme/scout"}}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.json);
    let ends = |r: &Resp| {
        time::OffsetDateTime::parse(
            r.json["refresh_token_expires_at"].as_str().expect("ends"),
            &time::format_description::well_known::Rfc3339,
        )
        .expect("rfc3339")
        .unix_timestamp()
    };

    // A GitLab-style token that lives as long as a 2-hour job: so does the sign-in.
    let r = exchange(
        &ctx,
        &handle,
        &issuer.token(
            &ec,
            json!({"project_path": "acme/scout", "exp": now() + 7200}),
        ),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.json);
    assert!((ends(&r) - (now() + 7200)).abs() <= 5, "{}", r.json);
    // Its refresh token rotates like any other, within the same end.
    let refresh = r.json["refresh_token"]
        .as_str()
        .expect("refresh")
        .to_string();
    let refreshed = send(
        &ctx,
        Req::post("/v1/oauth/token").form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh),
            ("client_id", "silicon-accounts"),
        ]),
    )
    .await;
    assert_eq!(refreshed.status, 200, "{}", refreshed.json);
    assert_eq!(
        refreshed.json["refresh_token_expires_at"],
        r.json["refresh_token_expires_at"]
    );

    // Never longer than 12 hours, whatever the outside token says.
    let r = exchange(
        &ctx,
        &handle,
        &issuer.token(
            &ec,
            json!({"project_path": "acme/scout", "exp": now() + 30 * 86_400}),
        ),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.json);
    assert!((ends(&r) - (now() + 12 * 3600)).abs() <= 5, "{}", r.json);

    // Once the sign-in ends, its tokens stop: the job exchanges a fresh token instead.
    let access = r.json["access_token"].as_str().expect("access").to_string();
    sqlx::query(
        "update token_families set expires_at = now() - interval '1 second' where account_uuid = $1 and origin = 'federated'",
    )
    .bind(&silicon.uuid)
    .execute(&ctx.state.db)
    .await
    .expect("time travel");
    let me = send(&ctx, Req::get("/v1/me").bearer(&access)).await;
    assert_eq!(me.status, 401, "{}", me.json);
}

/// Exchanges a short-lived token at `app_id` with its secret.
async fn exchange_slt(ctx: &TestContext, app_id: &str, secret: &str, slt: &str) -> Resp {
    send(
        ctx,
        Req::post("/v1/oauth/token").basic(app_id, secret).form(&[
            ("grant_type", "urn:silicon:params:oauth:grant-type:slt"),
            ("slt", slt),
        ]),
    )
    .await
}

/// A short-lived token for `app_id`, minted with `access`.
async fn mint_slt(ctx: &TestContext, access: &str, app_id: &str) -> String {
    let r = send(
        ctx,
        Req::post("/v1/me/short-lived-tokens")
            .bearer(access)
            .json(json!({"app_id": app_id})),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.json);
    r.json["slt"].as_str().expect("slt").to_string()
}

fn rfc3339(value: &Value) -> time::OffsetDateTime {
    time::OffsetDateTime::parse(
        value.as_str().expect("timestamp"),
        &time::format_description::well_known::Rfc3339,
    )
    .expect("rfc3339")
}

/// A CI job's sign-in may sign the Silicon into an app with a short-lived token, but the app
/// sign-in never outlives the CI sign-in or the trust behind it.
#[tokio::test]
async fn an_app_sign_in_from_a_ci_job_ends_with_the_ci_sign_in_and_its_trust() {
    let ctx = context().await;
    let issuer = MockIssuer::start().await;
    let ec = ec_key(31, "ec-1");
    issuer.publish(&ec);
    let custodian = ctx.carbon().await;
    let (silicon, _stk) = ctx.silicon(&custodian.uuid).await;
    let handle = silicon.handle.clone().expect("si:id");
    let custodian_token = ctx.first_party_tokens(&custodian).await.access_token;
    let r = trust(
        &ctx,
        &custodian_token,
        &handle,
        json!({"issuer": issuer.url, "conditions": {"repository": "acme/scout"}, "name": "deploys"}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.json);
    let federation_id = r.json["id"].as_str().expect("id").to_string();
    let (app, secret) = ctx.app("remind").await;
    // The app listens, so it hears when the sign-in ends.
    let r = send(
        &ctx,
        Req::put(&format!("/v1/apps/{}/webhook", app.app_id))
            .basic(&app.app_id, &secret)
            .json(json!({"url": "http://127.0.0.1:8593/remind/webhooks"})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.json);

    // A one-hour job signs in; its short-lived token signs the Silicon into the app.
    let ci = exchange(
        &ctx,
        &handle,
        &issuer.token(&ec, json!({"exp": now() + 3600})),
    )
    .await;
    assert_eq!(ci.status, 200, "{}", ci.json);
    let ci_ends = rfc3339(&ci.json["refresh_token_expires_at"]);
    let access = ci.json["access_token"]
        .as_str()
        .expect("access")
        .to_string();
    let slt = mint_slt(&ctx, &access, &app.app_id).await;
    let cap: Option<time::OffsetDateTime> = sqlx::query_scalar(
        "select family_expires_cap from short_lived_tokens where account_uuid = $1",
    )
    .bind(&silicon.uuid)
    .fetch_one(&ctx.state.db)
    .await
    .expect("slt");
    let close = |a: time::OffsetDateTime, b: time::OffsetDateTime| {
        (a - b).abs() < time::Duration::milliseconds(1)
    };
    assert!(
        cap.is_some_and(|cap| close(cap, ci_ends)),
        "the token records when the CI sign-in ends: {cap:?} vs {ci_ends}"
    );
    let signed_in = exchange_slt(&ctx, &app.app_id, &secret, &slt).await;
    assert_eq!(signed_in.status, 200, "{}", signed_in.json);
    // Not 900 days: the app sign-in ends when the CI sign-in does.
    assert_eq!(
        rfc3339(&signed_in.json["refresh_token_expires_at"]),
        ci_ends,
        "{}",
        signed_in.json
    );
    let app_family_ends: time::OffsetDateTime = sqlx::query_scalar(
        "select expires_at from token_families where account_uuid = $1 and app_id = $2",
    )
    .bind(&silicon.uuid)
    .bind(&app.app_id)
    .fetch_one(&ctx.state.db)
    .await
    .expect("family");
    assert!(
        close(app_family_ends, ci_ends),
        "{app_family_ends} vs {ci_ends}"
    );
    // Refreshing keeps that end.
    let refreshed = send(
        &ctx,
        Req::post("/v1/oauth/token")
            .basic(&app.app_id, &secret)
            .form(&[
                ("grant_type", "refresh_token"),
                (
                    "refresh_token",
                    signed_in.json["refresh_token"].as_str().expect("refresh"),
                ),
            ]),
    )
    .await;
    assert_eq!(refreshed.status, 200, "{}", refreshed.json);
    assert_eq!(
        rfc3339(&refreshed.json["refresh_token_expires_at"]),
        ci_ends
    );
    let app_refresh = refreshed.json["refresh_token"]
        .as_str()
        .expect("refresh")
        .to_string();

    // A sign-in with the STK isn't capped: its short-lived tokens start ordinary app sign-ins.
    let stk_session = ctx.first_party_tokens(&silicon).await.access_token;
    let (other, other_secret) = ctx.app("briefcase").await;
    let slt = mint_slt(&ctx, &stk_session, &other.app_id).await;
    let r = exchange_slt(&ctx, &other.app_id, &other_secret, &slt).await;
    assert_eq!(r.status, 200, "{}", r.json);
    let long = rfc3339(&r.json["refresh_token_expires_at"]);
    assert!(
        long > time::OffsetDateTime::now_utc() + time::Duration::days(899),
        "{}",
        r.json
    );

    // A token minted when the CI sign-in is about to end can't start a longer sign-in.
    let slt = mint_slt(&ctx, &access, &app.app_id).await;
    sqlx::query(
        "update short_lived_tokens set family_expires_cap = now() - interval '1 second' where consumed_at is null",
    )
    .execute(&ctx.state.db)
    .await
    .expect("time travel");
    let r = exchange_slt(&ctx, &app.app_id, &secret, &slt).await;
    assert_eq!(r.status, 400, "{}", r.json);
    assert_eq!(r.json["error"], "invalid_grant");
    assert!(description(&r).contains("that sign-in ended"), "{}", r.json);

    // Removing the trust ends the app sign-in too, and the app hears it; a token minted under
    // the trust before it was removed is refused.
    let pending = mint_slt(&ctx, &access, &app.app_id).await;
    let r = send(
        &ctx,
        Req::delete(&format!(
            "/v1/silicons/{handle}/federations/{federation_id}"
        ))
        .bearer(&custodian_token),
    )
    .await;
    assert_eq!(r.status, 204, "{}", r.json);
    let r = send(
        &ctx,
        Req::post("/v1/oauth/token")
            .basic(&app.app_id, &secret)
            .form(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", &app_refresh),
            ]),
    )
    .await;
    assert_eq!(r.status, 400, "{}", r.json);
    assert!(description(&r).contains("federation_removed"), "{}", r.json);
    let signed_out: Vec<Value> = sqlx::query_scalar(
        "select payload -> 'data' from webhook_events where target_kind = 'app' and target_id = $1 and type = 'membership.signed_out'",
    )
    .bind(&app.app_id)
    .fetch_all(&ctx.state.db)
    .await
    .expect("events");
    assert_eq!(signed_out.len(), 1, "{signed_out:?}");
    assert_eq!(signed_out[0]["uuid"], silicon.uuid.as_str());
    assert_eq!(signed_out[0]["reason"], "session_revoked");
    // The STK sign-in's app session is untouched.
    let alive: i64 = sqlx::query_scalar(
        "select count(*) from token_families where account_uuid = $1 and app_id = $2 and revoked_at is null",
    )
    .bind(&silicon.uuid)
    .bind(&other.app_id)
    .fetch_one(&ctx.state.db)
    .await
    .expect("families");
    assert_eq!(alive, 1);
    let removed: Value = sqlx::query_scalar(
        "select payload -> 'data' from webhook_events where target_kind = 'silicon' and target_id = $1 and type = 'silicon.federation.removed'",
    )
    .bind(&silicon.uuid)
    .fetch_one(&ctx.state.db)
    .await
    .expect("removed event");
    assert_eq!(
        removed["ended_sessions"], 2,
        "the CI sign-in and the app sign-in"
    );
    let r = exchange_slt(&ctx, &app.app_id, &secret, &pending).await;
    assert_eq!(r.status, 400, "{}", r.json);
    assert!(description(&r).contains("removed that trust"), "{}", r.json);
}

/// The `exp` and `iat` of a JWT (the payload is read, not verified).
fn exp_and_iat(jwt: &Value) -> (i64, i64) {
    let payload = jwt
        .as_str()
        .and_then(|t| t.split('.').nth(1))
        .expect("a JWT");
    let claims: Value = serde_json::from_slice(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(payload)
            .expect("base64url"),
    )
    .expect("claims");
    (
        claims["exp"].as_i64().expect("exp"),
        claims["iat"].as_i64().expect("iat"),
    )
}

/// An access token never outlives its sign-in: an app sign-in made from a CI job's
/// short-lived token near the end of the CI sign-in gets access tokens whose `exp` (and
/// `expires_in`) stop at that end, so an app that checks tokens locally against the JWKS stops
/// accepting them when introspection does. Ordinary sign-ins still get 30 minutes.
#[tokio::test]
async fn access_tokens_never_outlive_an_app_sign_in_from_a_ci_job() {
    let ctx = context().await;
    let issuer = MockIssuer::start().await;
    let ec = ec_key(32, "ec-1");
    issuer.publish(&ec);
    let custodian = ctx.carbon().await;
    let (silicon, _stk) = ctx.silicon(&custodian.uuid).await;
    let handle = silicon.handle.clone().expect("si:id");
    let custodian_token = ctx.first_party_tokens(&custodian).await.access_token;
    let r = trust(
        &ctx,
        &custodian_token,
        &handle,
        json!({"issuer": issuer.url, "conditions": {"repository": "acme/scout"}}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.json);
    let (app, secret) = ctx.app("remind").await;
    let ci = exchange(
        &ctx,
        &handle,
        &issuer.token(&ec, json!({"exp": now() + 3600})),
    )
    .await;
    assert_eq!(ci.status, 200, "{}", ci.json);
    let access = ci.json["access_token"]
        .as_str()
        .expect("access")
        .to_string();

    // The CI sign-in has 10 minutes left when its short-lived token is minted.
    sqlx::query(
        "update token_families set expires_at = now() + interval '10 minutes' where account_uuid = $1 and origin = 'federated'",
    )
    .bind(&silicon.uuid)
    .execute(&ctx.state.db)
    .await
    .expect("time travel");
    let slt = mint_slt(&ctx, &access, &app.app_id).await;
    let signed_in = exchange_slt(&ctx, &app.app_id, &secret, &slt).await;
    assert_eq!(signed_in.status, 200, "{}", signed_in.json);
    let ends = rfc3339(&signed_in.json["refresh_token_expires_at"]).unix_timestamp();
    let (exp, iat) = exp_and_iat(&signed_in.json["access_token"]);
    let expires_in = signed_in.json["expires_in"].as_i64().expect("expires_in");
    assert!(
        exp <= ends && ends - exp <= 1,
        "exp {exp} vs the sign-in's end {ends}"
    );
    assert_eq!(expires_in, exp - iat);
    assert!((590..=600).contains(&expires_in), "{}", signed_in.json);

    // Refreshing with 5 minutes left: the same.
    sqlx::query(
        "update token_families set expires_at = now() + interval '5 minutes' where account_uuid = $1 and app_id = $2",
    )
    .bind(&silicon.uuid)
    .bind(&app.app_id)
    .execute(&ctx.state.db)
    .await
    .expect("time travel");
    let refreshed = send(
        &ctx,
        Req::post("/v1/oauth/token")
            .basic(&app.app_id, &secret)
            .form(&[
                ("grant_type", "refresh_token"),
                (
                    "refresh_token",
                    signed_in.json["refresh_token"].as_str().expect("refresh"),
                ),
            ]),
    )
    .await;
    assert_eq!(refreshed.status, 200, "{}", refreshed.json);
    let ends = rfc3339(&refreshed.json["refresh_token_expires_at"]).unix_timestamp();
    let (exp, iat) = exp_and_iat(&refreshed.json["access_token"]);
    assert!(exp <= ends && ends - exp <= 1, "exp {exp} vs {ends}");
    assert_eq!(refreshed.json["expires_in"].as_i64(), Some(exp - iat));
    assert!(exp - iat <= 300, "{}", refreshed.json);

    // An app sign-in from an STK sign-in lasts 900 days, and its access tokens 30 minutes.
    let stk_session = ctx.first_party_tokens(&silicon).await.access_token;
    let (other, other_secret) = ctx.app("briefcase").await;
    let slt = mint_slt(&ctx, &stk_session, &other.app_id).await;
    let r = exchange_slt(&ctx, &other.app_id, &other_secret, &slt).await;
    assert_eq!(r.status, 200, "{}", r.json);
    let (exp, iat) = exp_and_iat(&r.json["access_token"]);
    assert_eq!(
        (exp - iat, r.json["expires_in"].as_i64()),
        (1800, Some(1800))
    );
}

/// Tokens shaped like the ones other identity providers sign (their documented claims), from
/// the mock issuer: what a trust pins, and that a token without a `jti` (Microsoft Entra,
/// Google) signs in again while it lives.
#[tokio::test]
async fn agents_of_other_identity_providers_sign_in_with_their_own_tokens() {
    let ctx = context().await;
    let issuer = MockIssuer::start().await;
    let key = rsa_key("idp-1");
    issuer.publish(&key);
    let custodian = ctx.carbon().await;
    let token = ctx.first_party_tokens(&custodian).await.access_token;
    let silicon_for = |name: &'static str| {
        let ctx = &ctx;
        let custodian = &custodian;
        async move {
            let (silicon, _stk) = ctx.silicon(&custodian.uuid).await;
            let handle = silicon.handle.clone().expect("si:id");
            (silicon, handle, name)
        }
    };

    // Microsoft Entra: an app-only access token for an API app registration. aud is that
    // app's client ID, oid the agent identity's object ID; there is no jti (uti instead).
    let (_, entra_silicon, _) = silicon_for("entra").await;
    let api = "0a1b2c3d-1111-4222-8333-444455556666";
    let agent = "9f8e7d6c-aaaa-4bbb-8ccc-ddddeeeeffff";
    let r = trust(
        &ctx,
        &token,
        &entra_silicon,
        json!({"issuer": issuer.url, "audience": api, "conditions": {"oid": agent}}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.json);
    // The mock issuer is no provider known by name.
    assert_eq!(r.json["provider"], Value::Null);
    let entra = |oid: &str| {
        issuer.token(
            &key,
            json!({
                "aud": api, "sub": oid, "oid": oid,
                "tid": "72f988bf-86f1-41af-91ab-2d7cd011db47",
                "azp": "5e6f7a8b-0000-4000-8000-123456789abc", "azpacr": "2",
                "idtyp": "app", "ver": "2.0", "uti": "AbCdEf123", "rh": "0.AAAA.",
                "roles": ["Silicon.SignIn"], "xms_idrel": "7", "xms_act_fct": "3 11",
                "jti": null, "repository": null, "ref": null,
            }),
        )
    };
    let entra_token = entra(agent);
    let r = exchange(&ctx, &entra_silicon, &entra_token).await;
    assert_eq!(r.status, 200, "{}", r.json);
    assert!(r.json["access_token"].is_string());
    // MSAL hands the same cached token out until it expires, so it signs in again.
    let r = exchange(&ctx, &entra_silicon, &entra_token).await;
    assert_eq!(r.status, 200, "{}", r.json);
    // Another agent identity of the same tenant, with a token for the same API, is refused.
    let r = exchange(
        &ctx,
        &entra_silicon,
        &entra("11111111-2222-4333-8444-555555555555"),
    )
    .await;
    assert_eq!(r.status, 400, "{}", r.json);
    assert!(description(&r).contains("'oid'"), "{}", r.json);
    // A token the same agent got for another API (v1.0 audience form) is refused too.
    let r = exchange(
        &ctx,
        &entra_silicon,
        &issuer.token(
            &key,
            json!({"aud": format!("api://{api}"), "oid": agent, "sub": agent, "jti": null}),
        ),
    )
    .await;
    assert_eq!(r.status, 400, "{}", r.json);
    assert!(description(&r).contains("aud"), "{}", r.json);

    // Okta: an access token of a custom authorization server. cid is the client, aud the
    // server's Audience, scp a list; it has a jti, so it signs in once.
    let (_, okta_silicon, _) = silicon_for("okta").await;
    let r = trust(
        &ctx,
        &token,
        &okta_silicon,
        json!({"issuer": issuer.url, "audience": "api://silicon-accounts",
               "conditions": {"cid": "0oa1b2c3d4e5f6g7h8i9"}}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.json);
    let okta = |cid: &str| {
        issuer.token(
            &key,
            json!({
                "ver": 1, "aud": "api://silicon-accounts", "cid": cid, "sub": cid,
                "scp": ["silicon.signin"], "repository": null, "ref": null,
            }),
        )
    };
    let okta_token = okta("0oa1b2c3d4e5f6g7h8i9");
    let r = exchange(&ctx, &okta_silicon, &okta_token).await;
    assert_eq!(r.status, 200, "{}", r.json);
    let r = exchange(&ctx, &okta_silicon, &okta_token).await;
    assert_eq!(r.status, 400, "{}", r.json);
    assert!(description(&r).contains("exchanged before"), "{}", r.json);
    let r = exchange(&ctx, &okta_silicon, &okta("0oaOTHERclient000000")).await;
    assert_eq!(r.status, 400, "{}", r.json);
    assert!(description(&r).contains("'cid'"), "{}", r.json);
    // The Entra agent's token doesn't sign the Okta Silicon in, nor the other way round.
    let r = exchange(&ctx, &okta_silicon, &entra(agent)).await;
    assert_eq!(r.status, 400, "{}", r.json);
    let r = exchange(&ctx, &entra_silicon, &okta("0oa1b2c3d4e5f6g7h8i9")).await;
    assert_eq!(r.status, 400, "{}", r.json);

    // Google: a service account's ID token for the default audience (our URL), pinned by
    // email; no jti, email_verified is a boolean.
    let (_, google_silicon, _) = silicon_for("google").await;
    let r = trust(
        &ctx,
        &token,
        &google_silicon,
        json!({"issuer": issuer.url,
               "conditions": {"email": "scout@my-project.iam.gserviceaccount.com", "email_verified": "true"}}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.json);
    assert_eq!(r.json["audience"], "http://localhost:8590");
    let google = |email: &str| {
        issuer.token(
            &key,
            json!({
                "sub": "112233445566778899001", "azp": "112233445566778899001",
                "email": email, "email_verified": true,
                "jti": null, "nbf": null, "repository": null, "ref": null,
            }),
        )
    };
    let r = exchange(
        &ctx,
        &google_silicon,
        &google("scout@my-project.iam.gserviceaccount.com"),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.json);
    let r = exchange(
        &ctx,
        &google_silicon,
        &google("other@my-project.iam.gserviceaccount.com"),
    )
    .await;
    assert_eq!(r.status, 400, "{}", r.json);
    assert!(description(&r).contains("'email'"), "{}", r.json);

    // AWS: a token from sts:GetWebIdentityToken. sub is the IAM role's ARN, and the
    // provider's own claims sit in one object.
    let (_, aws_silicon, _) = silicon_for("aws").await;
    let role = "arn:aws:iam::123456789012:role/scout";
    let r = trust(
        &ctx,
        &token,
        &aws_silicon,
        json!({"issuer": issuer.url, "conditions": {"sub": role}}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.json);
    let aws = |sub: &str| {
        issuer.token(
            &key,
            json!({
                "sub": sub, "repository": null, "ref": null, "nbf": null,
                "https://sts.amazonaws.com/": {
                    "aws_account": "123456789012", "source_region": "us-east-1",
                    "principal_id": sub,
                },
            }),
        )
    };
    let r = exchange(&ctx, &aws_silicon, &aws(role)).await;
    assert_eq!(r.status, 200, "{}", r.json);
    let r = exchange(
        &ctx,
        &aws_silicon,
        &aws("arn:aws:iam::123456789012:role/other"),
    )
    .await;
    assert_eq!(r.status, 400, "{}", r.json);
    assert!(description(&r).contains("'sub'"), "{}", r.json);
}

/// What the service knows about the providers it names: the list, the checks when a trust
/// for one is added (all before anything is fetched), and the explanation when a Microsoft
/// Entra token is the other version than the trust's.
#[tokio::test]
async fn known_identity_providers_are_listed_and_pinned_to_one_identity() {
    let ctx = context().await;
    let custodian = ctx.carbon().await;
    let (silicon, _stk) = ctx.silicon(&custodian.uuid).await;
    let handle = silicon.handle.clone().expect("si:id");
    let token = ctx.first_party_tokens(&custodian).await.access_token;

    // The list is public.
    let r = send(&ctx, Req::get("/v1/federation/providers")).await;
    assert_eq!(r.status, 200, "{}", r.json);
    let ids: Vec<&str> = r.json["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "github",
            "gitlab",
            "entra",
            "okta",
            "google",
            "google-agent",
            "aws"
        ]
    );
    for p in r.json["items"].as_array().expect("items") {
        assert!(
            p["scoping_claims"]
                .as_array()
                .is_some_and(|c| !c.is_empty()),
            "{p}"
        );
        assert!(
            p["trust_example"]
                .as_str()
                .is_some_and(|t| t.starts_with("silicon-accounts silicon trust add <si:id> --")),
            "{p}"
        );
        assert!(
            p["docs"].as_str().is_some_and(|d| d.starts_with("http")),
            "{p}"
        );
    }
    assert_eq!(
        r.json["any_oidc_issuer"]["default_audience"],
        "http://localhost:8590"
    );
    assert!(
        r.json["any_oidc_issuer"]["algorithms"]
            .as_array()
            .is_some_and(|a| a.contains(&json!("RS256")) && a.contains(&json!("ES384")))
    );

    let check = |r: &Resp, field: &str, needle: &str| {
        assert_eq!(r.status, 422, "{}", r.json);
        assert_eq!(r.error_code(), Some("validation_failed"), "{}", r.json);
        let text = r.json["error"]["details"]["fields"][field]
            .as_str()
            .unwrap_or_default();
        assert!(
            text.contains(needle),
            "{field}: expected '{needle}' in {}",
            r.json
        );
    };
    let tenant = "72f988bf-86f1-41af-91ab-2d7cd011db47";
    let v2 = format!("https://login.microsoftonline.com/{tenant}/v2.0");
    let api = "0a1b2c3d-1111-4222-8333-444455556666";
    // Microsoft Entra: one agent identity or application, never the whole tenant.
    let r = trust(
        &ctx,
        &token,
        &handle,
        json!({"issuer": v2, "audience": api, "conditions": {"tid": tenant}}),
    )
    .await;
    check(&r, "conditions", "oid");
    let r = trust(
        &ctx,
        &token,
        &handle,
        json!({"issuer": v2, "audience": api, "conditions": {"roles": "Silicon.SignIn"}}),
    )
    .await;
    check(&r, "conditions", "agent identity");
    // Its audience is the API app registration, never our URL (the default).
    let r = trust(
        &ctx,
        &token,
        &handle,
        json!({"issuer": v2, "conditions": {"oid": "9f8e7d6c-aaaa-4bbb-8ccc-ddddeeeeffff"}}),
    )
    .await;
    check(&r, "audience", "app registration");
    // The tenant is named by its ID, in the shape Entra writes in a token.
    for bad in [
        "https://login.microsoftonline.com/contoso.onmicrosoft.com/v2.0".to_string(),
        "https://login.microsoftonline.com/common/v2.0".to_string(),
        format!("https://login.microsoftonline.com/{tenant}"),
        format!("https://sts.windows.net/{tenant}/v2.0"),
    ] {
        let r = trust(
            &ctx,
            &token,
            &handle,
            json!({"issuer": bad, "audience": api,
                   "conditions": {"oid": "9f8e7d6c-aaaa-4bbb-8ccc-ddddeeeeffff"}}),
        )
        .await;
        assert_eq!(r.status, 422, "{bad}: {}", r.json);
        assert!(
            r.json["error"]["details"]["fields"]["issuer"].is_string(),
            "{bad}: {}",
            r.json
        );
    }
    // Okta: a custom authorization server (only Okta can verify the org server's tokens),
    // pinned to one client.
    let r = trust(
        &ctx,
        &token,
        &handle,
        json!({"issuer": "https://acme.okta.com", "audience": "api://silicon-accounts",
               "conditions": {"cid": "0oa1b2c3d4e5f6g7h8i9"}}),
    )
    .await;
    check(&r, "issuer", "/oauth2/default");
    let r = trust(
        &ctx,
        &token,
        &handle,
        json!({"issuer": "https://acme.okta.com/oauth2/default", "audience": "api://silicon-accounts",
               "conditions": {"scp": "silicon.signin"}}),
    )
    .await;
    check(&r, "conditions", "cid");
    // Google and AWS: one service account, one role.
    let r = trust(
        &ctx,
        &token,
        &handle,
        json!({"issuer": "https://accounts.google.com", "conditions": {"email_verified": "true"}}),
    )
    .await;
    check(&r, "conditions", "service account");
    let r = trust(
        &ctx,
        &token,
        &handle,
        json!({"issuer": "https://abc123-def456.tokens.sts.global.api.aws",
               "conditions": {"https://sts.amazonaws.com/": "x"}}),
    )
    .await;
    check(&r, "conditions", "IAM role");
    // Nothing was stored by any of these.
    let r = send(
        &ctx,
        Req::get(&format!("/v1/silicons/{handle}/federations")).bearer(&token),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.json);
    assert_eq!(r.json["items"], json!([]));

    // A trust says which provider it is (stored directly: adding one reads Entra's discovery
    // document, which a test never does).
    sqlx::query(
        "insert into silicon_federations (id, silicon_uuid, name, issuer, audience, conditions, created_by) \
         values ($1, $2, 'Microsoft Entra', $3, $4, '{\"oid\": \"9f8e7d6c-aaaa-4bbb-8ccc-ddddeeeeffff\"}', $5)",
    )
    .bind(uuid::Uuid::now_v7())
    .bind(&silicon.uuid)
    .bind(&v2)
    .bind(api)
    .bind(&custodian.uuid)
    .execute(&ctx.state.db)
    .await
    .expect("insert");
    let r = send(
        &ctx,
        Req::get(&format!("/v1/silicons/{handle}/federations")).bearer(&token),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.json);
    assert_eq!(r.json["items"][0]["provider"], "entra");

    // Entra signed a v1.0 token (the API app registration's default) and the trust names the
    // v2.0 issuer: the refusal says so and how to fix it, before anything is fetched.
    let e = |v: &Value| b64(v.to_string().as_bytes());
    let v1_token = format!(
        "{}.{}.{}",
        e(&json!({"alg": "RS256", "kid": "k", "typ": "JWT"})),
        e(
            &json!({"iss": format!("https://sts.windows.net/{tenant}/"), "aud": format!("api://{api}"),
                  "oid": "9f8e7d6c-aaaa-4bbb-8ccc-ddddeeeeffff", "ver": "1.0",
                  "iat": now(), "exp": now() + 300})
        ),
        b64(b"sig")
    );
    let r = exchange(&ctx, &handle, &v1_token).await;
    assert_eq!(r.status, 400, "{}", r.json);
    let text = r.json.to_string();
    assert!(text.contains("v1.0"), "{text}");
    assert!(text.contains("requestedAccessTokenVersion"), "{text}");
    // A token from a tenant the Silicon doesn't trust gets the plain answer.
    let other = format!(
        "{}.{}.{}",
        e(&json!({"alg": "RS256", "kid": "k"})),
        e(
            &json!({"iss": "https://sts.windows.net/11111111-2222-4333-8444-555555555555/",
                  "iat": now(), "exp": now() + 300})
        ),
        b64(b"sig")
    );
    let r = exchange(&ctx, &handle, &other).await;
    assert_eq!(r.status, 400, "{}", r.json);
    assert!(
        !r.json.to_string().contains("requestedAccessTokenVersion"),
        "{}",
        r.json
    );
}

/// A real token of a real identity provider, checked against the provider itself: its
/// discovery document and keys are fetched over the internet, with no mock and no loopback
/// exception. Ignored by default because it needs a token you got from the provider minutes ago.
///
/// ```sh
/// LIVE_FEDERATION_TOKEN_FILE=/path/to/token.jwt \
/// LIVE_FEDERATION_ISSUER=https://acme.okta.com/oauth2/default \
/// LIVE_FEDERATION_AUDIENCE=api://default \
/// LIVE_FEDERATION_CLAIM=cid=0oa1b2c3d4e5f6g7h8i9 \
/// LIVE_FEDERATION_PROVIDER=okta \
/// cargo test -p silicon-accounts-server --test federation live_ -- --ignored --nocapture
/// ```
#[tokio::test]
#[ignore = "needs a fresh token from a real identity provider; see the comment above"]
async fn live_a_real_provider_token_signs_a_silicon_in() {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    let token = std::fs::read_to_string(var("LIVE_FEDERATION_TOKEN_FILE")).expect("token file");
    let token = token.trim();
    let issuer = var("LIVE_FEDERATION_ISSUER");
    let audience = var("LIVE_FEDERATION_AUDIENCE");
    let claim = var("LIVE_FEDERATION_CLAIM");
    let (claim_name, claim_value) = claim
        .split_once('=')
        .expect("LIVE_FEDERATION_CLAIM=name=value");

    // The settings every deployment runs with: public https issuers only.
    let ctx = TestContext::with_settings(test_settings()).await;
    let custodian = ctx.carbon().await;
    let access = ctx.first_party_tokens(&custodian).await.access_token;
    let (silicon, _stk) = ctx.silicon(&custodian.uuid).await;
    let handle = silicon.handle.clone().expect("si:id");

    let r = trust(
        &ctx,
        &access,
        &handle,
        json!({"issuer": issuer, "audience": audience, "conditions": {claim_name: claim_value}}),
    )
    .await;
    assert_eq!(r.status, 201, "the trust was refused: {}", r.json);
    println!(
        "trust: provider {}, issuer {}",
        r.json["provider"], r.json["issuer"]
    );
    if let Ok(provider) = std::env::var("LIVE_FEDERATION_PROVIDER") {
        assert_eq!(r.json["provider"], provider, "{}", r.json);
    }

    let r = exchange(&ctx, &handle, token).await;
    assert_eq!(r.status, 200, "the real token was refused: {}", r.json);
    assert!(r.json["access_token"].is_string(), "{}", r.json);
    println!("sign-in: 200, expires_in {}", r.json["expires_in"]);
    let me = send(
        &ctx,
        Req::get("/v1/me").bearer(r.json["access_token"].as_str().expect("access token")),
    )
    .await;
    assert_eq!(me.status, 200, "{}", me.json);
    assert_eq!(me.json["uuid"], silicon.uuid.to_string(), "{}", me.json);

    // A second use: refused when the token has a jti, accepted when it has none.
    let again = exchange(&ctx, &handle, token).await;
    println!(
        "second use of the same token: {} {}",
        again.status,
        description(&again)
    );
    assert!(again.status == 200 || again.status == 400, "{}", again.json);

    // Another Silicon that trusts the same issuer for a different identity stays closed.
    let (other, _stk) = ctx.silicon(&custodian.uuid).await;
    let other_handle = other.handle.clone().expect("si:id");
    let r = trust(
        &ctx,
        &access,
        &other_handle,
        json!({"issuer": issuer, "audience": audience, "conditions": {claim_name: format!("{claim_value}-someone-else")}}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.json);
    let r = exchange(&ctx, &other_handle, token).await;
    assert_eq!(r.status, 400, "{}", r.json);
    println!("another identity's trust: 400 {}", description(&r));
}
