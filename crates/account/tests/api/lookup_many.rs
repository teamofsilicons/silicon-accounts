//! `POST /v1/accounts/lookup`: many accounts in one call, each answered as the single call does.

use accounts_core::ids::{AccountId, new_account_uuid};
use accounts_core::models::{Account, AccountKind};
use accounts_core::repo::accounts;
use accounts_core::test_support::{Req, Resp, TestContext, queries_of, rand_suffix};
use serde_json::{Value, json};

use crate::common::*;

/// Who asks.
enum Asker {
    App(String, String),
    Account(String),
}

impl Asker {
    async fn app(ctx: &TestContext, prefix: &str) -> Asker {
        let (app, secret) = ctx.app(prefix).await;
        Asker::App(app.app_id, secret)
    }

    fn sign(&self, req: Req) -> Req {
        match self {
            Asker::App(id, secret) => req.basic(id, secret),
            Asker::Account(token) => req.bearer(token),
        }
    }

    async fn list(&self, ctx: &TestContext, entries: &[&str]) -> Resp {
        let body = json!({ "accounts": entries });
        call(ctx, self.sign(Req::post("/v1/accounts/lookup").json(body))).await
    }

    /// The single call for the same entry.
    async fn one(&self, ctx: &TestContext, entry: &str) -> Resp {
        let encoded: String = url_encode(entry);
        let path = if entry.contains(':') {
            format!("/v1/accounts/by-id/{encoded}")
        } else {
            format!("/v1/accounts/{encoded}")
        };
        call(ctx, self.sign(Req::get(&path))).await
    }
}

fn url_encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Gives the account a new id; returns the old one, which stays reserved for it.
async fn rename(ctx: &TestContext, account: &Account) -> String {
    let prefix = account.kind.prefix();
    let id = AccountId::new(account.kind, &format!("new-{}", rand_suffix())).expect("id");
    let mut conn = ctx.conn().await;
    accounts::change_id(&mut conn, &account.uuid, &id, &account.uuid)
        .await
        .expect("change id");
    let old = account.id().to_owned();
    assert!(old.starts_with(prefix));
    old
}

