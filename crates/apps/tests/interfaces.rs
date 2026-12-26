mod common;
use accounts_core::{
    Settings,
    secrecy::SecretString,
    test_support::{Req, TestContext},
};
use common::call;
use serde_json::{Value, json};
const TOKEN: &str = "internal-token-for-tests-0123456789abcdef";
const APPS_TOKEN: &str = "apps-internal-token-for-tests-0123456789";

#[tokio::test]
async fn interface_and_apps_internal_credentials_are_separate() {
    let mut settings = Settings::for_tests();
    settings.internal_token = Some(SecretString::from(APPS_TOKEN));
    settings.interfaces_internal_token = Some(SecretString::from(TOKEN));
    let ctx = TestContext::with_settings(settings).await;
    let actor = ctx.carbon().await;
    let url = format!("/v1/internal/interfaces/eligibility/{}", actor.uuid);
    assert_eq!(call(&ctx, Req::get(&url).bearer(TOKEN)).await.status, 200);
    assert_eq!(
        call(&ctx, Req::get(&url).bearer(APPS_TOKEN)).await.status,
        401
    );
    assert_eq!(
        call(&ctx, Req::get("/v1/internal/apps").bearer(APPS_TOKEN))
            .await
            .status,
        200
    );
    assert_eq!(
        call(&ctx, Req::get("/v1/internal/apps").bearer(TOKEN))
            .await
            .status,
        401
    );
}

fn request(body: Value, key: &str) -> Req {
    Req::post("/v1/internal/interfaces/sync")
        .bearer(TOKEN)
        .header("idempotency-key", key)
        .json(body)
}

fn reconcile(body: Value, key: &str) -> Req {
    Req::post("/v1/internal/interfaces/sync/reconcile")
        .bearer(TOKEN)
        .header("idempotency-key", key)
        .json(body)
}

#[tokio::test]
async fn uncertain_cell_link_is_committed_or_fenced_under_concurrency() {
    let mut settings = Settings::for_tests();
    settings.interfaces_internal_token = Some(SecretString::from(TOKEN));
    let ctx = TestContext::with_settings(settings).await;
    let actor = ctx.carbon().await;
    let (app, _) = ctx.app_owned("interface-target", Some(&actor.uuid)).await;
    let callback = "https://one.cells.example/interface-auth/callback";
    let mut initial = json!({"interface_id":"potato","actor_uuid":actor.uuid,"revision":1,"name":"Potato","logo_url":null,"kind":"unverified","app_ids":[app.app_id],"redirect_uris":[],"allowed_origins":["https://app.example"],"branding":{},"app_descriptions":{},"active":true});
    assert_eq!(
        call(&ctx, request(initial.clone(), "initial")).await.status,
        200
    );
    let mut link = initial.clone();
    link["revision"] = json!(2);
    link["redirect_uris"] = json!([callback]);
    link["cell_broker"] =
        json!({"cell_id":"one","callback_url":callback,"generation":1,"active":true});
    let unauthorized = Req::post("/v1/internal/interfaces/sync/reconcile")
        .bearer(APPS_TOKEN)
        .header("idempotency-key", "cancel")
        .json(link.clone());
    assert_eq!(call(&ctx, unauthorized).await.status, 401);
    let cancelled = call(&ctx, reconcile(link.clone(), "cancel")).await;
    assert_eq!(cancelled.status, 200, "{}", cancelled.json);
    assert_eq!(cancelled.json, json!({"status":"cancelled","revision":2}));
    assert_eq!(
        call(&ctx, reconcile(link.clone(), "cancel")).await.json,
        cancelled.json
    );
    let delayed = call(&ctx, request(link.clone(), "cancel")).await;
    assert_eq!(delayed.status, 409);
    assert_eq!(delayed.error_code(), Some("interface_sync_cancelled"));
    let mut different = link.clone();
    different["name"] = json!("Different");
    assert_eq!(
        call(&ctx, reconcile(different.clone(), "cancel"))
            .await
            .status,
        409
    );
    assert_eq!(call(&ctx, request(different, "cancel")).await.status, 409);
    assert_eq!(
        call(&ctx, request(link.clone(), "committed")).await.status,
        200
    );
    assert_eq!(
        call(&ctx, reconcile(link.clone(), "committed")).await.json,
        json!({"status":"committed","revision":2})
    );
    link["name"] = json!("Different");
    assert_eq!(call(&ctx, reconcile(link, "committed")).await.status, 409);

    initial["interface_id"] = json!("racing");
    assert_eq!(
        call(&ctx, request(initial.clone(), "initial-race"))
            .await
            .status,
        200
    );
    initial["revision"] = json!(2);
    initial["redirect_uris"] = json!([callback]);
    initial["cell_broker"] =
        json!({"cell_id":"one","callback_url":callback,"generation":1,"active":true});
    let (sync, recovery) = tokio::join!(
        call(&ctx, request(initial.clone(), "race")),
        call(&ctx, reconcile(initial, "race")),
    );
    assert_eq!(recovery.status, 200, "{}", recovery.json);
    match recovery.json["status"].as_str().unwrap() {
        "committed" => assert_eq!(sync.status, 200, "{}", sync.json),
        "cancelled" => {
            assert_eq!(sync.status, 409);
            assert_eq!(sync.error_code(), Some("interface_sync_cancelled"));
        }
        other => panic!("unexpected recovery status {other}"),
    }
    let (receipts, cancellations): (i64, i64) = sqlx::query_as("select (select count(*) from interface_sync_operations where interface_id='racing' and key='race'), (select count(*) from interface_sync_cancellations where interface_id='racing' and key='race')")
        .fetch_one(&ctx.state.db).await.unwrap();
    assert_eq!(receipts + cancellations, 1);
    assert_eq!(receipts == 1, recovery.json["status"] == "committed");
}

