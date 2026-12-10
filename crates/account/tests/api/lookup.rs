//! `GET /v1/ids/available`, `GET /v1/accounts/{uuid}`, `GET /v1/accounts/by-id/{id}`.

use accounts_core::ids::AccountId;
use accounts_core::models::AccountKind;
use accounts_core::repo::accounts;
use accounts_core::test_support::{CarbonSpec, Req, TestContext, rand_suffix};
use serde_json::{Value, json};

use crate::common::*;

fn available(id: &str) -> Req {
    Req::get(&format!("/v1/ids/available?id={}", id.replace(':', "%3A")))
}

#[tokio::test]
async fn id_availability_reports_each_reason() {
    let ctx = TestContext::new().await;
    let handle = format!("taken-{}", rand_suffix());
    let owner = ctx
        .carbon_with(CarbonSpec {
            handle: Some(handle.clone()),
            ..Default::default()
        })
        .await;

    let r = call(&ctx, available(&format!("c:{handle}"))).await;
    assert_status(&r, 200);
    assert_eq!(r.json["available"], false);
    assert_eq!(r.json["reason"], "taken");
    assert_eq!(r.json["id"], format!("c:{handle}"));
    assert_eq!(r.json["reclaimable"], false);
    let suggestions: Vec<String> = r.json["suggestions"]
        .as_array()
        .expect("suggestions")
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    assert_eq!(suggestions.len(), 3, "{}", r.json);
    for s in &suggestions {
        assert!(s.starts_with(&format!("c:{handle}")), "{s}");
        let check = call(&ctx, available(s)).await;
        assert_eq!(check.json["available"], true, "suggested ids are free: {s}");
    }

    // Ids are case-insensitive; the Silicon id with the same handle is a different id.
    let r = call(&ctx, available(&format!("C:{}", handle.to_uppercase()))).await;
    assert_eq!(r.json["reason"], "taken");
    let r = call(&ctx, available(&format!("si:{handle}"))).await;
    assert_eq!(r.json["available"], true);
    assert_eq!(r.json["reason"], Value::Null);
    assert_eq!(r.json["suggestions"], serde_json::json!([]));
    // An invalid handle still gets valid ids built from it; no prefix means no kind to suggest.
    let r = call(&ctx, available("c:John%20Smith!")).await;
    assert_eq!(r.json["reason"], "invalid");
    assert!(
        r.json["suggestions"]
            .as_array()
            .is_some_and(|s| s.iter().any(|v| v == "c:john-smith")),
        "{}",
        r.json
    );
    let r = call(&ctx, available("saket")).await;
    assert_eq!(r.json["suggestions"], serde_json::json!([]));

    let r = call(&ctx, available("c:admin")).await;
    assert_eq!(
        (r.json["available"].clone(), r.json["reason"].clone()),
        (Value::Bool(false), Value::from("reserved_word"))
    );

    for bad in ["saket", "c:ab", "c:has%20space"] {
        let r = call(&ctx, available(bad)).await;
        assert_status(&r, 200);
        assert_eq!(r.json["reason"], "invalid", "{bad}: {}", r.json);
        assert!(r.json["message"].as_str().is_some_and(|m| !m.is_empty()));
    }
    let long = format!("c:{}", "x".repeat(500));
    let r = call(&ctx, available(&long)).await;
    assert_eq!(r.json["reason"], "invalid");
    assert!(
        r.json["message"].as_str().is_some_and(|m| m.len() < 200),
        "long inputs are not echoed back: {}",
        r.json
    );

    let r = call(&ctx, Req::get("/v1/ids/available")).await;
    assert_error(&r, 400, "invalid_query");

    // An old id is reserved for its previous owner, who sees it as reclaimable.
    let mut conn = ctx.conn().await;
    let new_id =
        AccountId::new(AccountKind::Carbon, &format!("moved-{}", rand_suffix())).expect("id");
    accounts::change_id(&mut conn, &owner.uuid, &new_id, &owner.uuid)
        .await
        .expect("change id");
    drop(conn);
    let r = call(&ctx, available(&format!("c:{handle}"))).await;
    assert_eq!(r.json["reason"], "reserved");
    assert_eq!(r.json["available"], false);
    let owner_token = token(&ctx, &owner).await;
    let r = call(&ctx, available(&format!("c:{handle}")).bearer(&owner_token)).await;
    assert_eq!(r.json["available"], true, "{}", r.json);
    assert_eq!(r.json["reclaimable"], true);
    let other = ctx.carbon().await;
    let cookie = ctx.browser_session(&other).await;
    let r = call(
        &ctx,
        available(&format!("c:{handle}")).session(&ctx.state.settings, &cookie),
    )
    .await;
    assert_eq!(r.json["reason"], "reserved");

    // Explicit credentials that don't work are an error, not anonymous access.
    let r = call(&ctx, available("c:whatever").bearer("eyJnot.a.jwt")).await;
    assert_status(&r, 401);
}

