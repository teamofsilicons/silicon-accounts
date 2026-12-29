//! The `sign_outs` feed of `GET /v1/events/stream`: for every way a sign-in can end, the app's stream
//! says so, and introspection says inactive. How a stream behaves is in `events_stream.rs`.

use std::time::Duration;

use accounts_core::Settings;
use accounts_core::models::{Account, App, Scope};
use accounts_core::repo::tokens::{self, NewAuthCode};
use accounts_core::repo::{accounts, feeds, organizations};
use accounts_core::secrecy::SecretString;
use accounts_core::test_support::{Req, Resp, TestContext, call};
use accounts_core::uuid_migration;
use accounts_core::views::TokenResponse;
use accounts_server::routes::events::{StreamHub, Timing};
use accounts_server::{Policy, build_router_with_streams};
use axum::body::{Body, BodyDataStream};
use axum::http::{Request, StatusCode};
use futures::StreamExt as _;
use serde_json::{Value, json};
use tower::ServiceExt as _;
use uuid::Uuid;

const WAIT: Duration = Duration::from_secs(15);
const INTERNAL: &str = "internal-token-for-sign-out-tests-only";

fn timing() -> Timing {
    Timing {
        heartbeat: Duration::from_millis(200),
        // Long: every event comes once.
        resend: Duration::from_secs(300),
        ..Timing::STANDARD
    }
}

/// An app that listens.
struct Listener {
    app: App,
    secret: String,
    feed: Feed,
}

struct Feed {
    status: StatusCode,
    body: BodyDataStream,
    text: String,
}

impl Feed {
    async fn open(ctx: &TestContext, hub: &StreamHub, app_id: &str, secret: &str) -> Feed {
        let path = "/v1/events/stream?feed=sign_outs&receiver=main";
        let req = Req::get(path).basic(app_id, secret);
        let mut request = Request::builder().method(req.method).uri(req.uri);
        for (name, value) in &req.headers {
            request = request.header(name, value);
        }
        let router = build_router_with_streams(ctx.state.clone(), Policy::default(), hub.clone());
        let response = router
            .oneshot(request.body(Body::empty()).expect("request"))
            .await
            .unwrap_or_else(|e| match e {});
        Feed {
            status: response.status(),
            body: response.into_body().into_data_stream(),
            text: String::new(),
        }
    }

    /// The next `(event, data)`; heartbeats are skipped. `None` at the end.
    async fn event(&mut self) -> Option<(String, Value)> {
        loop {
            while let Some(end) = self.text.find("\n\n") {
                let frame: String = self.text.drain(..end + 2).collect();
                let field = |name: &str| frame.lines().find_map(|l| l.strip_prefix(name));
                if let Some(event) = field("event: ") {
                    let data = serde_json::from_str(field("data: ").expect("data")).expect("JSON");
                    return Some((event.to_string(), data));
                }
            }
            let more = tokio::time::timeout(WAIT, self.body.next()).await;
            let more = more.expect("the feed stayed silent for too long")?;
            let more = more.expect("the feed broke");
            self.text += std::str::from_utf8(&more).expect("UTF-8");
        }
    }

    /// Reads up to `ready`.
    async fn ready(&mut self) {
        assert_eq!(self.status, 200);
        while self.event().await.expect("ready").0 != "ready" {}
    }

    async fn closed(&mut self) -> String {
        let (event, data) = self.event().await.expect("an event");
        assert_eq!(event, "stream.closed", "{data}");
        assert!(self.event().await.is_none());
        data["reason"].as_str().expect("reason").to_string()
    }
}

impl Listener {
    async fn new(ctx: &TestContext, name: &str) -> Listener {
        let (app, secret) = ctx.app(name).await;
        Listener::of(ctx, app, secret).await
    }