#[tokio::test]
async fn broker_sync_rejects_old_or_conflicting_cell_generation() {
    let mut settings = Settings::for_tests();
    settings.interfaces_internal_token = Some(SecretString::from(TOKEN));
    let ctx = TestContext::with_settings(settings).await;
    let actor = ctx.carbon().await;
    let (app, _) = ctx.app_owned("interface-target", Some(&actor.uuid)).await;
    let one = "https://one.cells.example/interface-auth/callback";
    let two = "https://two.cells.example/interface-auth/callback";
    let mut body = json!({"interface_id":"potato","actor_uuid":actor.uuid,"revision":1,"name":"Potato","logo_url":null,"kind":"unverified","app_ids":[app.app_id],"redirect_uris":[one,two],"allowed_origins":["https://app.example"],"cell_broker":{"cell_id":"one","callback_url":one,"generation":1},"branding":{},"app_descriptions":{},"active":true});
    assert_eq!(
        call(&ctx, request(body.clone(), "broker-one")).await.status,
        200
    );
    body["revision"] = json!(2);
    body["cell_broker"] = json!({"cell_id":"two","callback_url":two,"generation":2});
    assert_eq!(
        call(&ctx, request(body.clone(), "broker-two")).await.status,
        200
    );
    body["revision"] = json!(3);
    body["cell_broker"] = json!({"cell_id":"one","callback_url":one,"generation":1});
    assert_eq!(
        call(&ctx, request(body.clone(), "broker-stale"))
            .await
            .status,
        409
    );
    body["cell_broker"] = json!({"cell_id":"one","callback_url":one,"generation":2});
    assert_eq!(
        call(&ctx, request(body.clone(), "broker-conflict"))
            .await
            .status,
        409
    );
    body["cell_broker"] = Value::Null;
    assert_eq!(
        call(&ctx, request(body.clone(), "broker-clear"))
            .await
            .status,
        409
    );
    sqlx::query("update apps set status='disabled' where app_id=$1")
        .bind(body["app_ids"][0].as_str().unwrap())
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    body["actor_uuid"] = json!("deleted-creator");
    body["cell_broker_cleanup"] = json!(true);
    body["cell_broker"] = json!({"cell_id":"two","callback_url":two,"generation":3,"active":false});
    body["redirect_uris"] = json!([one]);
    body["name"] = json!("unauthorized change");
    assert_eq!(
        call(&ctx, request(body.clone(), "cleanup-tampered"))
            .await
            .status,
        403
    );
    body["name"] = json!("Potato");
    let result = call(&ctx, request(body.clone(), "cleanup-exact")).await;
    assert_eq!(result.status, 200, "{}", result.json);
    assert_eq!(
        call(&ctx, request(body.clone(), "cleanup-exact"))
            .await
            .json,
        result.json
    );
    sqlx::query("update apps set status='active' where app_id=$1")
        .bind(body["app_ids"][0].as_str().unwrap())
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    body["actor_uuid"] = json!(actor.uuid);
    body["cell_broker_cleanup"] = json!(false);
    body["revision"] = json!(4);
    body["cell_broker"] = json!({"cell_id":"one","callback_url":one,"generation":4,"active":true});
    assert_eq!(
        call(&ctx, request(body.clone(), "broker-reselect"))
            .await
            .status,
        200
    );
    body["revision"] = json!(5);
    body["cell_broker"] = json!({"cell_id":"two","callback_url":two,"generation":3,"active":false});
    assert_eq!(call(&ctx, request(body, "old-tombstone")).await.status, 409);
}

