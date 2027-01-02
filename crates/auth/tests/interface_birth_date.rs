//! The date of birth through an Interface: a new sign-in asks for it and hands it over, `min_age`
//! turns somebody away, and a session from before either was asked goes on without the date.

mod common;

use accounts_core::Settings;
use accounts_core::crypto::pkce;
use accounts_core::models::Account;
use accounts_core::test_support::{Req, Resp, TestContext};
use accounts_core::timefmt::{format_date, today_utc};
use common::{Browser, VERIFIER, code_of, id_of, last_code, new_flow, query_param, router};
use serde_json::{Value, json};

const SECRET: &str = "sif_secret_example_01234567890123456789012345678901";
const CALLBACK: &str = "https://potato.example/callback";
/// The app whose token reads `/v1/interface-accounts/me`.
const PROFILE_APP: &str = accounts_core::PROFILE_APP_ID;

/// What an Interface like Beetle has today: an email on its own page.
fn before() -> Value {
    json!({"public_client": true, "required_fields": ["email"],
        "flow": {"steps": [{"id": "contact", "fields": ["email"], "title": "Contact"}], "review": false}})
}

/// The same with an age: `dob` is required too, on a page of its own or not.
fn with_age(years: u8, own_page: bool) -> Value {
    let steps = if own_page {
        json!([{"id": "contact", "fields": ["email"], "title": "Contact"},
               {"id": "age", "fields": ["dob"], "title": "When were you born?"}])
    } else {
        json!([{"id": "contact", "fields": ["email", "dob"], "title": "Contact"}])
    };
    json!({"public_client": true, "required_fields": ["email", "dob"], "min_age": years,
        "flow": {"steps": steps, "review": false}})
}

async fn interface(ctx: &TestContext, kind: &str, config: Value) {
    let owner = ctx.carbon().await;
    sqlx::query("insert into interface_auth_clients(interface_id,owner_uuid,revision,kind,name,app_ids,redirect_uris,allowed_origins,branding,signin_config,app_descriptions,active,secret_hash) values('potato',$1,1,$2,'Potato',$3,$4,$5,'{}'::jsonb,$6,'{}'::jsonb,true,$7)")
        .bind(&owner.uuid).bind(kind).bind(vec![PROFILE_APP]).bind(vec![CALLBACK]).bind(vec!["https://potato.example"]).bind(config)
        .bind(ctx.state.keys.pepper.hash(SECRET)).execute(&ctx.state.db).await.unwrap();
}

/// The owner saves other sign-in settings, which also counts up the revision.
async fn configure(ctx: &TestContext, config: Value) {
    sqlx::query("update interface_auth_clients set signin_config=$1,revision=revision+1")
        .bind(config)
        .execute(&ctx.state.db)
        .await
        .unwrap();
}

async fn born(ctx: &TestContext, account: &Account, dob: &str) {
    ctx.set_dob(&account.uuid, Some(dob)).await;
}

/// As the version before this one left an account nobody gave a date for.
async fn never_gave(ctx: &TestContext, account: &Account) {
    ctx.never_gave_dob(&account.uuid).await;
}

/// A date that makes somebody `years` old.
fn aged(years: i32) -> String {
    format!("{}-01-01", today_utc().year() - years)
}

fn binding() -> Value {
    json!({"interface_id": "potato", "redirect_uri": CALLBACK, "state": "client-state",
        "code_challenge": pkce::s256_challenge(VERIFIER)})
}

/// Opens the Interface's sign-in pages in the account's browser, up to its first page.
async fn open(ctx: &TestContext, b: &mut Browser) -> (String, Value) {
    let flow = new_flow(
        ctx,
        b,
        "silicon-accounts",
        json!({"interface_id": "potato", "interface_request": binding().to_string(), "asks_dob": true}),
    )
    .await;
    let id = id_of(&flow);
    let r = b
        .post(ctx, &format!("/v1/flows/{id}/continue"), json!({}))
        .await;
    assert_eq!(r.status, 200, "{}", r.json);
    (id, r.json["flow"].clone())
}