    async fn of(ctx: &TestContext, app: App, secret: String) -> Listener {
        let hub = StreamHub::with_timing(timing());
        let mut feed = Feed::open(ctx, &hub, &app.app_id, &secret).await;
        feed.ready().await;
        Listener { app, secret, feed }
    }

    /// Signs `account` in to this app.
    async fn sign_in(&self, ctx: &TestContext, account: &Account) -> TokenResponse {
        let app_id = &self.app.app_id;
        ctx.membership(app_id, &account.uuid, &[Scope::Profile])
            .await;
        let tokens = ctx.tokens_for(account, app_id, &[Scope::Profile]).await;
        assert!(self.active(ctx, &tokens.access_token).await);
        tokens
    }

    async fn active(&self, ctx: &TestContext, token: &str) -> bool {
        let r = send(
            ctx,
            Req::post("/v1/oauth/introspect")
                .basic(&self.app.app_id, &self.secret)
                .form(&[("token", token)]),
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.json);
        r.json["active"].as_bool().expect("active")
    }

    /// The feed says that `account` signed out, and introspection agrees.
    async fn hears(&mut self, ctx: &TestContext, how: &str, account: &str, token: &str) {
        assert!(!self.active(ctx, token).await, "{how}: still active");
        let expected = ("signed_out".to_string(), json!({"account_uuid": account}));
        assert_eq!(self.feed.event().await, Some(expected), "{how}");
    }

    /// Nothing but heartbeats for a while.
    async fn hears_nothing(&mut self) {
        let quiet = tokio::time::timeout(Duration::from_millis(500), self.feed.event()).await;
        assert!(quiet.is_err(), "unexpected {quiet:?}");
    }

    fn token(&self, form: &[(&str, &str)]) -> Req {
        Req::post("/v1/oauth/token")
            .basic(&self.app.app_id, &self.secret)
            .form(form)
    }
}

async fn send(ctx: &TestContext, req: Req) -> Resp {
    call(accounts_server::build_router(ctx.state.clone()), req).await
}

#[track_caller]
fn ok(r: &Resp) {
    assert!(r.status.is_success(), "{}: {}", r.status, r.json);
}

async fn service_app(ctx: &TestContext, app_id: &str) -> String {
    let secret = format!("{app_id}-test-secret");
    sqlx::query("insert into apps (app_id, name, secret_hash, status, source) values ($1, $1, $2, 'active', 'fake')")
        .bind(app_id)
        .bind(ctx.state.keys.pepper.hash(&secret))
        .execute(&ctx.state.db)
        .await
        .expect("service app");
    secret
}

fn family(ctx: &TestContext, tokens: &TokenResponse) -> Uuid {
    let claims = ctx.state.keys.jwt.verify_access(&tokens.access_token, None);
    claims.expect("claims").family_id().expect("family")
}

#[tokio::test]
async fn the_app_ends_a_sign_in() {
    let ctx = TestContext::new().await;
    let mut app = Listener::new(&ctx, "notes").await;
    let ada = ctx.carbon().await;

    let t = app.sign_in(&ctx, &ada).await;
    let revoke = Req::post("/v1/oauth/revoke")
        .basic(&app.app.app_id, &app.secret)
        .form(&[("token", &t.refresh_token)]);
    ok(&send(&ctx, revoke).await);
    app.hears(&ctx, "revoke", &ada.uuid, &t.access_token).await;

    let t = app.sign_in(&ctx, &ada).await;
    let refresh = || {
        let token = t.refresh_token.as_str();
        app.token(&[("grant_type", "refresh_token"), ("refresh_token", token)])
    };
    ok(&send(&ctx, refresh()).await);
    // A retry shortly after is forgiven; a copy used later isn't.
    ctx.exec(
        "update refresh_tokens set used_at = used_at - interval '1 day' where used_at is not null",
    )
    .await;
    assert_eq!(send(&ctx, refresh()).await.status, 400);
    app.hears(&ctx, "refresh token reuse", &ada.uuid, &t.access_token)
        .await;

    let redirect = format!("http://127.0.0.1:8593/{}/callback", app.app.app_id);
    let new = NewAuthCode {
        flow_id: "flow-test",
        app_id: &app.app.app_id,
        account_uuid: &ada.uuid,
        redirect_uri: &redirect,
        code_challenge: None,
        code_challenge_method: None,
        scopes: &[Scope::Profile],
        nonce: None,
        browser_session_id: None,
        auth_time: None,
    };
    let code = tokens::create_code(&mut *ctx.conn().await, &ctx.state.keys.pepper, &new).await;
    let code = code.expect("code");
    let exchange = || {
        app.token(&[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &redirect),
        ])
    };
    let first = send(&ctx, exchange()).await;
    ok(&first);
    assert_eq!(send(&ctx, exchange()).await.status, 400);
    let token = first.json["access_token"].as_str().expect("token");
    app.hears(&ctx, "code reuse", &ada.uuid, token).await;
    app.hears_nothing().await;
}