#[tokio::test]
async fn unlink_before_initial_link_installs_a_tombstone_against_delayed_link() {
    let mut settings = Settings::for_tests();
    settings.interfaces_internal_token = Some(SecretString::from(TOKEN));
    let ctx = TestContext::with_settings(settings).await;
    let actor = ctx.carbon().await;
    let (app, _) = ctx.app_owned("interface-target", Some(&actor.uuid)).await;
    let callback = "https://one.cells.example/interface-auth/callback";
    let mut body = json!({"interface_id":"potato","actor_uuid":actor.uuid,"revision":1,"name":"Potato","logo_url":null,"kind":"unverified","app_ids":[app.app_id],"redirect_uris":[],"allowed_origins":[],"branding":{},"app_descriptions":{},"active":true});
    assert_eq!(
        call(&ctx, request(body.clone(), "initial")).await.status,
        200
    );
    body["actor_uuid"] = json!("inactive-creator");
    body["revision"] = json!(2);
    body["cell_broker_cleanup"] = json!(true);
    body["cell_broker"] =
        json!({"cell_id":"one","callback_url":callback,"generation":2,"active":false});
    assert_eq!(
        call(&ctx, request(body.clone(), "cleanup")).await.status,
        200
    );
    body["actor_uuid"] = json!(actor.uuid);
    body["revision"] = json!(3);
    body["cell_broker_cleanup"] = json!(false);
    body["cell_broker"] =
        json!({"cell_id":"one","callback_url":callback,"generation":1,"active":true});
    assert_eq!(call(&ctx, request(body, "delayed-link")).await.status, 409);
}