#[tokio::test]
async fn a_custodian_checks_ids_for_its_silicon() {
    let ctx = TestContext::new().await;
    let custodian = ctx.carbon().await;
    let (silicon, _) = ctx.silicon(&custodian.uuid).await;
    let old_id = silicon.handle.clone().expect("si:id");
    let mut conn = ctx.conn().await;
    let new_id =
        AccountId::new(AccountKind::Silicon, &format!("renamed-{}", rand_suffix())).expect("id");
    accounts::change_id(&mut conn, &silicon.uuid, &new_id, &custodian.uuid)
        .await
        .expect("change id");
    drop(conn);
    let tok = token(&ctx, &custodian).await;
    let for_silicon = |id: &str, target: &str| {
        Req::get(&format!(
            "/v1/ids/available?id={}&for={}",
            id.replace(':', "%3A"),
            target.replace(':', "%3A")
        ))
    };

    // As the custodian itself the old id is someone else's reservation…
    let r = call(&ctx, available(&old_id).bearer(&tok)).await;
    assert_eq!(r.json["reason"], "reserved", "{}", r.json);
    // …but for the Silicon (by uuid or by its current si:id) it can be taken back.
    for target in [silicon.uuid.clone(), new_id.to_string()] {
        let r = call(&ctx, for_silicon(&old_id, &target).bearer(&tok)).await;
        assert_status(&r, 200);
        assert_eq!(r.json["available"], true, "{target}: {}", r.json);
        assert_eq!(r.json["reclaimable"], true);
        let message = r.json["message"].as_str().expect("message");
        assert!(
            message.contains(&format!("was an id of {new_id}"))
                && message.contains("take it back for it"),
            "{message}"
        );
    }
    // Its current id is its own.
    let r = call(
        &ctx,
        for_silicon(&new_id.to_string(), &silicon.uuid).bearer(&tok),
    )
    .await;
    assert_eq!(r.json["reason"], "taken");
    assert_eq!(
        r.json["message"],
        format!("{new_id} is already the id of {new_id}.")
    );
    // The caller's own uuid is allowed (same as leaving for= out).
    let r = call(&ctx, for_silicon(&old_id, &custodian.uuid).bearer(&tok)).await;
    assert_eq!(r.json["reason"], "reserved");

    // Another Carbon can't ask for someone else's Silicon, and nobody can without a session.
    let stranger = ctx.carbon().await;
    let r = call(
        &ctx,
        for_silicon(&old_id, &silicon.uuid).bearer(&token(&ctx, &stranger).await),
    )
    .await;
    assert_error(&r, 404, "silicon_not_found");
    let r = call(&ctx, for_silicon(&old_id, &silicon.uuid)).await;
    assert_error(&r, 401, "unauthenticated");
    // A blank for= is the same as leaving it out.
    let r = call(
        &ctx,
        Req::get(&format!(
            "/v1/ids/available?id={}&for=",
            old_id.replace(':', "%3A")
        )),
    )
    .await;
    assert_eq!(r.json["reason"], "reserved");
}

#[tokio::test]
async fn id_availability_is_rate_limited_per_ip() {
    let ctx = TestContext::new().await;
    ctx.exec(
        "insert into rate_limits (bucket, window_started_at, count) values ('ids_available:ip:unknown', now(), 120)",
    )
    .await;
    let r = call(&ctx, available("c:someone")).await;
    assert_error(&r, 429, "rate_limited");
    assert!(r.headers.get("retry-after").is_some());
    assert!(
        r.json["error"]["details"]["retry_after_seconds"]
            .as_u64()
            .is_some()
    );
}