#[tokio::test]
async fn the_account_ends_its_sign_ins() {
    let ctx = TestContext::new().await;
    let mut app = Listener::new(&ctx, "notes").await;
    let ada = ctx.carbon().await;

    let t = app.sign_in(&ctx, &ada).await;
    let own = ctx.first_party_tokens(&ada).await.access_token;
    let path = format!("/v1/me/apps/{}", app.app.app_id);
    ok(&send(&ctx, Req::delete(&path).bearer(&own)).await);
    app.hears(&ctx, "app removed", &ada.uuid, &t.access_token)
        .await;

    // Silicon Accounts' own sign-ins (the CLI) end the same way.
    let first_party = accounts_core::FIRST_PARTY_APP_ID;
    let sign_outs = async || {
        let feed = feeds::Feed::SignOuts;
        let all = feeds::read(&ctx.state.db, feed, first_party, 0, None, 100).await;
        all.expect("sign-outs")
    };
    assert!(sign_outs().await.is_empty());
    let cli = family(&ctx, &ctx.first_party_tokens(&ada).await);
    let path = format!("/v1/me/sessions/{cli}");
    ok(&send(&ctx, Req::delete(&path).bearer(&own)).await);
    let ended = sign_outs().await;
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].data, json!({"account_uuid": ada.uuid}));

    let t = app.sign_in(&ctx, &ada).await;
    let delete = Req::delete("/v1/me")
        .bearer(&own)
        .json(json!({"confirm": ada.id()}));
    ok(&send(&ctx, delete).await);
    app.hears(&ctx, "account archived", &ada.uuid, &t.access_token)
        .await;
    app.hears_nothing().await;
}