#[tokio::test]
async fn a_list_answers_every_entry_as_the_single_call_does() {
    let mut ctx = TestContext::new().await;
    let carbon = ctx.carbon().await;
    let (silicon, _) = ctx.silicon(&carbon.uuid).await;
    let pending = pending_silicon(&ctx).await;
    let renamed = ctx.carbon().await;
    let old_id = rename(&ctx, &renamed).await;
    let gone = ctx.carbon().await;
    let mut conn = ctx.conn().await;
    accounts::delete_account(&mut conn, &ctx.state.settings, &gone.uuid, &gone.uuid, true)
        .await
        .expect("delete");
    drop(conn);

    let app = Asker::app(&ctx, "list").await;
    let directory = Asker::app(&ctx, "directory").await;
    if let Asker::App(id, _) = &directory {
        std::sync::Arc::make_mut(&mut ctx.state.settings)
            .profile_directory_app_ids
            .push(id.clone());
    }
    let person = Asker::Account(token(&ctx, &silicon).await);

    let (unknown, long) = (new_account_uuid(), format!("c:{}", "x".repeat(500)));
    let (shouted, spaced) = (carbon.id().to_uppercase(), format!(" {} ", carbon.uuid));
    let entries = [
        silicon.uuid.as_str(),
        carbon.id(),
        carbon.uuid.as_str(),
        pending.uuid.as_str(),
        pending.id(),
        shouted.as_str(),
        spaced.as_str(),
        renamed.uuid.as_str(),
        // Not found: unknown, only somebody's until recently, deleted.
        unknown.as_str(),
        "c:nobody-has-this",
        old_id.as_str(),
        gone.uuid.as_str(),
        gone.id(),
        // Not a uuid and not an id.
        "no*pe",
        "c:ab",
        "c:admin",
        "x:scout",
        ":",
        long.as_str(),
        // Asked again.
        silicon.uuid.as_str(),
        "no*pe",
    ];
    for asker in [&app, &directory, &person] {
        let r = asker.list(&ctx, &entries).await;
        assert_status(&r, 200);
        let items = r.json["items"].as_array().expect("items");
        assert_eq!(items.len(), entries.len());
        for (item, entry) in items.iter().zip(entries) {
            let single = asker.one(&ctx, entry).await;
            let expected = if single.status == 200 {
                json!({"query": entry, "account": single.json})
            } else {
                json!({"query": entry, "error": single.json["error"]})
            };
            assert_eq!(item, &expected);
        }
        let codes: Vec<&str> = items
            .iter()
            .filter_map(|i| i["error"]["code"].as_str())
            .collect();
        let not_found = "account_not_found";
        assert_eq!(
            codes,
            [
                not_found,
                not_found,
                not_found,
                "account_deleted",
                not_found,
                "invalid_uuid",
                "invalid_id",
                "invalid_id",
                "invalid_id",
                "invalid_id",
                "invalid_id",
                "invalid_uuid",
            ]
        );
    }
    // What each may see is the single call's too: names for a directory and for a person only.
    let seen = |r: Resp| r.json["items"][0]["account"].clone();
    let public = seen(app.list(&ctx, &[&silicon.uuid]).await);
    assert!(public.get("display_name").is_none());
    assert_eq!(
        public["custodian"],
        json!({"uuid": carbon.uuid, "id": carbon.handle})
    );
    let named = seen(directory.list(&ctx, &[&silicon.uuid]).await);
    assert_eq!(named["display_name"], silicon.display_name);
    let full = seen(person.list(&ctx, &[&silicon.uuid]).await);
    assert_eq!(full["custodian"]["display_name"], carbon.display_name);
    // An empty entry has no single call; it is broken alone.
    let r = app.list(&ctx, &["", &carbon.uuid]).await;
    assert_eq!(r.json["items"][0]["error"]["code"], "invalid_uuid");
    assert_eq!(r.json["items"][1]["account"]["uuid"], carbon.uuid);
}

#[tokio::test]
async fn a_long_list_needs_no_more_queries_than_a_short_one() {
    let mut ctx = TestContext::new().await;
    let directory = Asker::app(&ctx, "directory").await;
    if let Asker::App(id, _) = &directory {
        std::sync::Arc::make_mut(&mut ctx.state.settings)
            .profile_directory_app_ids
            .push(id.clone());
    }
    // Everything that needs a query of its own: Silicons of different custodians, and ids that
    // were somebody's until recently.
    let mut entries: Vec<String> = Vec::new();
    for _ in 0..4 {
        let custodian = ctx.carbon().await;
        let (silicon, _) = ctx.silicon(&custodian.uuid).await;
        let renamed = ctx.carbon().await;
        entries.push(rename(&ctx, &renamed).await);
        entries.push(silicon.uuid.clone());
        entries.push(silicon.id().to_owned());
        entries.push(custodian.uuid);
    }
    let short: Vec<&str> = entries[..4].iter().map(String::as_str).collect();
    let long: Vec<&str> = entries
        .iter()
        .map(String::as_str)
        .cycle()
        .take(100)
        .collect();
    directory.list(&ctx, &short).await;
    let (few, r) = queries_of(directory.list(&ctx, &short)).await;
    assert_status(&r, 200);
    let (many, r) = queries_of(directory.list(&ctx, &long)).await;
    assert_status(&r, 200);
    assert_eq!(r.json["items"].as_array().map(Vec::len), Some(100));
    assert_eq!(few, many);
    // Signing in and counting, without a lookup.
    let (none, r) = queries_of(directory.list(&ctx, &["no*pe"])).await;
    assert_status(&r, 200);
    assert_eq!(
        many.len() - none.len(),
        4,
        "accounts, reservations, names, custodians: {many:?}"
    );
}