#[tokio::test]
async fn lookup_by_uuid_with_app_or_session() {
    let ctx = TestContext::new().await;
    let carbon = ctx.carbon().await;
    let (silicon, _) = ctx.silicon(&carbon.uuid).await;
    let (app, secret) = ctx.app("lookup").await;
    let path = format!("/v1/accounts/{}", carbon.uuid);

    // An app gets the public identity only: never a display name or photo (see
    // `app_lookups_never_hand_back_what_the_account_took_back`).
    let r = call(&ctx, Req::get(&path).basic(&app.app_id, &secret)).await;
    assert_status(&r, 200);
    assert_eq!(
        r.json,
        json!({
            "uuid": carbon.uuid,
            "kind": "carbon",
            "id": carbon.handle.clone().expect("id"),
            "status": "active",
        }),
        "Carbons have no custodian, and lookups never expose contacts"
    );

    let r = call(
        &ctx,
        Req::get(&format!("/v1/accounts/{}", silicon.uuid)).basic(&app.app_id, &secret),
    )
    .await;
    assert_status(&r, 200);
    assert_eq!(
        r.json,
        json!({
            "uuid": silicon.uuid,
            "kind": "silicon",
            "id": silicon.handle.clone().expect("si:id"),
            "status": "active",
            // As apps see a custodian everywhere: uuid and c:id.
            "custodian": { "uuid": carbon.uuid, "id": carbon.handle.clone().expect("id") },
        })
    );

    let pending = pending_silicon(&ctx).await;
    let r = call(
        &ctx,
        Req::get(&format!("/v1/accounts/{}", pending.uuid)).basic(&app.app_id, &secret),
    )
    .await;
    assert_eq!(r.json["status"], "pending_custodian");
    assert!(
        r.json
            .as_object()
            .expect("object")
            .contains_key("custodian")
    );
    assert_eq!(r.json["custodian"], Value::Null);

    // A signed-in Carbon or Silicon gets the AccountSummary, and a Silicon's custodian's.
    let tok = token(&ctx, &silicon).await;
    let r = call(&ctx, Req::get(&path).bearer(&tok)).await;
    assert_status(&r, 200);
    assert_eq!(r.json["display_name"], carbon.display_name);
    assert_eq!(r.json["pfp_url"], carbon.pfp_url);
    assert!(
        r.json.get("email").is_none(),
        "lookups never expose contacts"
    );
    let cookie = ctx.browser_session(&carbon).await;
    let r = call(&ctx, Req::get(&path).session(&ctx.state.settings, &cookie)).await;
    assert_status(&r, 200);
    assert_eq!(r.json["display_name"], carbon.display_name);
    let r = call(
        &ctx,
        Req::get(&format!("/v1/accounts/{}", silicon.uuid)).session(&ctx.state.settings, &cookie),
    )
    .await;
    assert_eq!(r.json["display_name"], silicon.display_name);
    assert_eq!(r.json["custodian"]["uuid"], carbon.uuid);
    assert_eq!(r.json["custodian"]["display_name"], carbon.display_name);
    assert_eq!(r.json["custodian"]["pfp_url"], carbon.pfp_url);
    let r = call(
        &ctx,
        Req::get(&format!("/v1/accounts/{}", pending.uuid)).session(&ctx.state.settings, &cookie),
    )
    .await;
    assert_eq!(r.json["custodian"], Value::Null);
    assert_eq!(r.json["display_name"], "Waiting Silicon");

    let r = call(&ctx, Req::get(&path)).await;
    assert_error(&r, 401, "unauthenticated");
    let r = call(&ctx, Req::get(&path).basic(&app.app_id, "sa_app_wrong")).await;
    assert_error(&r, 401, "invalid_app_credentials");
    // An app's own access token is not a first-party session.
    let app_token = ctx
        .tokens_for(
            &carbon,
            &app.app_id,
            &[accounts_core::models::Scope::Profile],
        )
        .await
        .access_token;
    let r = call(&ctx, Req::get(&path).bearer(&app_token)).await;
    assert_error(&r, 401, "token_wrong_audience");

    let r = call(
        &ctx,
        Req::get("/v1/accounts/zzzzzzzz").basic(&app.app_id, &secret),
    )
    .await;
    assert_error(&r, 404, "account_not_found");
    let r = call(
        &ctx,
        Req::get("/v1/accounts/c:saket").basic(&app.app_id, &secret),
    )
    .await;
    assert_error(&r, 400, "invalid_uuid");
    assert!(
        r.json["error"]["hint"]
            .as_str()
            .is_some_and(|h| h.contains("/v1/accounts/by-id/c:saket"))
    );
    let r = call(
        &ctx,
        Req::get("/v1/accounts/no*pe").basic(&app.app_id, &secret),
    )
    .await;
    assert_error(&r, 400, "invalid_uuid");

    let gone = ctx.carbon().await;
    let mut conn = ctx.conn().await;
    accounts::delete_account(&mut conn, &ctx.state.settings, &gone.uuid, &gone.uuid, true)
        .await
        .expect("delete");
    drop(conn);
    let r = call(
        &ctx,
        Req::get(&format!("/v1/accounts/{}", gone.uuid)).basic(&app.app_id, &secret),
    )
    .await;
    assert_error(&r, 404, "account_deleted");
}