#[tokio::test]
async fn a_custodian_ends_the_sign_ins_of_a_silicon() {
    let ctx = TestContext::new().await;
    let mut app = Listener::new(&ctx, "notes").await;
    let ada = ctx.carbon().await;
    let own = ctx.first_party_tokens(&ada).await.access_token;
    let (scout, _) = ctx.silicon(&ada.uuid).await;
    let base = format!("/v1/me/silicons/{}", scout.uuid);

    let t = app.sign_in(&ctx, &scout).await;
    let path = format!("{base}/apps/{}", app.app.app_id);
    ok(&send(&ctx, Req::delete(&path).bearer(&own)).await);
    app.hears(&ctx, "app removed", &scout.uuid, &t.access_token)
        .await;

    let t = app.sign_in(&ctx, &scout).await;
    let rotate = Req::post(&format!("{base}/stk"))
        .bearer(&own)
        .json(json!({}));
    ok(&send(&ctx, rotate).await);
    app.hears(&ctx, "STK rotated", &scout.uuid, &t.access_token)
        .await;

    // A trust, and a sign-in that began with it.
    let t = app.sign_in(&ctx, &scout).await;
    let trust = Uuid::now_v7();
    sqlx::query("insert into silicon_federations (id, silicon_uuid, name, issuer, audience, conditions, created_by) values ($1, $2, 'ci', 'https://ci.example', 'x', '{\"repository\":\"a/b\"}', $3)")
        .bind(trust)
        .bind(&scout.uuid)
        .bind(&ada.uuid)
        .execute(&ctx.state.db)
        .await
        .expect("trust");
    sqlx::query("insert into silicon_federation_sessions values ($1, $2)")
        .bind(family(&ctx, &t))
        .bind(trust)
        .execute(&ctx.state.db)
        .await
        .expect("trusted sign-in");
    let path = format!("/v1/silicons/{}/federations/{trust}", scout.uuid);
    ok(&send(&ctx, Req::delete(&path).bearer(&own)).await);
    app.hears(&ctx, "trust removed", &scout.uuid, &t.access_token)
        .await;

    // The same for a key.
    let t = app.sign_in(&ctx, &scout).await;
    let public = ed25519_dalek::SigningKey::from_bytes(&[7; 32]).verifying_key();
    let public = base64::Engine::encode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        public.to_bytes(),
    );
    let keys = format!("/v1/silicons/{}/keys", scout.uuid);
    let add = Req::post(&keys)
        .bearer(&own)
        .json(json!({"public_key": public, "name": "laptop"}));
    let key = send(&ctx, add).await;
    ok(&key);
    let key = key.json["id"].as_str().expect("id");
    sqlx::query("insert into silicon_key_sessions values ($1, $2::uuid)")
        .bind(family(&ctx, &t))
        .bind(key)
        .execute(&ctx.state.db)
        .await
        .expect("key sign-in");
    ok(&send(&ctx, Req::delete(&format!("{keys}/{key}")).bearer(&own)).await);
    app.hears(&ctx, "key revoked", &scout.uuid, &t.access_token)
        .await;

    let t = app.sign_in(&ctx, &scout).await;
    let delete = Req::delete(&base)
        .bearer(&own)
        .json(json!({"confirm": scout.id()}));
    ok(&send(&ctx, delete).await);
    app.hears(&ctx, "Silicon deleted", &scout.uuid, &t.access_token)
        .await;
    app.hears_nothing().await;
}

#[tokio::test]
async fn an_organization_ends_the_sign_ins_of_a_work_account() {
    let ctx = TestContext::new().await;
    let mut app = Listener::new(&ctx, "notes").await;
    let secret = service_app(&ctx, organizations::APP_ID).await;
    let org = |req: Req| req.basic(organizations::APP_ID, &secret);
    let base = "/v1/internal/organizations/testorg";
    let create = org(Req::put(base)).json(json!({"name": "Test organization", "version": 1}));
    ok(&send(&ctx, create).await);
    let account = org(Req::post(&format!("{base}/accounts")))
        .header("idempotency-key", "create-agent")
        .json(json!({"kind": "silicon", "handle": "agent", "display_name": "Agent"}));
    let created = send(&ctx, account).await;
    ok(&created);
    let uuid = created.json["account"]["uuid"].as_str().expect("uuid");
    let agent = accounts::require(&mut *ctx.conn().await, uuid).await;
    let agent = agent.expect("account");
    let policy = |version: i64, mode: &str| {
        org(Req::put(&format!("{base}/accounts/{uuid}/policy")))
            .json(json!({"version": version, "mode": mode}))
    };
    ok(&send(&ctx, policy(10, "everywhere")).await);

    let t = app.sign_in(&ctx, &agent).await;
    ok(&send(&ctx, policy(11, "only")).await);
    app.hears(&ctx, "policy changed", uuid, &t.access_token)
        .await;

    ok(&send(&ctx, policy(12, "everywhere")).await);
    let t = app.sign_in(&ctx, &agent).await;
    let action = |action: &str| {
        org(Req::post(&format!("{base}/accounts/{uuid}/{action}")))
            .header("idempotency-key", action)
            .json(json!({}))
    };
    ok(&send(&ctx, action("stk")).await);
    app.hears(&ctx, "STK replaced", uuid, &t.access_token).await;

    let t = app.sign_in(&ctx, &agent).await;
    ok(&send(&ctx, action("close")).await);
    app.hears(&ctx, "account closed", uuid, &t.access_token)
        .await;
}

