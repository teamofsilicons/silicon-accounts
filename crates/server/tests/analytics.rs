//! `GET /v1/internal/analytics` against a real database: who may read it, what it counts, and that it
//! names nobody.
use accounts_core::models::Scope;
use accounts_core::test_support::{Req, Resp, TestContext, call};
use accounts_server::routes::analytics::APP_ID;
use serde_json::{Value, json};

const PATH: &str = "/v1/internal/analytics";

async fn send(ctx: &TestContext, req: Req) -> Resp {
    call(accounts_server::build_router(ctx.state.clone()), req).await
}

async fn observatory(ctx: &TestContext) -> String {
    let secret = "observatory-test-secret".to_string();
    sqlx::query("insert into apps (app_id, name, secret_hash, status, source) values ($1, 'Observatory', $2, 'active', 'fake')")
        .bind(APP_ID)
        .bind(ctx.state.keys.pepper.hash(&secret))
        .execute(&ctx.state.db)
        .await
        .unwrap();
    secret
}

fn entry<'a>(list: &'a Value, key: &str, id: &str) -> &'a Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|e| e[key] == id)
        .unwrap_or_else(|| panic!("{id} is not in {list}"))
}

fn sum(bars: &Value) -> i64 {
    bars.as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_i64().unwrap())
        .sum()
}

#[tokio::test]
async fn only_observatory_reads_it() {
    let ctx = TestContext::new().await;
    let secret = observatory(&ctx).await;
    let (other, other_secret) = ctx.app("other").await;
    let carbon = ctx.carbon().await;
    let session = ctx.browser_session(&carbon).await;

    assert_eq!(send(&ctx, Req::get(PATH)).await.status, 401);
    let r = send(&ctx, Req::get(PATH).session(&ctx.state.settings, &session)).await;
    assert_eq!(r.status, 401);
    let r = send(&ctx, Req::get(PATH).basic(APP_ID, "wrong")).await;
    assert_eq!(r.status, 401);
    let r = send(&ctx, Req::get(PATH).basic(&other.app_id, &other_secret)).await;
    assert_eq!(r.status, 403);
    assert_eq!(r.error_code(), Some("observatory_required"));

    // No page may read it either, whatever it sends.
    let r = send(
        &ctx,
        Req::get(PATH)
            .basic(APP_ID, &secret)
            .header("origin", "https://elsewhere.example"),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.json);
    assert!(r.headers.get("access-control-allow-origin").is_none());
    assert_eq!(r.headers["cache-control"], "no-store");
}

#[tokio::test]
async fn the_window_is_whole_bars_of_five_minutes() {
    let ctx = TestContext::new().await;
    let secret = observatory(&ctx).await;
    let get = |query: &str| Req::get(&format!("{PATH}{query}")).basic(APP_ID, &secret);

    for (query, buckets) in [("", 864), ("?hours=1", 12), ("?hours=168", 2016)] {
        let r = send(&ctx, get(query)).await;
        assert_eq!(r.status, 200, "{query}: {}", r.json);
        assert_eq!(r.json["window"]["buckets"], buckets, "{query}");
        assert_eq!(r.json["window"]["bucket_seconds"], 300);
        for (name, bars) in r.json["histogram"].as_object().unwrap() {
            assert_eq!(bars.as_array().unwrap().len(), buckets, "{query} {name}");
        }
        // Midnight, or five past, or ten past: never in the middle of a bar.
        let to = r.json["window"]["to"].as_str().unwrap();
        assert!(to[14..16].parse::<u32>().unwrap() % 5 == 0, "{to}");
        assert!(to[17..].starts_with("00"), "{to}");
    }
    for query in ["?hours=0", "?hours=169", "?hours=-3"] {
        let r = send(&ctx, get(query)).await;
        assert_eq!(r.status, 422, "{query}");
        assert_eq!(r.error_code(), Some("invalid_window"), "{query}");
    }
}