#[tokio::test]
async fn registry_bridge_enforces_tiers_revisions_and_atomic_secret_replay() {
    let mut settings = Settings::for_tests();
    settings.interfaces_internal_token = Some(SecretString::from(TOKEN));
    let ctx = TestContext::with_settings(settings).await;
    let actor = ctx.carbon().await;
    let coauthor = ctx.carbon().await;
    let (app, _) = ctx.app_owned("interface-target", Some(&actor.uuid)).await;
    let mut body = json!({"interface_id":"potato","actor_uuid":actor.uuid,"revision":1,"name":"Potato", "logo_url":null, "kind":"unverified", "app_ids":[app.app_id], "redirect_uris":["https://potato.example/callback"], "allowed_origins":["https://potato.example"],"branding":{},"app_descriptions":{},"active":true});
    let created = call(&ctx, request(body.clone(), "op-1")).await;
    assert_eq!(created.status, 200, "{}", created.json);
    let secret = created.json["interface_secret"].as_str().unwrap();
    assert!(secret.starts_with("sif_secret_"));
    let replay = call(&ctx, request(body.clone(), "op-1")).await;
    assert_eq!(replay.json, created.json);
    sqlx::query("update interface_sync_operations set created_at=now()-interval '2 days' where interface_id='potato' and key='op-1'").execute(&ctx.state.db).await.unwrap();
    assert_eq!(
        call(&ctx, request(body.clone(), "op-1")).await.json,
        created.json
    );
    let ack = || {
        Req::post("/v1/internal/interfaces/sync/ack")
            .bearer(TOKEN)
            .json(json!({"interface_id":"potato","key":"op-1"}))
    };
    assert_eq!(call(&ctx, ack()).await.status, 200);
    assert_eq!(call(&ctx, ack()).await.status, 200);
    assert!(
        call(&ctx, request(body.clone(), "op-1"))
            .await
            .json
            .get("interface_secret")
            .is_none()
    );
    let different_key = call(&ctx, request(body.clone(), "op-2")).await;
    assert_eq!(different_key.status, 409);
    body["revision"] = json!(2);
    body["kind"] = json!("trusted");
    assert_eq!(call(&ctx, request(body.clone(), "op-3")).await.status, 403);
    sqlx::query("insert into interface_creator_eligibility(account_uuid,verified,trusted) values($1,true,true)").bind(&actor.uuid).execute(&ctx.state.db).await.unwrap();
    assert_eq!(call(&ctx, request(body.clone(), "op-3")).await.status, 200);
    body["revision"] = json!(3);
    body["actor_uuid"] = json!(coauthor.uuid);
    body["name"] = json!("Potato edited");
    let update = call(&ctx, request(body.clone(), "op-4")).await;
    assert_eq!(update.status, 200, "{}", update.json);
    assert!(update.json.get("interface_secret").is_none());
    let eligibility = call(
        &ctx,
        Req::get(&format!(
            "/v1/internal/interfaces/eligibility/{}",
            coauthor.uuid
        ))
        .bearer(TOKEN),
    )
    .await;
    assert_eq!(eligibility.json, json!({"verified":false,"trusted":false}));
    body["revision"] = json!(4);
    body["redirect_uris"] = json!(["https://evil.example/callback#fragment"]);
    assert_eq!(call(&ctx, request(body, "op-5")).await.status, 400);
}

#[tokio::test]
async fn tier_request_is_durable_and_does_not_grant_eligibility() {
    let mut settings = Settings::for_tests();
    settings.interfaces_internal_token = Some(SecretString::from(TOKEN));
    let ctx = TestContext::with_settings(settings).await;
    let actor = ctx.carbon().await;
    let (app, _) = ctx.app_owned("tier-target", Some(&actor.uuid)).await;
    let body = json!({"interface_id":"potato","actor_uuid":actor.uuid,"revision":1,"name":"Potato", "logo_url":null, "kind":"unverified", "app_ids":[app.app_id], "redirect_uris":[], "allowed_origins":[],"branding":{},"app_descriptions":{},"active":true});
    assert_eq!(call(&ctx, request(body, "create")).await.status, 200);
    let submit = || {
        Req::post("/v1/internal/interfaces/potato/requests")
            .bearer(TOKEN)
            .header("idempotency-key", "ask-1")
            .json(json!({"actor_uuid":actor.uuid,"kind":"trusted","reason":"A reason"}))
    };
    let first = call(&ctx, submit()).await;
    assert_eq!(first.status, 200, "{}", first.json);
    assert_eq!(first.json["created"], true);
    assert_eq!(call(&ctx, submit()).await.json, first.json);
    let by_handle = call(
        &ctx,
        Req::post("/v1/internal/interfaces/potato/requests")
            .bearer(TOKEN)
            .header("idempotency-key", "ask-2")
            .json(json!({"actor_uuid":actor.handle,"kind":"verified","reason":"A reason"})),
    )
    .await;
    assert_eq!(by_handle.status, 404, "{}", by_handle.json);
    let count: i64 =
        sqlx::query_scalar("select count(*) from interface_tier_request_notifications")
            .fetch_one(&ctx.state.db)
            .await
            .unwrap();
    assert_eq!(count, 2);
    let eligibility = call(
        &ctx,
        Req::get(&format!(
            "/v1/internal/interfaces/eligibility/{}",
            actor.uuid
        ))
        .bearer(TOKEN),
    )
    .await;
    assert_eq!(eligibility.json, json!({"verified":false,"trusted":false}));
}