#[tokio::test]
async fn an_interface_ends_its_sign_ins() {
    let mut settings = Settings::for_tests();
    settings.interfaces_internal_token = Some(SecretString::from(INTERNAL));
    let ctx = TestContext::with_settings(settings).await;
    let ada = ctx.carbon().await;
    let (app, secret) = ctx.app_owned("notes", Some(&ada.uuid)).await;
    let mut app = Listener::of(&ctx, app, secret).await;
    let own = ctx.first_party_tokens(&ada).await.access_token;
    let sync = |revision: i64, active: bool| {
        Req::post("/v1/internal/interfaces/sync")
            .bearer(INTERNAL)
            .header("idempotency-key", &format!("sync-{revision}"))
            .json(json!({
                "interface_id": "potato", "actor_uuid": ada.uuid, "revision": revision, "name": "Potato",
                "logo_url": null, "kind": "unverified", "app_ids": [app.app.app_id], "redirect_uris": [],
                "allowed_origins": ["https://app.example"], "branding": {}, "app_descriptions": {},
                "active": active,
            }))
    };
    let (first, second) = (sync(1, true), sync(2, false));
    ok(&send(&ctx, first).await);

    for (how, end) in [
        ("session removed", None),
        (
            "interface removed",
            Some(Req::delete("/v1/me/interfaces/potato").bearer(&own)),
        ),
        ("interface switched off", Some(second)),
    ] {
        let t = app.sign_in(&ctx, &ada).await;
        let session = Uuid::now_v7();
        sqlx::query("insert into interface_sessions (id, interface_id, account_uuid, approved_apps, kind) values ($1, 'potato', $2, $3, 'unverified')")
            .bind(session)
            .bind(&ada.uuid)
            .bind(vec![app.app.app_id.clone()])
            .execute(&ctx.state.db)
            .await
            .expect("interface session");
        sqlx::query("insert into interface_app_token_families values ($1, $2, $3)")
            .bind(family(&ctx, &t))
            .bind(session)
            .bind(&app.app.app_id)
            .execute(&ctx.state.db)
            .await
            .expect("app sign-in of the session");
        let end = end.unwrap_or_else(|| {
            Req::delete(&format!("/v1/me/interface-sessions/{session}")).bearer(&own)
        });
        ok(&send(&ctx, end).await);
        app.hears(&ctx, how, &ada.uuid, &t.access_token).await;
    }
}

#[tokio::test]
async fn a_cell_ends_its_sign_ins() {
    let ctx = TestContext::new().await;
    let mut app = Listener::new(&ctx, "notes").await;
    let secret = service_app(&ctx, "silicon-cells").await;
    let ada = ctx.carbon().await;
    let cell = Uuid::now_v7();
    let app_id = app.app.app_id.clone();
    sqlx::query("insert into cells_app_links (cell_uuid, app_id, callback_uri, linked_by) values ($1, $2, 'https://one.cells.example/cb', $3)")
        .bind(cell)
        .bind(&app_id)
        .bind(&ada.uuid)
        .execute(&ctx.state.db)
        .await
        .expect("link");
    let path = format!("/v1/internal/cells/links/{cell}/{app_id}");
    for how in ["cell signed out", "cell unlinked"] {
        let t = app.sign_in(&ctx, &ada).await;
        sqlx::query(
            "insert into cells_token_families (family_id, cell_uuid, app_id) values ($1, $2, $3)",
        )
        .bind(family(&ctx, &t))
        .bind(cell)
        .bind(&app_id)
        .execute(&ctx.state.db)
        .await
        .expect("cell sign-in");
        let req = match how {
            "cell unlinked" => Req::delete(&path),
            _ => Req::post(&format!("{path}/revoke")).json(json!({"token": t.access_token})),
        };
        ok(&send(&ctx, req.basic("silicon-cells", &secret)).await);
        app.hears(&ctx, how, &ada.uuid, &t.access_token).await;
    }
}