#[tokio::test]
async fn it_counts_what_happened_and_names_nobody() {
    let ctx = TestContext::new().await;
    let secret = observatory(&ctx).await;
    let (app, _) = ctx.app("notes").await;
    let (quiet, _) = ctx.app("quiet").await;
    let carbon = ctx.carbon().await;
    let (silicon, _) = ctx.silicon(&carbon.uuid).await;
    ctx.membership(&app.app_id, &carbon.uuid, &[Scope::Profile])
        .await;
    ctx.tokens_for(&carbon, &app.app_id, &[Scope::Profile])
        .await;
    ctx.tokens_for(&silicon, &app.app_id, &[Scope::Profile])
        .await;

    // Everything so far happened in the bar that isn't complete yet, so it is in no bar.
    let read = || Req::get(&format!("{PATH}?hours=2")).basic(APP_ID, &secret);
    let r = send(&ctx, read()).await;
    assert_eq!(r.status, 200, "{}", r.json);
    assert_eq!(r.json["totals"]["tokens_issued"], 0);

    for sql in [
        "update refresh_tokens set created_at = now() - interval '20 minutes'",
        "update accounts set created_at = now() - interval '20 minutes'",
    ] {
        ctx.exec(sql).await;
    }
    let mut conn = ctx.conn().await;
    // Two sign-ins, one failure, and one from long before the window.
    sqlx::query(
        "insert into signin_history (account_uuid, app_id, method, outcome, ip, user_agent, at) values \
         ($1, $2, 'email', 'success', '203.0.113.7', 'Agent X', now() - interval '20 minutes'), \
         ($1, $2, 'google', 'new_account', null, null, now() - interval '30 minutes'), \
         ($1, $2, 'email', 'failed', null, null, now() - interval '30 minutes'), \
         ($1, null, 'email', 'failed', null, null, now() - interval '30 minutes'), \
         ($1, $2, 'email', 'success', null, null, now() - interval '3 hours')",
    )
    .bind(&carbon.uuid)
    .bind(&app.app_id)
    .execute(&mut *conn)
    .await
    .unwrap();
    // One proof for two apps, renewed once: two proofs for each pair, and its refresh tokens are none.
    sqlx::query(
        "with f as (insert into proof_families (id, kind, issuing_app, audiences, access_ttl_seconds, expires_at) \
           values (gen_random_uuid(), 'app_verification', $1, array[$2, $3], 300, now() + interval '1 day') returning id) \
         insert into proof_tokens (token_hash, family_id, kind, created_at, expires_at) \
         select sha256(k::bytea), f.id, case when k like 'a%' then 'access' else 'refresh' end, \
           now() - interval '15 minutes', now() from f, unnest(array['a1', 'r1', 'a2', 'r2']) k",
    )
    .bind(&app.app_id)
    .bind(&quiet.app_id)
    .bind(APP_ID)
    .execute(&mut *conn)
    .await
    .unwrap();
    sqlx::query(
        "with e as (insert into webhook_events (event_id, type, target_kind, target_id, payload) \
           values (gen_random_uuid(), 'membership.created', 'app', $1, '{}') returning event_id) \
         insert into webhook_deliveries (id, event_id, target_kind, target_id, url, status, created_at, delivered_at) \
         select gen_random_uuid(), event_id, 'app', $1, 'https://hooks.example/secret-path', s, now() - interval '20 minutes', \
           case s when 'delivered' then now() - interval '20 minutes' + interval '250 milliseconds' end \
         from e, unnest(array['delivered', 'failed', 'pending']) s",
    )
    .bind(&app.app_id)
    .execute(&mut *conn)
    .await
    .unwrap();
    drop(conn);

    let r = send(&ctx, read()).await;
    assert_eq!(r.status, 200, "{}", r.json);
    let a = &r.json;
    assert_eq!(a["accounts"]["carbons"]["active"], 1);
    assert_eq!(a["accounts"]["silicons"]["active"], 1);
    assert_eq!(a["accounts"]["carbons"]["used_last_hour"], 1);
    assert_eq!(a["accounts"]["silicons"]["used_last_hour"], 1);
    assert_eq!(a["accounts"]["silicons"]["created_last_day"], 1);

    let notes = entry(&a["apps"], "app_id", &app.app_id);
    assert_eq!(notes["users"], 1);
    assert_eq!(notes["signed_in_accounts"], 2);
    assert_eq!(notes["signins"], 2);
    assert_eq!(notes["signins_failed"], 1);
    assert_eq!(notes["tokens_issued"], 2);
    assert_eq!(notes["proofs_issued"], 2);
    // The app's bars: two tokens and two proofs. Sign-ins end in a token, so they are not added.
    assert_eq!(sum(&notes["histogram"]), 4);
    let still = entry(&a["apps"], "app_id", &quiet.app_id);
    assert_eq!(sum(&still["histogram"]), 0);

    // The totals also count the failure that belongs to no app, and each series adds up to its total.
    assert_eq!(a["totals"]["signins"], 2);
    assert_eq!(a["totals"]["signins_failed"], 2);
    assert_eq!(a["totals"]["proofs_issued"], 2);
    assert_eq!(a["totals"]["carbons_created"], 1);
    assert_eq!(a["totals"]["webhooks_created"], 3);
    assert_eq!(a["totals"]["webhooks_failed"], 1);
    for (name, bars) in a["histogram"].as_object().unwrap() {
        assert_eq!(json!(sum(bars)), a["totals"][name], "{name}");
    }
    assert_eq!(a["signins"].as_array().unwrap().len(), 3);

    assert_eq!(a["cross_app"].as_array().unwrap().len(), 2);
    for pair in a["cross_app"].as_array().unwrap() {
        assert_eq!(pair["from"], app.app_id.as_str());
        assert_eq!(pair["proofs"], 2);
    }
    assert_eq!(a["deliveries"]["webhooks"]["delivered"], 1);
    assert_eq!(a["deliveries"]["webhooks"]["median_ms"], 250);
    assert_eq!(a["deliveries"]["webhooks"]["waiting"], 1);

    // Counts, app ids and interface ids. Nothing that says who.
    let text = a.to_string();
    let handle = carbon.handle.clone().unwrap();
    for private in [
        carbon.uuid.as_str(),
        silicon.uuid.as_str(),
        handle.as_str(),
        "203.0.113.7",
        "Agent X",
        "hooks.example",
    ] {
        assert!(!text.contains(private), "{private} is in the answer");
    }
}

#[tokio::test]
async fn reading_it_too_often_is_limited_and_writes_no_history() {
    let ctx = TestContext::new().await;
    let secret = observatory(&ctx).await;
    let read = || Req::get(&format!("{PATH}?hours=1")).basic(APP_ID, &secret);
    let kept = async || -> Vec<String> {
        sqlx::query_scalar(
            "select 'audit ' || action from audit_log union all select 'sign-in' from signin_history",
        )
        .fetch_all(&ctx.state.db)
        .await
        .unwrap()
    };
    let before = kept().await;
    for i in 0..30 {
        assert_eq!(send(&ctx, read()).await.status, 200, "{i}");
    }
    let r = send(&ctx, read()).await;
    assert_eq!(r.status, 429);
    assert_eq!(r.error_code(), Some("rate_limited"));
    assert_eq!(kept().await, before);
}