#[tokio::test]
async fn a_list_has_1_to_100_entries() {
    let ctx = TestContext::new().await;
    let app = Asker::app(&ctx, "list").await;
    let post = || Req::post("/v1/accounts/lookup");
    let too_many = vec!["c:nobody-has-this"; 101];
    for (body, status, code) in [
        (json!({"accounts": []}), 422, "validation_failed"),
        (json!({"accounts": too_many}), 422, "validation_failed"),
        (json!({"accounts": "c:saket"}), 422, "validation_failed"),
        (
            json!({"accounts": ["c:saket", 7]}),
            422,
            "validation_failed",
        ),
        (json!({}), 422, "validation_failed"),
    ] {
        let r = call(&ctx, app.sign(post().json(body))).await;
        assert_error(&r, status, code);
        let fields = r.json["error"]["details"]["fields"]
            .as_object()
            .expect("fields");
        assert!(
            fields.keys().all(|k| k.starts_with("accounts")),
            "{}",
            r.json
        );
    }
    let broken = raw(
        post(),
        Some("application/json"),
        b"{\"accounts\": [".to_vec(),
    );
    let r = call(&ctx, app.sign(broken)).await;
    assert_error(&r, 400, "invalid_json");
    // Nothing was looked up, so nothing is counted.
    let counted: i64 = sqlx::query_scalar("select count(*) from rate_limits")
        .fetch_one(&ctx.state.db)
        .await
        .expect("rate limits");
    assert_eq!(counted, 0);

    // The same callers as the single calls.
    let r = call(&ctx, post().json(json!({"accounts": ["c:saket"]}))).await;
    assert_error(&r, 401, "unauthenticated");
    let r = call(
        &ctx,
        post()
            .basic("list", "sa_app_wrong")
            .json(json!({"accounts": ["c:saket"]})),
    )
    .await;
    assert_error(&r, 401, "invalid_app_credentials");
}

#[tokio::test]
async fn every_entry_counts_as_one_lookup() {
    let ctx = TestContext::new().await;
    let carbon = ctx.carbon().await;
    let app = Asker::app(&ctx, "walker").await;
    let Asker::App(app_id, _) = &app else {
        unreachable!()
    };
    let bucket = format!("account_lookup:app:{app_id}");
    let count = || {
        scalar::<i32>(
            &ctx,
            "select count from rate_limits where bucket = $1",
            &bucket,
        )
    };
    let uuid = carbon.uuid.as_str();
    // Repeated and broken entries count too, in the same budget as the single calls.
    assert_status(&app.list(&ctx, &[uuid, uuid, "no*pe"]).await, 200);
    assert_eq!(count().await, 3);
    assert_status(&app.one(&ctx, uuid).await, 200);
    assert_eq!(count().await, 4);

    // Too few left: refused as a whole and nothing taken, so what is left can still be used.
    ctx.exec("update rate_limits set count = 598").await;
    let r = app.list(&ctx, &[uuid, uuid, uuid]).await;
    assert_error(&r, 429, "rate_limited");
    assert!(r.headers.get("retry-after").is_some());
    let message = r.json["error"]["message"].as_str().expect("message");
    assert!(
        message.contains("account lookups by this app") && message.contains("600 per minute"),
        "{message}"
    );
    assert!(r.json.get("items").is_none());
    assert_eq!(count().await, 598);
    assert_status(&app.list(&ctx, &[uuid, uuid]).await, 200);
    assert_eq!(count().await, 600);
    assert_error(&app.list(&ctx, &[uuid]).await, 429, "rate_limited");
    assert_error(&app.one(&ctx, uuid).await, 429, "rate_limited");

    // Only for this caller, and only for this minute.
    let person = Asker::Account(token(&ctx, &carbon).await);
    assert_status(&person.list(&ctx, &[uuid]).await, 200);
    ctx.exec("update rate_limits set window_started_at = now() - interval '61 seconds'")
        .await;
    assert_status(&app.list(&ctx, &[uuid; 100]).await, 200);
    assert_eq!(count().await, 100);
    assert_eq!(Value::Null, app.list(&ctx, &[uuid]).await.json["error"]);
}