/// What no request does today, but would turn an active answer inactive.
#[tokio::test]
async fn changes_made_in_the_database_are_heard_too() {
    let ctx = TestContext::new().await;
    let mut app = Listener::new(&ctx, "notes").await;
    let ada = ctx.carbon().await;
    let of_ada = format!("account_uuid = '{}'", ada.uuid);
    for (how, sql) in [
        (
            "sign-in shortened",
            format!("update token_families set expires_at = now() where {of_ada}"),
        ),
        (
            "sign-in deleted",
            format!("delete from token_families where {of_ada}"),
        ),
        (
            "membership suspended",
            format!("update memberships set status = 'access_removed' where {of_ada}"),
        ),
        (
            "membership deleted",
            format!("delete from memberships where {of_ada}"),
        ),
        (
            "account deactivated",
            format!(
                "update accounts set status = 'archived', archived_at = now() where uuid = '{}'",
                ada.uuid
            ),
        ),
    ] {
        let t = app.sign_in(&ctx, &ada).await;
        ctx.exec(&sql).await;
        app.hears(&ctx, how, &ada.uuid, &t.access_token).await;
        // Whatever is left of it, so that the next one hears only its own.
        ctx.exec("delete from refresh_tokens").await;
        ctx.exec("alter table token_families disable trigger user; delete from token_families; alter table token_families enable trigger user")
            .await;
    }
}

#[tokio::test]
async fn an_account_that_gets_a_new_uuid_is_signed_out_under_the_old_one() {
    let ctx = TestContext::new().await;
    let mut app = Listener::new(&ctx, "notes").await;
    ctx.exec("insert into accounts (uuid, number, kind, handle, status, display_name, pfp_url, dob, timezone) values ('Ab1', nextval('account_number_seq'), 'carbon', 'c:legacy', 'active', 'Legacy', 'https://example.test/avatar', date '2000-01-01', 'UTC')")
        .await;
    let legacy = accounts::require(&mut *ctx.conn().await, "Ab1").await;
    let t = app.sign_in(&ctx, &legacy.expect("account")).await;
    let plan = uuid_migration::prepare(&ctx.state.db).await.expect("plan");
    uuid_migration::apply(&ctx.state.db, &plan, true)
        .await
        .expect("migration");
    app.hears(&ctx, "new uuid", "Ab1", &t.access_token).await;
}

#[tokio::test]
async fn an_app_that_changes_loses_its_feed_at_once() {
    let mut settings = Settings::for_tests();
    settings.internal_token = Some(SecretString::from(INTERNAL));
    let ctx = TestContext::with_settings(settings).await;
    let app = |secret: &str, status: &str| {
        json!({
            "app_id": "notes-x", "name": "Notes X", "description": "Notes.",
            "logo_url": "data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=", "homepage_url": "https://notes-x.example/",
            "owner_id": "c:notes-dev", "owner_email": "dev@notes-x.example", "secret": secret, "status": status,
            "created_at": "2026-09-01T09:00:00.000Z",
            "signin_defaults": {"methods": {"email": true}, "redirect_uris": ["https://notes-x.example/callback"]},
        })
    };
    let sync = |app: Value| {
        Req::post("/v1/internal/apps/sync")
            .bearer(INTERNAL)
            .json(json!({"apps": [app]}))
    };
    let old = "sa_app_notes-x_0123456789abcdefghijklmnopqrstuv";
    let new = "sa_app_notes-x_vutsrqponmlkjihgfedcba9876543210";
    let hub = StreamHub::with_timing(timing());
    ok(&send(&ctx, sync(app(old, "active"))).await);
    let mut feed = Feed::open(&ctx, &hub, "notes-x", old).await;
    feed.ready().await;
    // An update that changes neither is nothing to it.
    let mut renamed = app(old, "active");
    renamed["name"] = json!("Notes Y");
    ok(&send(&ctx, sync(renamed)).await);
    ok(&send(&ctx, sync(app(new, "active"))).await);
    assert_eq!(feed.closed().await, "access_removed");

    let mut feed = Feed::open(&ctx, &hub, "notes-x", new).await;
    feed.ready().await;
    ok(&send(&ctx, sync(app(new, "disabled"))).await);
    assert_eq!(feed.closed().await, "access_removed");
    let refused = Feed::open(&ctx, &hub, "notes-x", new).await;
    assert!(refused.status.is_client_error());
}