#[tokio::test]
async fn lookup_by_current_id_only() {
    let ctx = TestContext::new().await;
    let handle = format!("byid-{}", rand_suffix());
    let carbon = ctx
        .carbon_with(CarbonSpec {
            handle: Some(handle.clone()),
            ..Default::default()
        })
        .await;
    let (app, secret) = ctx.app("byid").await;

    for path in [
        format!("/v1/accounts/by-id/c:{handle}"),
        format!("/v1/accounts/by-id/c%3A{handle}"),
        format!("/v1/accounts/by-id/C:{}", handle.to_uppercase()),
    ] {
        let r = call(&ctx, Req::get(&path).basic(&app.app_id, &secret)).await;
        assert_status(&r, 200);
        assert_eq!(r.json["uuid"], carbon.uuid, "{path}");
    }

    let r = call(
        &ctx,
        Req::get("/v1/accounts/by-id/c:nobody-has-this").basic(&app.app_id, &secret),
    )
    .await;
    assert_error(&r, 404, "account_not_found");
    let r = call(
        &ctx,
        Req::get(&format!("/v1/accounts/by-id/{handle}")).basic(&app.app_id, &secret),
    )
    .await;
    assert_error(&r, 400, "invalid_id");

    // After an id change the old id no longer resolves, and the hint says why.
    let mut conn = ctx.conn().await;
    let new_id =
        AccountId::new(AccountKind::Carbon, &format!("new-{}", rand_suffix())).expect("id");
    accounts::change_id(&mut conn, &carbon.uuid, &new_id, &carbon.uuid)
        .await
        .expect("change");
    drop(conn);
    let r = call(
        &ctx,
        Req::get(&format!("/v1/accounts/by-id/c:{handle}")).basic(&app.app_id, &secret),
    )
    .await;
    assert_error(&r, 404, "account_not_found");
    assert!(
        r.json["error"]["hint"]
            .as_str()
            .is_some_and(|h| h.contains("reserved")),
        "{}",
        r.json
    );
    let r = call(
        &ctx,
        Req::get(&format!("/v1/accounts/by-id/{new_id}")).basic(&app.app_id, &secret),
    )
    .await;
    assert_eq!(r.json["uuid"], carbon.uuid);
}