#[tokio::test]
async fn cell_localhost_subdomains_are_allowed_but_lookalikes_are_not() {
    let mut settings = Settings::for_tests();
    settings.interfaces_internal_token = Some(SecretString::from(TOKEN));
    let ctx = TestContext::with_settings(settings).await;
    let account = ctx.carbon().await;
    let (app, _) = ctx.app_owned("local-target", Some(&account.uuid)).await;
    let mut body = json!({"interface_id":"celltest","actor_uuid":account.uuid,"revision":1,"name":"Cell", "logo_url":null, "kind":"unverified", "app_ids":[app.app_id], "redirect_uris":["http://cell-id.cells.localhost:8674/interface-auth/callback"], "allowed_origins":["http://cell-id.cells.localhost:8674"],"branding":{},"app_descriptions":{},"active":true});
    let valid = call(&ctx, request(body.clone(), "local-1")).await;
    assert_eq!(valid.status, 200, "{}", valid.json);
    body["revision"] = json!(2);
    body["redirect_uris"] = json!(["http://localhost.evil.test/callback"]);
    assert_eq!(call(&ctx, request(body, "local-2")).await.status, 400);
}

#[tokio::test]
async fn interface_custom_pages_validate_and_provider_secrets_are_refused() {
    let mut settings = Settings::for_tests();
    settings.interfaces_internal_token = Some(SecretString::from(TOKEN));
    let ctx = TestContext::with_settings(settings).await;
    let actor = ctx.carbon().await;
    let (app, _) = ctx.app_owned("custom-target", Some(&actor.uuid)).await;
    let mut body = json!({"interface_id":"custom-interface","actor_uuid":actor.uuid,"revision":1,"name":"Custom", "logo_url":null,"kind":"unverified","app_ids":[app.app_id],"redirect_uris":[],"allowed_origins":[],"branding":{},"app_descriptions":{},"active":true,
        "signin_config":{"required_fields":["email"],"optional_fields":["timezone"],"flow":{"steps":[{"id":"contact","fields":["email"],"title":"Contact"},{"id":"zone","fields":["timezone"],"title":"Zone"}],"review":true},"allow_signup":false,"remember_browser":false,"allowed_email_domains":["example.test"]}});
    let created = call(&ctx, request(body.clone(), "custom-1")).await;
    assert_eq!(created.status, 200, "{}", created.json);
    body["revision"] = json!(2);
    body["signin_config"]["google"] = json!({"client_secret":"fixture-secret"});
    assert_eq!(call(&ctx, request(body, "custom-2")).await.status, 400);
}

#[tokio::test]
async fn an_interface_can_be_deleted_after_a_target_app_is_disabled() {
    let mut settings = Settings::for_tests();
    settings.interfaces_internal_token = Some(SecretString::from(TOKEN));
    let ctx = TestContext::with_settings(settings).await;
    let actor = ctx.carbon().await;
    let (app, _) = ctx.app_owned("lifecycle-target", Some(&actor.uuid)).await;
    let mut body = json!({"interface_id":"lifecycle","actor_uuid":actor.uuid,"revision":1,"name":"Lifecycle","kind":"unverified","app_ids":[app.app_id],"redirect_uris":[],"allowed_origins":[],"branding":{},"app_descriptions":{},"active":true});
    let created = call(&ctx, request(body.clone(), "create")).await;
    assert_eq!(created.status, 200, "{}", created.json);
    sqlx::query("UPDATE apps SET status='disabled' WHERE app_id=$1")
        .bind(&app.app_id)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    body["active"] = json!(false);
    body["revision"] = json!(2);
    let deleted = call(&ctx, request(body.clone(), "delete")).await;
    assert_eq!(deleted.status, 200, "{}", deleted.json);
    body["active"] = json!(true);
    body["revision"] = json!(3);
    assert_ne!(
        call(&ctx, request(body.clone(), "restore-disabled"))
            .await
            .status,
        200
    );
    sqlx::query("UPDATE apps SET status='active' WHERE app_id=$1")
        .bind(&app.app_id)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    let restored = call(&ctx, request(body, "restore")).await;
    assert_eq!(restored.status, 200, "{}", restored.json);
}