#[tokio::test]
async fn an_app_hears_only_of_its_own_sign_ins_and_only_when_they_ended() {
    let ctx = TestContext::new().await;
    let mut notes = Listener::new(&ctx, "notes").await;
    let mut mail = Listener::new(&ctx, "mail").await;
    let ada = ctx.carbon().await;
    let n = notes.sign_in(&ctx, &ada).await;
    let m = mail.sign_in(&ctx, &ada).await;

    // Refreshing, and using a token, end nothing. Nor does a transaction that is rolled back.
    let refresh = notes.token(&[
        ("grant_type", "refresh_token"),
        ("refresh_token", &n.refresh_token),
    ]);
    ok(&send(&ctx, refresh).await);
    let mut tx = ctx.state.db.begin().await.expect("begin");
    tokens::revoke_family(&mut tx, family(&ctx, &n), "test")
        .await
        .expect("revoke");
    tx.rollback().await.expect("rollback");
    notes.hears_nothing().await;

    let own = ctx.first_party_tokens(&ada).await.access_token;
    let path = format!("/v1/me/apps/{}", notes.app.app_id);
    ok(&send(&ctx, Req::delete(&path).bearer(&own)).await);
    notes
        .hears(&ctx, "app removed", &ada.uuid, &n.access_token)
        .await;
    mail.hears_nothing().await;
    assert!(mail.active(&ctx, &m.access_token).await);
}