#[tokio::test]
async fn trusted_directory_reads_only_names_and_photos_of_registered_active_accounts() {
    let mut ctx = TestContext::new().await;
    let carbon = ctx.carbon().await;
    let (silicon, _) = ctx.silicon(&carbon.uuid).await;
    let pending = pending_silicon(&ctx).await;
    let (directory, secret) = ctx.app("directory").await;
    let (ordinary, ordinary_secret) = ctx.app("ordinary").await;
    let path = format!("/v1/accounts/{}", carbon.uuid);
    // Even a correctly authenticated app needs the operator's explicit grant.
    let r = call(&ctx, Req::get(&path).basic(&directory.app_id, &secret)).await;
    assert!(r.json.get("pfp_url").is_none());
    std::sync::Arc::make_mut(&mut ctx.state.settings)
        .profile_directory_app_ids
        .push(directory.app_id.clone());
    for account in [&carbon, &silicon] {
        for path in [
            format!("/v1/accounts/{}", account.uuid),
            format!("/v1/accounts/by-id/{}", account.handle.as_ref().unwrap()),
        ] {
            let r = call(&ctx, Req::get(&path).basic(&directory.app_id, &secret)).await;
            assert_status(&r, 200);
            assert_eq!(r.json["display_name"], account.display_name);
            assert_eq!(r.json["pfp_url"], account.pfp_url);
            for key in r.json.as_object().unwrap().keys() {
                assert!(
                    [
                        "uuid",
                        "id",
                        "kind",
                        "status",
                        "display_name",
                        "pfp_url",
                        "custodian"
                    ]
                    .contains(&key.as_str()),
                    "unexpected directory field: {key}"
                );
            }
            if let Some(custodian) = r.json.get("custodian") {
                assert_eq!(
                    custodian,
                    &json!({"uuid": carbon.uuid, "id": carbon.handle})
                );
            }
        }
    }
    let count: i64 = sqlx::query_scalar("select count(*) from memberships where app_id=$1")
        .bind(&directory.app_id)
        .fetch_one(&ctx.state.db)
        .await
        .unwrap();
    assert_eq!(
        count, 0,
        "directory lookups do not enroll accounts in the requesting app"
    );

    // Removing a sign-in grant does not remove the operator's separate directory capability.
    ctx.membership(
        &directory.app_id,
        &carbon.uuid,
        &[accounts_core::models::Scope::Profile],
    )
    .await;
    sqlx::query(
        "update memberships set status='access_removed',granted_scopes='{}' where app_id=$1",
    )
    .bind(&directory.app_id)
    .execute(&ctx.state.db)
    .await
    .unwrap();
    let r = call(&ctx, Req::get(&path).basic(&directory.app_id, &secret)).await;
    assert_eq!(r.json["pfp_url"], carbon.pfp_url);
    let r = call(
        &ctx,
        Req::get(&path).basic(&ordinary.app_id, &ordinary_secret),
    )
    .await;
    assert!(r.json.get("display_name").is_none() && r.json.get("pfp_url").is_none());
    let r = call(
        &ctx,
        Req::get(&format!("/v1/accounts/{}", pending.uuid)).basic(&directory.app_id, &secret),
    )
    .await;
    assert!(r.json.get("display_name").is_none() && r.json.get("pfp_url").is_none());
    sqlx::query("update accounts set status='unclaimed' where uuid=$1")
        .bind(&carbon.uuid)
        .execute(&ctx.state.db)
        .await
        .unwrap();
    let r = call(&ctx, Req::get(&path).basic(&directory.app_id, &secret)).await;
    assert!(r.json.get("pfp_url").is_none());
    sqlx::query("update accounts set status='active' where uuid=$1")
        .bind(&carbon.uuid)
        .execute(&ctx.state.db)
        .await
        .unwrap();
    sqlx::query("update memberships set granted_scopes='{}' where app_id='silicon-accounts' and account_uuid=$1")
        .bind(&carbon.uuid).execute(&ctx.state.db).await.unwrap();
    let r = call(&ctx, Req::get(&path).basic(&directory.app_id, &secret)).await;
    assert!(r.json.get("pfp_url").is_none());
    sqlx::query("update accounts set status='deleted',handle=null where uuid=$1")
        .bind(&silicon.uuid)
        .execute(&ctx.state.db)
        .await
        .unwrap();
    let r = call(
        &ctx,
        Req::get(&format!("/v1/accounts/{}", silicon.uuid)).basic(&directory.app_id, &secret),
    )
    .await;
    assert_error(&r, 404, "account_deleted");
}