/// The logos of interfaces are files at Silicon Interfaces, whose address changes. Accounts keeps
/// its own copy of the links for the sign-in page.
#[tokio::test]
async fn saved_logo_links_follow_the_new_interfaces_address() {
    const OLD: &str = "https://api.interfaces.teamofsilicons.com/v1/files";
    const NEW: &str = "https://backend.interfaces.acme.test/v1/files";
    let mut settings = Settings::for_tests();
    settings.interfaces_internal_token = Some(SecretString::from(TOKEN));
    let ctx = TestContext::with_settings(settings).await;
    let actor = ctx.carbon().await;
    let (app, _) = ctx.app_owned("logo-target", Some(&actor.uuid)).await;
    let own = "https://cdn.example/https://api.interfaces.teamofsilicons.com/v1/files/x.png";
    let body = |id: &str, revision: i64, logo: Value, branding: Value| json!({"interface_id":id,"actor_uuid":actor.uuid,"revision":revision,"name":id,"logo_url":logo,"kind":"unverified","app_ids":[app.app_id],"redirect_uris":[],"allowed_origins":[],"branding":branding,"app_descriptions":{},"active":true});
    for (id, logo, branding) in [
        (
            "stored",
            json!(format!("{OLD}/a.png?v=2")),
            json!({"logo_url":format!("{OLD}/b.png"),"logo_dark_url":format!("{OLD}/c.png"),"background_image_url":format!("{OLD}/d.png"),"primary_color":"#112233"}),
        ),
        (
            "mixed",
            Value::Null,
            json!({"logo_url":own,"logo_dark_url":format!("{OLD}/e.png")}),
        ),
        (
            "elsewhere",
            json!(own),
            json!({"logo_url":"https://api.interfaces.teamofsilicons.com.example/v1/f.png"}),
        ),
        ("plain", Value::Null, json!({})),
    ] {
        let saved = call(&ctx, request(body(id, 7, logo, branding), id)).await;
        assert_eq!(saved.status, 200, "{}", saved.json);
    }
    let rows = || async {
        sqlx::query_as::<_, (String, i64, Option<String>, Value)>(
            "select interface_id, revision, logo_url, branding from interface_auth_clients order by interface_id",
        )
        .fetch_all(&ctx.db.pool)
        .await
        .unwrap()
    };
    let before = rows().await;

    let mut settings = ctx.state.settings.as_ref().clone();
    let moved = async |settings: &Settings| {
        accounts_apps::move_saved_interface_links(&ctx.state.db, settings)
            .await
            .expect("move")
    };
    assert_eq!(moved(&settings).await, 0, "not before the address is set");
    assert_eq!(rows().await, before);

    settings.interfaces_backend_url = Some("https://backend.interfaces.acme.test".into());
    assert_eq!(moved(&settings).await, 2);
    let after = rows().await;
    assert_eq!(
        after,
        vec![
            before[0].clone(),
            (
                "mixed".into(),
                7,
                None,
                json!({"logo_url":own,"logo_dark_url":format!("{NEW}/e.png")}),
            ),
            before[2].clone(),
            (
                "stored".into(),
                7,
                Some(format!("{NEW}/a.png?v=2")),
                json!({"logo_url":format!("{NEW}/b.png"),"logo_dark_url":format!("{NEW}/c.png"),"background_image_url":format!("{NEW}/d.png"),"primary_color":"#112233"}),
            ),
        ],
        "only links to the old address change, and no revision"
    );
    assert_eq!(moved(&settings).await, 0, "nothing left to do");

    // The registry's next save still counts up from the number it knows.
    let next = body("stored", 8, json!(format!("{NEW}/g.png")), json!({}));
    let saved = call(&ctx, request(next, "next")).await;
    assert_eq!(saved.status, 200, "{}", saved.json);
}