/// The promise as an app sees it: the real server on a socket and the published client.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_rust_client_asks_once_and_hears_the_sign_out() {
    use silicon_accounts_client::{AccountsClient, TokenChecker, TokenCheckerOptions};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await;
    let listener = listener.expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let mut settings = Settings::for_tests();
    settings.backend_url.clone_from(&url);
    let ctx = TestContext::with_settings(settings).await;
    let router = accounts_server::build_router(ctx.state.clone());
    tokio::spawn(async move { axum::serve(listener, router).await });

    let (app, secret) = ctx.app("notes").await;
    let ada = ctx.carbon().await;
    ctx.membership(&app.app_id, &ada.uuid, &[Scope::Profile])
        .await;
    let t = ctx.tokens_for(&ada, &app.app_id, &[Scope::Profile]).await;
    let client = AccountsClient::new(&url).expect("client");
    let checker = TokenChecker::new(client.clone(), &app.app_id, &secret);
    // As Silicon Ting checks: it keeps refresh tokens and never exchanges them.
    let options = TokenCheckerOptions {
        never_refreshes: true,
        ..Default::default()
    };
    let keeper = TokenChecker::with_options(client, &app.app_id, &secret, options);
    for checker in [&checker, &keeper] {
        assert!(!checker.check("nonsense").await.expect("answer").active);
        let mut waited = 0;
        while !checker.hears_sign_outs() {
            waited += 1;
            assert!(waited < 1_000, "the feed never opened");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    let token = checker.check(&t.access_token).await.expect("answer");
    assert!(token.active);
    assert_eq!(token.sub.as_deref(), Some(ada.uuid.as_str()));
    assert_eq!(token.fid, Some(family(&ctx, &t).to_string()));
    let kept = keeper.check(&t.refresh_token).await.expect("answer");
    assert!(kept.active);
    assert_eq!(kept.token_type.as_deref(), Some("refresh_token"));
    assert_eq!(kept.sub.as_deref(), Some(ada.uuid.as_str()));
    // Nobody is asked again: the answer is the same after the database forgot the sign-in unheard.
    ctx.exec("alter table token_families disable trigger user; update token_families set revoked_at = now(); alter table token_families enable trigger user")
        .await;
    assert!(keeper.check(&t.refresh_token).await.expect("answer").active);
    assert!(checker.check(&t.access_token).await.expect("answer").active);
    ctx.exec("alter table token_families disable trigger user; update token_families set revoked_at = null; alter table token_families enable trigger user")
        .await;

    let revoke = Req::post("/v1/oauth/revoke")
        .basic(&app.app_id, &secret)
        .form(&[("token", &t.refresh_token)]);
    ok(&send(&ctx, revoke).await);
    let ended = std::time::Instant::now();
    while checker.check(&t.access_token).await.expect("answer").active {
        assert!(ended.elapsed() < Duration::from_secs(5));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    println!("the app knew after {:?}", ended.elapsed());
    while (keeper.check(&t.refresh_token).await.expect("answer")).active {
        assert!(ended.elapsed() < Duration::from_secs(5));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// What recording them costs. By hand: `cargo test … --release -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "a measurement"]
async fn cost_of_revoking_ten_thousand_sign_ins() {
    let ctx = TestContext::new().await;
    ctx.exec("insert into apps (app_id, name, secret_hash, status, source) values ('load', 'Load', '\\x00', 'active', 'fake')")
        .await;
    ctx.exec("insert into accounts (uuid, number, kind, handle, status, display_name, pfp_url, dob, timezone) select 'load' || n, nextval('account_number_seq'), 'carbon', 'c:load' || n, 'active', 'Load', 'https://example.test/a', date '2000-01-01', 'UTC' from generate_series(1, 10000) n")
        .await;
    for (what, accounts) in [("10,000 accounts", 10_000), ("one account", 1)] {
        let mut medians = Vec::new();
        for trigger in ["disable", "enable"] {
            ctx.exec(&format!(
                "delete from token_families where app_id = 'load'; \
                 insert into token_families (id, app_id, account_uuid, origin, scopes, expires_at) \
                 select gen_random_uuid(), 'load', 'load' || (1 + n % {accounts}), 'cli_code', '{{profile}}', now() + interval '1 day' from generate_series(1, 10000) n; \
                 alter table token_families {trigger} trigger sign_in_ended; analyze token_families"
            ))
            .await;
            let mut times = Vec::new();
            for _ in 0..7 {
                let mut tx = ctx.state.db.begin().await.expect("begin");
                let started = std::time::Instant::now();
                sqlx::query("update token_families set revoked_at = now(), revoke_reason = 'load' where app_id = 'load'")
                    .execute(&mut *tx)
                    .await
                    .expect("revoke");
                let revoked = started.elapsed();
                tx.commit().await.expect("commit");
                times.push((started.elapsed(), started.elapsed() - revoked));
                ctx.exec("update token_families set revoked_at = null where app_id = 'load'; delete from sign_outs")
                    .await;
                ctx.exec("vacuum token_families").await;
                ctx.exec("vacuum sign_outs").await;
            }
            times.sort();
            medians.push(times[3]);
        }
        println!(
            "revoking 10,000 sign-ins of {what}: {:?} without recording, {:?} with (commit alone: {:?})",
            medians[0].0, medians[1].0, medians[1].1
        );
    }
}