/// An app whose access the Carbon removed was told on /apps it "can no longer see anything about
/// you", and its user base shows "Access removed" and the default photo whatever the Carbon
/// changes afterwards. The lookups once answered any app the account's current display name and
/// photo, so one call undid that. Apps get the public identity only (uuid, kind, id, status),
/// whatever their membership: the display name and photo are read from the app's user base,
/// which follows what the account shares with it.
#[tokio::test]
async fn app_lookups_never_hand_back_what_the_account_took_back() {
    let ctx = TestContext::new().await;
    let carbon = ctx.carbon().await;
    let (pixel, pixel_secret) = ctx.app("pixel").await;
    let (stranger, stranger_secret) = ctx.app("stranger").await;
    ctx.membership(
        &pixel.app_id,
        &carbon.uuid,
        &[accounts_core::models::Scope::Profile],
    )
    .await;
    let cookie = ctx.browser_session(&carbon).await;
    let by_uuid = format!("/v1/accounts/{}", carbon.uuid);
    let by_id = |id: &str| format!("/v1/accounts/by-id/{id}");
    let fields = |v: &Value| {
        let mut keys: Vec<String> = v.as_object().expect("object").keys().cloned().collect();
        keys.sort();
        keys
    };
    let public = vec!["id", "kind", "status", "uuid"];

    // While it is a member, and for an app the Carbon never signed into: the public identity.
    for (app_id, secret) in [
        (&pixel.app_id, &pixel_secret),
        (&stranger.app_id, &stranger_secret),
    ] {
        let r = call(&ctx, Req::get(&by_uuid).basic(app_id, secret)).await;
        assert_status(&r, 200);
        assert_eq!(fields(&r.json), public, "{app_id}: {}", r.json);
    }

    let r = call(
        &ctx,
        Req::delete(&format!("/v1/me/apps/{}", pixel.app_id)).session(&ctx.state.settings, &cookie),
    )
    .await;
    assert_status(&r, 204);
    let renamed = format!("Mira Renamed {}", rand_suffix());
    let r = call(
        &ctx,
        Req::patch("/v1/me")
            .session(&ctx.state.settings, &cookie)
            .json(json!({ "display_name": renamed })),
    )
    .await;
    assert_status(&r, 200);
    let new_handle = format!("mira-{}", rand_suffix());
    let r = call(
        &ctx,
        Req::post("/v1/me/id")
            .session(&ctx.state.settings, &cookie)
            .json(json!({ "id": new_handle })),
    )
    .await;
    assert_status(&r, 200);
    let new_id = format!("c:{new_handle}");

    // The uuid still resolves to the current id (UNDERSTANDING.md), and nothing else comes back.
    for path in [by_uuid.clone(), by_id(&new_id)] {
        let r = call(&ctx, Req::get(&path).basic(&pixel.app_id, &pixel_secret)).await;
        assert_status(&r, 200);
        assert_eq!(fields(&r.json), public, "{path}: {}", r.json);
        assert_eq!(r.json["id"], new_id.as_str());
        assert_eq!(r.json["uuid"], carbon.uuid);
        let body = r.json.to_string();
        assert!(!body.contains(&renamed), "{path}: {body}");
    }
    // The Carbon themself (and any signed-in account) still sees the full summary.
    let r = call(
        &ctx,
        Req::get(&by_uuid).session(&ctx.state.settings, &cookie),
    )
    .await;
    assert_eq!(r.json["display_name"], renamed.as_str());
    assert!(r.json["pfp_url"].as_str().is_some());
}

#[tokio::test]
async fn lookups_are_rate_limited_per_caller() {
    let ctx = TestContext::new().await;
    let carbon = ctx.carbon().await;
    let other = ctx.carbon().await;
    let (app, secret) = ctx.app("walker").await;
    let by_uuid = format!("/v1/accounts/{}", other.uuid);
    let by_id = format!("/v1/accounts/by-id/{}", other.handle.clone().expect("id"));
    let tok = token(&ctx, &carbon).await;

    // Each lookup counts for its caller.
    assert_status(&call(&ctx, Req::get(&by_uuid).bearer(&tok)).await, 200);
    assert_status(
        &call(&ctx, Req::get(&by_id).basic(&app.app_id, &secret)).await,
        200,
    );
    let count = |bucket: String| {
        let ctx = &ctx;
        async move {
            sqlx::query_scalar::<_, i32>("select count from rate_limits where bucket = $1")
                .bind(bucket)
                .fetch_one(&ctx.state.db)
                .await
                .expect("bucket")
        }
    };
    assert_eq!(
        count(format!("account_lookup:account:{}", carbon.uuid)).await,
        1
    );
    assert_eq!(count(format!("account_lookup:app:{}", app.app_id)).await, 1);

    // At 600 in the current minute, both routes answer 429 for that caller only.
    ctx.exec(&format!(
        "update rate_limits set count = 600 where bucket in ('account_lookup:account:{}', 'account_lookup:app:{}')",
        carbon.uuid, app.app_id
    ))
    .await;
    for req in [
        Req::get(&by_uuid).bearer(&tok),
        Req::get(&by_id).bearer(&tok),
        Req::get(&by_uuid).basic(&app.app_id, &secret),
        Req::get(&by_id).basic(&app.app_id, &secret),
    ] {
        let r = call(&ctx, req).await;
        assert_error(&r, 429, "rate_limited");
        assert!(r.headers.get("retry-after").is_some());
        assert!(
            r.json["error"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("account lookups") && m.contains("600 per minute")),
            "{}",
            r.json
        );
    }
    let r = call(
        &ctx,
        Req::get(&format!("/v1/accounts/{}", carbon.uuid)).bearer(&token(&ctx, &other).await),
    )
    .await;
    assert_status(&r, 200);
}