async fn next_page(ctx: &TestContext, b: &mut Browser, id: &str) -> Value {
    let r = b
        .post(
            ctx,
            &format!("/v1/flows/{id}/details/continue"),
            json!({"share": []}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.json);
    r.json["flow"].clone()
}

/// From the finished pages to the Interface's first tokens.
async fn exchange(ctx: &TestContext, b: &mut Browser, done: &Value, key: &str) -> Value {
    let mut body = binding();
    body["code_challenge_method"] = json!("S256");
    body["signin_proof"] = json!(code_of(done["redirect_to"].as_str().unwrap()));
    let started = b
        .post(ctx, "/v1/interface-auth/flows?asks_dob=true", body)
        .await;
    assert_eq!(started.status, 200, "{}", started.json);
    let approved = b
        .post(
            ctx,
            &format!(
                "/v1/interface-auth/flows/{}/decision",
                started.json["flow_id"].as_str().unwrap()
            ),
            json!({"approve": true}),
        )
        .await;
    assert_eq!(approved.status, 200, "{}", approved.json);
    let code = code_of(approved.json["redirect_to"].as_str().unwrap());
    let issued = ctx
        .call(
            router(),
            Req::post("/v1/interface-auth/token")
                .header("idempotency-key", key)
                .json(json!({"interface_id": "potato", "grant_type": "authorization_code", "code": code, "redirect_uri": CALLBACK, "code_verifier": VERIFIER})),
        )
        .await;
    assert_eq!(issued.status, 200, "{}", issued.json);
    issued.json
}

async fn signed_in(ctx: &TestContext, account: &Account) -> Browser {
    let mut b = Browser::new(ctx);
    b.cookies
        .insert("sa_session".into(), ctx.browser_session(account).await);
    b
}

/// A whole sign-in of somebody from whom the Interface asks nothing new.
async fn sign_in(ctx: &TestContext, account: &Account, key: &str) -> Value {
    let mut b = signed_in(ctx, account).await;
    let (id, mut flow) = open(ctx, &mut b).await;
    while flow["step"] == "details" {
        flow = next_page(ctx, &mut b, &id).await;
    }
    assert_eq!(flow["step"], "complete", "{flow}");
    exchange(ctx, &mut b, &flow, key).await
}

async fn refresh(ctx: &TestContext, session: &Value, key: &str) -> Resp {
    ctx.call(
        router(),
        Req::post("/v1/interface-auth/token")
            .header("idempotency-key", key)
            .json(json!({"interface_id": "potato", "grant_type": "refresh_token", "refresh_token": session["refresh_token"]})),
    )
    .await
}

async fn active(ctx: &TestContext, session: &Value) -> bool {
    let r = ctx
        .call(
            router(),
            Req::post("/v1/interface-auth/introspect")
                .json(json!({"interface_id": "potato", "refresh_token": session["refresh_token"]})),
        )
        .await;
    r.json["active"] == true
}

/// `GET /v1/interface-accounts/me` with the session's token.
async fn me(ctx: &TestContext, session: &Value) -> Value {
    let token = session["apps"][PROFILE_APP]["access_token"]
        .as_str()
        .unwrap();
    let r = ctx
        .call(
            accounts_account::router(),
            Req::get("/v1/interface-accounts/me").bearer(token),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.json);
    r.json
}

fn says_nothing_of_a_date(view: &Value) -> bool {
    view.get("dob").is_none() && view.get("dob_given").is_none()
}

#[tokio::test]
async fn sessions_from_before_go_on_without_the_date() {
    for kind in ["unverified", "verified", "trusted"] {
        for own_page in [false, true] {
            let ctx = TestContext::new().await;
            interface(&ctx, kind, before()).await;
            let (given, never) = (ctx.carbon().await, ctx.carbon().await);
            never_gave(&ctx, &never).await;
            let mut sessions = vec![
                sign_in(&ctx, &given, "given").await,
                sign_in(&ctx, &never, "never").await,
            ];
            configure(&ctx, with_age(18, own_page)).await;
            for round in 0..4 {
                for (who, session) in sessions.iter_mut().enumerate() {
                    assert!(active(&ctx, session).await, "{kind}, round {round}");
                    let r = refresh(&ctx, session, &format!("refresh-{who}-{round}")).await;
                    assert_eq!(r.status, 200, "{kind}, round {round}: {}", r.json);
                    *session = r.json;
                    assert!(
                        session["account"]["email"].is_string(),
                        "what they approved stays"
                    );
                    assert!(says_nothing_of_a_date(&session["account"]), "{session}");
                    assert!(says_nothing_of_a_date(&me(&ctx, session).await));
                }
            }
            // Setting the age higher changes nothing for them either.
            configure(&ctx, with_age(21, own_page)).await;
            let r = refresh(&ctx, &sessions[0], "raised").await;
            assert_eq!(r.status, 200, "{}", r.json);
        }
    }
}

#[tokio::test]
async fn a_session_ends_when_a_given_date_is_below_the_age() {
    let ctx = TestContext::new().await;
    interface(&ctx, "trusted", before()).await;
    let carbon = ctx.carbon().await;
    born(&ctx, &carbon, &aged(16)).await;
    let session = sign_in(&ctx, &carbon, "first").await;
    configure(&ctx, with_age(16, true)).await;
    let session = {
        let r = refresh(&ctx, &session, "old-enough").await;
        assert_eq!(r.status, 200, "{}", r.json);
        r.json
    };
    configure(&ctx, with_age(18, true)).await;
    assert!(!active(&ctx, &session).await);
    let r = refresh(&ctx, &session, "too-young").await;
    assert_eq!(r.status, 401, "{}", r.json);
    assert_eq!(r.error_code(), Some("invalid_grant"));

    // Somebody who never gave one and does now, elsewhere.
    let carbon = ctx.carbon().await;
    never_gave(&ctx, &carbon).await;
    configure(&ctx, before()).await;
    let session = sign_in(&ctx, &carbon, "second").await;
    configure(&ctx, with_age(18, true)).await;
    let r = refresh(&ctx, &session, "not-known").await;
    assert_eq!(r.status, 200, "{}", r.json);
    born(&ctx, &carbon, &aged(15)).await;
    let r = refresh(&ctx, &r.json, "known").await;
    assert_eq!(r.error_code(), Some("invalid_grant"), "{}", r.json);
}

#[tokio::test]
async fn every_other_change_still_ends_a_session() {
    let ctx = TestContext::new().await;
    interface(&ctx, "trusted", before()).await;
    let carbon = ctx.carbon().await;
    let changes = [
        ("allowed_email_domains", json!(["example.test"])),
        ("allow_signup", json!(false)),
        ("required_fields", json!(["email", "dob", "timezone"])),
        ("required_fields", json!(["dob"])),
        ("optional_fields", json!(["timezone"])),
        ("remember_browser", json!(false)),
    ];
    for (i, (setting, value)) in changes.into_iter().enumerate() {
        for age in [false, true] {
            configure(&ctx, before()).await;
            let session = sign_in(&ctx, &carbon, &format!("sign-in-{i}-{age}")).await;
            let mut config = if age { with_age(18, true) } else { before() };
            config[setting] = value.clone();
            configure(&ctx, config).await;
            assert!(!active(&ctx, &session).await, "{setting}, age: {age}");
            let r = refresh(&ctx, &session, &format!("refresh-{i}-{age}")).await;
            assert_eq!(
                r.error_code(),
                Some("invalid_grant"),
                "{setting}, age: {age}: {}",
                r.json
            );
        }
    }
    // So does no longer asking for the date, as for any other detail.
    configure(&ctx, with_age(18, true)).await;
    let session = sign_in(&ctx, &carbon, "with-date").await;
    configure(&ctx, before()).await;
    assert!(!active(&ctx, &session).await);
}

/// What an old and a new server keep about a session has to be the same while both run: each
/// compares what the other one wrote.
#[tokio::test]
async fn sessions_are_kept_in_the_words_the_version_before_knows() {
    let ctx = TestContext::new().await;
    interface(&ctx, "unverified", before()).await;
    let carbon = ctx.carbon().await;
    let session = sign_in(&ctx, &carbon, "first").await;
    let stored: (Value, Value, Vec<String>) = sqlx::query_as(
        "select signin_policy, approved_descriptors, interface_scopes from interface_sessions where id=$1::text::uuid",
    )
    .bind(session["session_id"].as_str())
    .fetch_one(&ctx.state.db)
    .await
    .unwrap();
    let mut policy = before();
    policy.as_object_mut().unwrap().remove("public_client");
    assert_eq!(stored.0, policy);
    let descriptor: Vec<&String> = stored.1[0].as_object().unwrap().keys().collect();
    assert_eq!(
        descriptor,
        [
            "app_id",
            "description",
            "interface_api_documentation_url",
            "logo_url",
            "name",
            "optional_scopes",
            "scopes",
            "selected_optional_scopes"
        ]
    );
    assert_eq!(stored.2, ["profile", "email"]);
    // Nor does any answer say a word about dates or ages.
    let whole = session.to_string();
    assert!(
        !whole.contains("dob") && !whole.contains("min_age"),
        "{whole}"
    );
}

#[tokio::test]
async fn a_new_sign_in_asks_for_the_date_and_hands_it_over() {
    let ctx = TestContext::new().await;
    interface(&ctx, "trusted", before()).await;
    let carbon = ctx.carbon().await;
    never_gave(&ctx, &carbon).await;
    let old = sign_in(&ctx, &carbon, "before").await;
    configure(&ctx, with_age(18, true)).await;

    // Somebody who approved Potato before sees only what is new.
    let mut b = signed_in(&ctx, &carbon).await;
    let (id, mut flow) = open(&ctx, &mut b).await;
    while flow["details"]["fields"][0]["field"] == "email" {
        flow = next_page(&ctx, &mut b, &id).await;
    }
    assert_eq!(flow["step"], "details", "{flow}");
    assert_eq!(flow["app"]["name"], "Potato");
    assert_eq!(flow["details"]["title"], "When were you born?");
    assert_eq!(flow["details"]["fields"][0]["missing"], true);
    assert!(flow["details"]["fields"][0]["value"].is_null());
    let r = b
        .post(
            &ctx,
            &format!("/v1/flows/{id}/details/add"),
            json!({"dob": "1990-03-04"}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.json);
    let flow = next_page(&ctx, &mut b, &id).await;
    assert_eq!(flow["step"], "complete", "{flow}");
    let session = exchange(&ctx, &mut b, &flow, "after").await;
    assert_eq!(session["account"]["dob"], "1990-03-04");
    assert_eq!(session["account"]["dob_given"], true);
    let view = me(&ctx, &session).await;
    assert_eq!(
        (&view["dob"], &view["dob_given"]),
        (&json!("1990-03-04"), &json!(true))
    );
    let r = refresh(&ctx, &session, "after-refresh").await;
    assert_eq!(r.json["account"]["dob"], "1990-03-04");

    // Their session on another phone goes on and still doesn't get it.
    let r = refresh(&ctx, &old, "other-phone").await;
    assert_eq!(r.status, 200, "{}", r.json);
    assert!(says_nothing_of_a_date(&r.json["account"]));
    assert!(says_nothing_of_a_date(&me(&ctx, &r.json).await));

    // Reading it is all the Interface may do with it.
    let token = session["apps"][PROFILE_APP]["access_token"]
        .as_str()
        .unwrap();
    let r = ctx
        .call(
            accounts_account::router(),
            Req::patch("/v1/interface-accounts/me")
                .bearer(token)
                .header("idempotency-key", "dob")
                .json(json!({"dob": "1980-01-01"})),
        )
        .await;
    assert_eq!(r.status, 403, "{}", r.json);
}

#[tokio::test]
async fn an_interface_turns_away_who_is_too_young() {
    let ctx = TestContext::new().await;
    interface(&ctx, "trusted", with_age(18, true)).await;
    let carbon = ctx.carbon().await;
    never_gave(&ctx, &carbon).await;
    let mut b = signed_in(&ctx, &carbon).await;
    let (id, mut flow) = open(&ctx, &mut b).await;
    while flow["details"]["fields"][0]["field"] == "email" {
        flow = next_page(&ctx, &mut b, &id).await;
    }
    let dob = aged(16);
    let r = b
        .post(
            &ctx,
            &format!("/v1/flows/{id}/details/add"),
            json!({"dob": &dob}),
        )
        .await;
    let flow = &r.json["flow"];
    assert_eq!(flow["step"], "turned_away", "{flow}");
    assert_eq!(flow["turned_away"]["by"], "app");
    assert_eq!(flow["turned_away"]["min_age"], 18);
    assert_eq!(flow["app"]["name"], "Potato");
    let r = b
        .post(
            &ctx,
            &format!("/v1/flows/{id}/review"),
            json!({"approve": false}),
        )
        .await;
    let to = r.json["flow"]["redirect_to"].as_str().unwrap();
    assert_eq!(query_param(to, "error").as_deref(), Some("access_denied"));
    let sessions: i64 = sqlx::query_scalar("select count(*) from interface_sessions")
        .fetch_one(&ctx.state.db)
        .await
        .unwrap();
    assert_eq!(sessions, 0);
    let stored: String = sqlx::query_scalar("select dob::text from accounts where uuid=$1")
        .bind(&carbon.uuid)
        .fetch_one(&ctx.state.db)
        .await
        .unwrap();
    assert_eq!(stored, dob, "it stays in their own account");
}

/// The Interface itself asks for nothing, but an app behind it requires a date.
#[tokio::test]
async fn an_app_behind_an_interface_has_its_date_asked_for_on_the_consent_page() {
    let ctx = TestContext::new().await;
    interface(&ctx, "unverified", json!({"public_client": true})).await;
    let (app, _) = common::app_with(&ctx, "ages", json!({"required_fields": ["dob"]})).await;
    sqlx::query("update interface_auth_clients set app_ids=$1")
        .bind(vec![&app.app_id])
        .execute(&ctx.state.db)
        .await
        .unwrap();
    let carbon = ctx.carbon().await;
    never_gave(&ctx, &carbon).await;
    let mut b = signed_in(&ctx, &carbon).await;
    let mut body = binding();
    body["code_challenge_method"] = json!("S256");
    let asking = "/v1/interface-auth/flows?asks_dob=true";
    let plain = "/v1/interface-auth/flows";
    let r = b.post(&ctx, asking, body.clone()).await;
    assert_eq!(
        r.error_code(),
        Some("required_detail_missing"),
        "{}",
        r.json
    );
    assert_eq!(r.json["error"]["details"]["field"], "dob");
    assert_eq!(r.json["error"]["details"]["app_id"], app.app_id.as_str());
    // The page from before can't ask, so it goes on as it did.
    assert_eq!(b.post(&ctx, plain, body.clone()).await.status, 200);

    common::set_config(&ctx, &app.app_id, json!({"min_age": 18})).await;
    let r = b.post(&ctx, plain, body.clone()).await;
    assert_eq!(
        r.error_code(),
        Some("required_detail_missing"),
        "{}",
        r.json
    );
    born(&ctx, &carbon, &aged(16)).await;
    for path in [asking, plain] {
        let r = b.post(&ctx, path, body.clone()).await;
        assert_eq!(r.status, 403);
        assert_eq!(r.error_code(), Some("too_young"), "{}", r.json);
        assert_eq!(r.json["error"]["details"]["min_age"], 18);
        assert_eq!(r.json["error"]["details"]["app_id"], app.app_id.as_str());
        assert!(r.json["error"]["details"]["app_name"].is_string());
        let back = r.json["error"]["details"]["redirect_to"].as_str().unwrap();
        assert!(back.contains("error=access_denied&state="), "{back}");
    }
    born(&ctx, &carbon, "1990-03-04").await;
    assert_eq!(b.post(&ctx, asking, body).await.status, 200);
}

/// An Interface with its own pages asks through the same actions as for an email.
#[tokio::test]
async fn an_interfaces_own_pages_can_ask_for_the_date() {
    let ctx = TestContext::new().await;
    interface(&ctx, "trusted", with_age(18, false)).await;
    let carbon = ctx.carbon().await;
    never_gave(&ctx, &carbon).await;
    let email: String =
        sqlx::query_scalar("select email from account_emails where account_uuid=$1")
            .bind(&carbon.uuid)
            .fetch_one(&ctx.state.db)
            .await
            .unwrap();
    let mut start = binding();
    start["interface_origin"] = json!("https://potato.example");
    start["code_challenge_method"] = json!("S256");
    start["asks_dob"] = json!(true);
    let created = ctx
        .call(
            router(),
            Req::post("/v1/verified-interface-auth/start")
                .bearer(SECRET)
                .json(start),
        )
        .await;
    assert_eq!(created.status, 200, "{}", created.json);
    let capability = created.json["capability"].as_str().unwrap();
    let act = async |name: &str, payload: Value| {
        ctx.call(router(), Req::post("/v1/verified-interface-auth/action").bearer(SECRET).json(json!({"interface_id":"potato","interface_origin":"https://potato.example","capability":capability,"action":name,"payload":payload}))).await
    };
    act("email", json!({"email": email})).await;
    let code = last_code(&ctx, &email).await;
    let r = act("verify", json!({"code": code})).await;
    assert_eq!(r.json["flow"]["step"], "details", "{}", r.json);
    let r = act("details_continue", json!({"share": []})).await;
    assert_eq!(r.error_code(), Some("requirements_missing"), "{}", r.json);
    let r = act("details_add", json!({"dob": "1990-03-04"})).await;
    assert_eq!(r.status, 200, "{}", r.json);
    let r = act("details_continue", json!({"share": []})).await;
    assert_eq!(r.json["flow"]["step"], "complete", "{}", r.json);
    let r = act("review", json!({})).await;
    assert_eq!(r.status, 200, "{}", r.json);
    let r = act("decision", json!({"approve": true})).await;
    let code = code_of(r.json["redirect_to"].as_str().unwrap());
    let issued = ctx
        .call(
            router(),
            Req::post("/v1/interface-auth/token")
                .header("idempotency-key", "own-pages")
                .json(json!({"interface_id": "potato", "grant_type": "authorization_code", "code": code, "redirect_uri": CALLBACK, "code_verifier": VERIFIER})),
        )
        .await;
    assert_eq!(
        issued.json["account"]["dob"], "1990-03-04",
        "{}",
        issued.json
    );
    assert_eq!(issued.json["account"]["dob_given"], true);
}

#[tokio::test]
async fn an_interfaces_own_pages_learn_who_is_too_young_and_can_end_the_sign_in() {
    let ctx = TestContext::new().await;
    interface(&ctx, "trusted", with_age(18, false)).await;
    let carbon = ctx.carbon().await;
    never_gave(&ctx, &carbon).await;
    let email: String =
        sqlx::query_scalar("select email from account_emails where account_uuid=$1")
            .bind(&carbon.uuid)
            .fetch_one(&ctx.state.db)
            .await
            .unwrap();
    let mut start = binding();
    start["interface_origin"] = json!("https://potato.example");
    start["code_challenge_method"] = json!("S256");
    start["asks_dob"] = json!(true);
    let created = ctx
        .call(
            router(),
            Req::post("/v1/verified-interface-auth/start")
                .bearer(SECRET)
                .json(start),
        )
        .await;
    let capability = created.json["capability"].as_str().unwrap();
    let act = async |name: &str, payload: Value| {
        ctx.call(router(), Req::post("/v1/verified-interface-auth/action").bearer(SECRET).json(json!({"interface_id":"potato","interface_origin":"https://potato.example","capability":capability,"action":name,"payload":payload}))).await
    };
    act("email", json!({"email": email})).await;
    let code = last_code(&ctx, &email).await;
    act("verify", json!({"code": code})).await;
    let r = act("details_add", json!({"dob": aged(16)})).await;
    assert_eq!(r.json["flow"]["step"], "turned_away", "{}", r.json);
    assert_eq!(r.json["flow"]["turned_away"]["min_age"], 18);
    let r = act("review", json!({})).await;
    assert!(!r.status.is_success(), "nothing to approve: {}", r.json);
    let r = act("signin_review", json!({"approve": false})).await;
    assert_eq!(r.json["flow"]["step"], "complete", "{}", r.json);
    assert_eq!(r.json["flow"]["outcome"], "denied");
    let r = act("decision", json!({"approve": true})).await;
    assert!(!r.status.is_success(), "{}", r.json);
}

// ------------------------------------------------------------------- registration through an Interface

async fn register(ctx: &TestContext, email: &str, dob: Option<&str>) -> (Resp, Option<Resp>) {
    let start = "/v1/interface-accounts/potato/registrations";
    let mut body = json!({"email": email, "display_name": "Registrant"});
    if let Some(dob) = dob {
        body["dob"] = json!(dob);
    }
    let key = accounts_core::test_support::rand_suffix();
    let started = ctx
        .call(
            router(),
            Req::post(start)
                .bearer(SECRET)
                .header("idempotency-key", &key)
                .json(body),
        )
        .await;
    if started.status != 201 {
        return (started, None);
    }
    let code = last_code(ctx, email).await;
    let done = ctx
        .call(
            router(),
            Req::post(&format!(
                "{start}/{}/complete",
                started.json["registration_id"].as_str().unwrap()
            ))
            .bearer(SECRET)
            .header("idempotency-key", &format!("{key}-done"))
            .json(json!({"code": code})),
        )
        .await;
    (started, Some(done))
}

async fn date_of(ctx: &TestContext, uuid: &Value) -> (String, bool) {
    let mut conn = ctx.conn().await;
    let account = accounts_core::repo::accounts::require(&mut conn, uuid.as_str().unwrap())
        .await
        .unwrap();
    (format_date(account.dob), account.dob_given())
}

#[tokio::test]
async fn a_registration_takes_a_date_that_was_sent_and_marks_one_that_was_not() {
    let ctx = TestContext::new().await;
    interface(&ctx, "unverified", json!({"public_client": true})).await;
    let (_, done) = register(&ctx, "one@example.test", Some("1990-03-04")).await;
    let done = done.unwrap();
    assert_eq!(done.status, 201, "{}", done.json);
    assert_eq!(
        date_of(&ctx, &done.json["account"]["uuid"]).await,
        ("1990-03-04".to_string(), true)
    );
    let (_, done) = register(&ctx, "two@example.test", None).await;
    let done = done.unwrap();
    assert!(!date_of(&ctx, &done.json["account"]["uuid"]).await.1);
}

#[tokio::test]
async fn a_registration_keeps_the_services_age() {
    let mut settings = Settings::for_tests();
    settings.min_age = Some(13);
    let ctx = TestContext::with_settings(settings).await;
    interface(&ctx, "unverified", json!({"public_client": true})).await;
    let (started, _) = register(&ctx, "none@example.test", None).await;
    assert_eq!(started.status, 400, "{}", started.json);

    let (_, done) = register(&ctx, "child@example.test", Some(&aged(9))).await;
    let done = done.unwrap();
    assert_eq!(done.status, 403, "{}", done.json);
    assert_eq!(done.error_code(), Some("too_young"));
    assert!(done.json["error"]["details"]["retry_at"].is_string());
    for table in [
        "interface_account_registrations",
        "otp_challenges",
        "outbound_messages",
    ] {
        let left: i64 =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("select count(*) from {table}")))
                .fetch_one(&ctx.state.db)
                .await
                .unwrap();
        assert_eq!(left, 0, "{table}");
    }
    // Another date right after doesn't help.
    let (_, done) = register(&ctx, "child@example.test", Some("1990-03-04")).await;
    assert_eq!(done.unwrap().error_code(), Some("too_young"));
    let (_, done) = register(&ctx, "adult@example.test", Some("1990-03-04")).await;
    assert_eq!(done.unwrap().status, 201);
}