#[tokio::test]
async fn a_trusted_directory_app_lists_the_silicons_of_its_own_users() {
    let mut ctx = TestContext::new().await;
    let carbon = ctx.carbon().await;
    let (first, _) = ctx.silicon(&carbon.uuid).await;
    let (second, _) = ctx.silicon(&carbon.uuid).await;
    let stranger = ctx.carbon().await;
    let (other, _) = ctx.silicon(&stranger.uuid).await;
    let (directory, secret) = ctx.app("directory").await;
    let path = format!("/v1/accounts/{}/silicons", carbon.uuid);
    let list = |path: &str| Req::get(path).basic(&directory.app_id, &secret);

    // App credentials only, and only with the operator's grant.
    let r = call(&ctx, Req::get(&path)).await;
    assert_status(&r, 401);
    let r = call(&ctx, list(&path)).await;
    assert_error(&r, 403, "directory_app_only");
    std::sync::Arc::make_mut(&mut ctx.state.settings)
        .profile_directory_app_ids
        .push(directory.app_id.clone());

    // Only for accounts that are active users of the app.
    let r = call(&ctx, list(&path)).await;
    assert_error(&r, 404, "user_not_found");
    ctx.membership(
        &directory.app_id,
        &carbon.uuid,
        &[accounts_core::models::Scope::Profile],
    )
    .await;

    let r = call(&ctx, list(&path)).await;
    assert_status(&r, 200);
    assert_eq!(r.json["next_cursor"], Value::Null);
    let items = r.json["items"].as_array().expect("items");
    assert_eq!(items.len(), 2, "{}", r.json);
    for (item, silicon) in items.iter().zip([&first, &second]) {
        let lookup = call(&ctx, list(&format!("/v1/accounts/{}", silicon.uuid))).await;
        assert_eq!(
            item, &lookup.json,
            "an item is the app's lookup of that Silicon"
        );
        assert_eq!(item["display_name"], silicon.display_name);
        assert_eq!(
            item["custodian"],
            json!({"uuid": carbon.uuid, "id": carbon.handle})
        );
    }
    assert!(
        items.iter().all(|item| item["uuid"] != other.uuid),
        "another custodian's Silicon is not listed"
    );

    // Pages, oldest first.
    let r = call(&ctx, list(&format!("{path}?limit=1"))).await;
    assert_eq!(r.json["items"][0]["uuid"], first.uuid);
    let cursor = r.json["next_cursor"].as_str().expect("next_cursor");
    let r = call(&ctx, list(&format!("{path}?limit=1&cursor={cursor}"))).await;
    assert_eq!(r.json["items"][0]["uuid"], second.uuid);
    assert_eq!(r.json["next_cursor"], Value::Null);

    // A deleted Silicon leaves the list; an account that removed the app's access has none to list.
    sqlx::query("update accounts set status='deleted',handle=null where uuid=$1")
        .bind(&second.uuid)
        .execute(&ctx.state.db)
        .await
        .unwrap();
    let r = call(&ctx, list(&path)).await;
    assert_eq!(r.json["items"].as_array().map(Vec::len), Some(1));
    sqlx::query(
        "update memberships set status='access_removed',granted_scopes='{}' where app_id=$1",
    )
    .bind(&directory.app_id)
    .execute(&ctx.state.db)
    .await
    .unwrap();
    let r = call(&ctx, list(&path)).await;
    assert_error(&r, 404, "user_not_found");
}
