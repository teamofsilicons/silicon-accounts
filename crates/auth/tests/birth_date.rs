//! The date of birth in the hosted flow: sign-up asks for it, an app that requires `dob` has it
//! asked for where nobody gave one, `min_age` turns Carbons away before anything is shared, and
//! `ACCOUNTS_MIN_AGE` keeps nothing of who is too young for an account. Pages from before the
//! question (no `asks_dob`) go on working.

mod common;

use accounts_core::Settings;
use accounts_core::models::{Account, AccountStatus, Scope};
use accounts_core::repo::{accounts, tokens};
use accounts_core::test_support::{Req, Resp, TestContext};
use accounts_core::timefmt::{format_date, today_utc};
use common::*;
use serde_json::{Value, json};

/// The account as the version before this one left it: the date is made up and nothing says so.
async fn never_gave(ctx: &TestContext, account: &Account) -> Account {
    sqlx::query(
        "update accounts set dob = ((created_at at time zone 'UTC')::date - interval '18 years')::date, \
         dob_given_at = null, dob_made_up = null where uuid = $1",
    )
    .bind(&account.uuid)
    .execute(&ctx.state.db)
    .await
    .expect("made-up date");
    let account = load(ctx, &account.uuid).await;
    assert!(!account.dob_given());
    account
}

async fn load(ctx: &TestContext, uuid: &str) -> Account {
    let mut conn = ctx.conn().await;
    accounts::require(&mut conn, uuid).await.expect("account")
}

/// A date that makes somebody `years` old.
fn aged(years: i32) -> String {
    format!("{}-01-01", today_utc().year() - years)
}

async fn signed_in(ctx: &TestContext, account: &Account) -> Browser {
    let mut b = Browser::new(ctx);
    b.cookies
        .insert("sa_session".into(), ctx.browser_session(account).await);
    b
}

/// The signed-in Carbon opens an app's sign-in on pages that ask for a date (or don't).
async fn open(ctx: &TestContext, b: &mut Browser, app_id: &str, asks: bool) -> (String, Resp) {
    let extra = if asks {
        json!({"asks_dob": true})
    } else {
        json!({})
    };
    let id = id_of(&new_flow(ctx, b, app_id, extra).await);
    let r = b
        .post(ctx, &format!("/v1/flows/{id}/continue"), json!({}))
        .await;
    assert_eq!(r.status, 200, "{}", r.json);
    (id, r)
}

async fn memberships_with(ctx: &TestContext, app_id: &str) -> i64 {
    scalar_i64(
        ctx,
        "select count(*) from memberships where app_id = $1",
        app_id,
    )
    .await
}

async fn told(ctx: &TestContext, app_id: &str) -> Vec<(String, Value)> {
    sqlx::query_as(
        "select type, payload->'data' from webhook_events where target_id = $1 order by occurred_at",
    )
    .bind(app_id)
    .fetch_all(&ctx.state.db)
    .await
    .expect("events")
}

#[tokio::test]
async fn sign_up_asks_for_the_date_and_keeps_that_it_was_given() {
    let ctx = TestContext::new().await;
    let (app, _) = app_with(
        &ctx,
        "briefcase",
        json!({"methods": {"email": true, "phone": true}}),
    )
    .await;
    for by_phone in [false, true] {
        let mut b = Browser::new(&ctx);
        let id = id_of(&new_flow(&ctx, &mut b, &app.app_id, json!({"asks_dob": true})).await);
        let r = if by_phone {
            let r = b
                .post(
                    &ctx,
                    &format!("/v1/flows/{id}/phone"),
                    json!({"phone": "+14155550177"}),
                )
                .await;
            assert_eq!(r.status, 200, "{}", r.json);
            let code = last_code(&ctx, "+14155550177").await;
            b.post(
                &ctx,
                &format!("/v1/flows/{id}/verify"),
                json!({"code": code}),
            )
            .await
        } else {
            email_and_verify(&ctx, &mut b, &id, &random_email("new")).await
        };
        let signup = &r.json["flow"]["signup"];
        assert_eq!(r.json["flow"]["step"], "signup", "{}", r.json);
        assert!(
            signup.get("dob").is_some_and(Value::is_null),
            "nothing is filled in: {signup}"
        );
        let path = format!("/v1/flows/{id}/signup");
        let empty = b.post(&ctx, &path, json!({})).await;
        assert_eq!(empty.status, 422);
        assert!(
            empty.json["error"]["details"]["fields"]["dob"].is_string(),
            "{}",
            empty.json
        );
        for wrong in ["1990-02-30", "2999-01-01", "4 March 1990", ""] {
            let r = b.post(&ctx, &path, json!({"dob": wrong})).await;
            assert_eq!(r.status, 422, "{wrong}: {}", r.json);
        }
        let r = b.post(&ctx, &path, json!({"dob": "1990-03-04"})).await;
        assert_eq!(r.status, 200, "{}", r.json);
        let uuid = r.json["flow"]["signed_in_as"]["uuid"].as_str().unwrap();
        let account = load(&ctx, uuid).await;
        assert_eq!(format_date(account.dob), "1990-03-04");
        assert!(account.dob_given() && account.dob_given_at.is_some());
    }
}

#[tokio::test]
async fn the_made_up_date_counts_when_it_really_is_somebodys_birthday() {
    let ctx = TestContext::new().await;
    let (app, _) = ctx.app("briefcase").await;
    let mut b = Browser::new(&ctx);
    let id = id_of(&new_flow(&ctx, &mut b, &app.app_id, json!({"asks_dob": true})).await);
    email_and_verify(&ctx, &mut b, &id, &random_email("birthday")).await;
    let dob = format_date(accounts_core::birth_date::made_up(today_utc()));
    let r = b
        .post(
            &ctx,
            &format!("/v1/flows/{id}/signup"),
            json!({"dob": &dob}),
        )
        .await;
    let account = load(
        &ctx,
        r.json["flow"]["signed_in_as"]["uuid"].as_str().unwrap(),
    )
    .await;
    assert_eq!(format_date(account.dob), dob);
    assert!(account.dob_given());
}

#[tokio::test]
async fn pages_from_before_make_accounts_without_a_given_date() {
    let ctx = TestContext::new().await;
    let (app, _) = ctx.app("briefcase").await;
    let mut b = Browser::new(&ctx);
    let flow = email_signup(
        &ctx,
        &mut b,
        &app.app_id,
        &random_email("before"),
        json!({}),
    )
    .await;
    let account = load(&ctx, flow["signed_in_as"]["uuid"].as_str().unwrap()).await;
    assert!(!account.dob_given());
    assert_eq!(account.dob_made_up, Some(account.dob));
    // Nothing in the answers of an app that asks for no date says anything about one.
    assert!(flow.get("turned_away").is_none());
    assert!(!flow.to_string().contains("dob"), "{flow}");
}

#[tokio::test]
async fn finishing_an_import_asks_too() {
    let ctx = TestContext::new().await;
    let (app, _) = ctx.app("legacy").await;
    let email = random_email("imported");
    let uuid = unclaimed_import(&ctx, &[&email], &[]).await;
    let mut b = Browser::new(&ctx);
    let id = id_of(&new_flow(&ctx, &mut b, &app.app_id, json!({"asks_dob": true})).await);
    let r = email_and_verify(&ctx, &mut b, &id, &email).await;
    let signup = &r.json["flow"]["signup"];
    assert_eq!(signup["finishing_import"], true);
    assert!(
        signup["dob"].is_null(),
        "another company's date isn't shown: {signup}"
    );
    let path = format!("/v1/flows/{id}/signup");
    assert_eq!(b.post(&ctx, &path, json!({})).await.status, 422);
    let r = b.post(&ctx, &path, json!({"dob": "1988-07-09"})).await;
    assert_eq!(r.status, 200, "{}", r.json);
    let account = load(&ctx, &uuid).await;
    assert_eq!(format_date(account.dob), "1988-07-09");
    assert_eq!(account.status, AccountStatus::Active);

    // Pages from before keep the date the app imported.
    let email = random_email("imported");
    let uuid = unclaimed_import(&ctx, &[&email], &[]).await;
    let mut b = Browser::new(&ctx);
    email_signup(&ctx, &mut b, &app.app_id, &email, json!({})).await;
    let account = load(&ctx, &uuid).await;
    assert_eq!(format_date(account.dob), "1991-02-03");
    assert!(account.dob_given(), "an app that knew it sent it");
}

#[tokio::test]
async fn a_required_date_nobody_gave_is_asked_for_like_a_missing_email() {
    let ctx = TestContext::new().await;
    let (app, _) = app_with(&ctx, "ages", json!({"required_fields": ["dob"]})).await;
    let (other, _) = ctx.app("calendar").await;
    let (blind, _) = ctx.app("notes").await;
    let carbon = never_gave(&ctx, &ctx.carbon().await).await;
    for (a, scopes) in [
        (&other, &[Scope::Profile, Scope::Dob][..]),
        (&blind, &[Scope::Profile]),
    ] {
        ctx.set_app_webhook(
            &a.app_id,
            &format!("http://127.0.0.1:8593/{}/webhooks", a.app_id),
        )
        .await;
        ctx.membership(&a.app_id, &carbon.uuid, scopes).await;
    }
    let mut b = signed_in(&ctx, &carbon).await;
    let (id, r) = open(&ctx, &mut b, &app.app_id, true).await;
    assert_eq!(
        page_fields(&r.json["flow"]),
        [("dob".to_string(), "required".to_string(), true, true)]
    );
    assert!(r.json["flow"]["details"]["fields"][0]["value"].is_null());

    let blocked = continue_page(&ctx, &mut b, &id, &[]).await;
    assert_eq!(blocked.status, 409);
    assert_eq!(blocked.error_code(), Some("requirements_missing"));
    assert_eq!(
        blocked.json["error"]["details"]["missing"],
        json!(["dob"]),
        "{}",
        blocked.json
    );

    let add = format!("/v1/flows/{id}/details/add");
    for wrong in ["1990-02-30", "2999-01-01", "04/03/1990"] {
        let r = b.post(&ctx, &add, json!({"dob": wrong})).await;
        assert_eq!(r.status, 422, "{wrong}");
        assert!(r.json["error"]["details"]["fields"]["dob"].is_string());
    }
    let both = b
        .post(
            &ctx,
            &add,
            json!({"dob": "1990-03-04", "email": "a@example.test"}),
        )
        .await;
    assert_eq!(both.status, 422);
    let r = b.post(&ctx, &add, json!({"dob": "1990-03-04"})).await;
    assert_eq!(r.status, 200, "{}", r.json);
    assert_eq!(r.json["flow"]["step"], "details");
    let field = &r.json["flow"]["details"]["fields"][0];
    assert_eq!(field["missing"], false);
    assert_eq!(field["value"], "1990-03-04");

    // The apps that may see the date hear of it as of any change; the others don't.
    let heard = told(&ctx, &other.app_id).await;
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0].0, "account.updated");
    assert_eq!(heard[0].1["changed"], json!(["dob"]));
    assert_eq!(heard[0].1["account"]["dob"], "1990-03-04");
    assert_eq!(heard[0].1["account"]["dob_given"], true);
    assert!(told(&ctx, &blind.app_id).await.is_empty());

    // Sending it again changes nothing: the page doesn't ask any more.
    let again = b.post(&ctx, &add, json!({"dob": "1991-03-04"})).await;
    assert_eq!(
        again.json["flow"]["details"]["fields"][0]["value"],
        "1990-03-04"
    );
    let done = continue_page(&ctx, &mut b, &id, &[]).await;
    assert_eq!(done.json["flow"]["step"], "complete", "{}", done.json);
    assert!(load(&ctx, &carbon.uuid).await.dob_given());
}

#[tokio::test]
async fn somebody_who_shared_the_made_up_date_before_is_asked_once() {
    let ctx = TestContext::new().await;
    let (app, _) = app_with(&ctx, "ages", json!({"required_fields": ["dob"]})).await;
    let carbon = never_gave(&ctx, &ctx.carbon().await).await;
    let mut b = signed_in(&ctx, &carbon).await;
    // On the pages from before they went through, and the app got the made-up date.
    let (id, r) = open(&ctx, &mut b, &app.app_id, false).await;
    assert_eq!(r.json["flow"]["details"]["fields"][0]["missing"], false);
    let done = continue_page(&ctx, &mut b, &id, &[]).await;
    assert_eq!(done.json["flow"]["step"], "complete", "{}", done.json);
    // Coming back there shows no page, as before.
    let (_, r) = open(&ctx, &mut b, &app.app_id, false).await;
    assert_eq!(r.json["flow"]["step"], "complete");
    // Pages that can ask, ask once.
    let (id, r) = open(&ctx, &mut b, &app.app_id, true).await;
    assert_eq!(r.json["flow"]["step"], "details");
    assert_eq!(r.json["flow"]["details"]["fields"][0]["missing"], true);
    b.post(
        &ctx,
        &format!("/v1/flows/{id}/details/add"),
        json!({"dob": "1990-03-04"}),
    )
    .await;
    let done = continue_page(&ctx, &mut b, &id, &[]).await;
    assert_eq!(done.json["flow"]["step"], "complete");
    let (_, r) = open(&ctx, &mut b, &app.app_id, true).await;
    assert_eq!(r.json["flow"]["step"], "complete");
}

#[tokio::test]
async fn an_optional_date_is_never_asked_for() {
    let ctx = TestContext::new().await;
    let (app, _) = app_with(&ctx, "ages", json!({"optional_fields": ["dob"]})).await;
    let carbon = never_gave(&ctx, &ctx.carbon().await).await;
    let mut b = signed_in(&ctx, &carbon).await;
    let (id, r) = open(&ctx, &mut b, &app.app_id, true).await;
    assert_eq!(
        page_fields(&r.json["flow"]),
        [("dob".to_string(), "optional".to_string(), false, false)]
    );
    let done = continue_page(&ctx, &mut b, &id, &[]).await;
    assert_eq!(done.json["flow"]["step"], "complete", "{}", done.json);
}

fn eighteen() -> Value {
    json!({"required_fields": ["dob"], "min_age": 18})
}

#[tokio::test]
async fn who_is_too_young_is_turned_away_before_the_app_learns_anything() {
    let mut settings = Settings::for_tests();
    settings.support_email = Some("help@example.test".into());
    let ctx = TestContext::with_settings(settings).await;
    let (app, _) = app_with(&ctx, "beetle", eighteen()).await;
    ctx.set_app_webhook(&app.app_id, "http://127.0.0.1:8593/beetle/webhooks")
        .await;
    let carbon = never_gave(&ctx, &ctx.carbon().await).await;
    let mut b = signed_in(&ctx, &carbon).await;
    let (id, _) = open(&ctx, &mut b, &app.app_id, true).await;
    let dob = aged(16);
    let r = b
        .post(
            &ctx,
            &format!("/v1/flows/{id}/details/add"),
            json!({"dob": &dob}),
        )
        .await;
    let f = &r.json["flow"];
    assert_eq!(f["step"], "turned_away", "{f}");
    assert_eq!(
        f["turned_away"],
        json!({"by": "app", "min_age": 18, "retry_at": null, "support_email": "help@example.test"})
    );
    assert_eq!(
        f["signed_in_as"]["id"],
        json!(carbon.id()),
        "the page shows the id to send"
    );
    assert!(f["details"].is_null() && f["redirect_to"].is_null());

    // Their account keeps the date; the app hears nothing at all.
    let account = load(&ctx, &carbon.uuid).await;
    assert!(account.dob_given() && format_date(account.dob) == dob);
    assert_eq!(memberships_with(&ctx, &app.app_id).await, 0);
    assert!(told(&ctx, &app.app_id).await.is_empty());
    let codes = scalar_i64(
        &ctx,
        "select count(*) from authorization_codes where app_id = $1",
        &app.app_id,
    )
    .await;
    assert_eq!(codes, 0);
    let history: Vec<(Option<String>, String)> =
        sqlx::query_as("select app_id, outcome from signin_history where account_uuid = $1")
            .bind(&carbon.uuid)
            .fetch_all(&ctx.state.db)
            .await
            .unwrap();
    assert_eq!(history, [(Some(app.app_id.clone()), "failed".to_string())]);

    // The page can't be walked around.
    for (path, body) in [
        ("details/add", json!({"dob": aged(30)})),
        ("details/continue", json!({"share": []})),
        ("details/back", json!({})),
        ("review", json!({"approve": true})),
        ("signup", json!({"dob": aged(30)})),
    ] {
        let r = b.post(&ctx, &format!("/v1/flows/{id}/{path}"), body).await;
        assert_eq!(r.status, 409, "{path}: {}", r.json);
    }
    let r = b.get(&ctx, &format!("/v1/flows/{id}")).await;
    assert_eq!(r.json["flow"]["step"], "turned_away");

    // OK leads back to the app, which hears what it hears when somebody declines.
    let r = b
        .post(
            &ctx,
            &format!("/v1/flows/{id}/review"),
            json!({"approve": false}),
        )
        .await;
    assert_eq!(r.json["flow"]["step"], "complete", "{}", r.json);
    let to = r.json["flow"]["redirect_to"].as_str().unwrap().to_string();
    assert_eq!(query_param(&to, "error").as_deref(), Some("access_denied"));
    assert_eq!(query_param(&to, "state").as_deref(), Some(APP_STATE));
    let carbon = ctx.carbon().await;
    let mut other = signed_in(&ctx, &carbon).await;
    let (id, _) = open(&ctx, &mut other, &app.app_id, true).await;
    let declined = other
        .post(
            &ctx,
            &format!("/v1/flows/{id}/review"),
            json!({"approve": false}),
        )
        .await;
    assert_eq!(
        declined.json["flow"]["redirect_to"],
        to.as_str(),
        "nothing tells the two apart"
    );

    // Next time there is no question, only the page.
    let (_, r) = open(&ctx, &mut b, &app.app_id, true).await;
    assert_eq!(r.json["flow"]["step"], "turned_away");
}

#[tokio::test]
async fn who_is_old_enough_notices_nothing_of_the_age() {
    let ctx = TestContext::new().await;
    let (app, _) = app_with(&ctx, "beetle", eighteen()).await;
    let carbon = ctx.carbon().await;
    let mut b = signed_in(&ctx, &carbon).await;
    let (id, r) = open(&ctx, &mut b, &app.app_id, true).await;
    assert_eq!(r.json["flow"]["details"]["fields"][0]["missing"], false);
    assert!(r.json["flow"].get("turned_away").is_none());
    let done = continue_page(&ctx, &mut b, &id, &[]).await;
    assert_eq!(done.json["flow"]["step"], "complete", "{}", done.json);

    // The day somebody turns 18 they are let in; the day before they are not.
    let today = today_utc();
    for (day, step) in [
        (today, "details"),
        (today.next_day().unwrap(), "turned_away"),
    ] {
        let carbon = ctx.carbon().await;
        let dob = time::Date::from_calendar_date(
            day.year() - 18,
            day.month(),
            day.day().min(if day.month() == time::Month::February {
                28
            } else {
                31
            }),
        )
        .unwrap();
        sqlx::query("update accounts set dob = $2 where uuid = $1")
            .bind(&carbon.uuid)
            .bind(dob)
            .execute(&ctx.state.db)
            .await
            .unwrap();
        let mut b = signed_in(&ctx, &carbon).await;
        let (_, r) = open(&ctx, &mut b, &app.app_id, true).await;
        assert_eq!(r.json["flow"]["step"], step, "born {dob}");
    }
}

#[tokio::test]
async fn an_age_is_checked_on_pages_from_before_too() {
    let ctx = TestContext::new().await;
    let (app, _) = app_with(&ctx, "beetle", eighteen()).await;
    let carbon = never_gave(&ctx, &ctx.carbon().await).await;
    let mut b = signed_in(&ctx, &carbon).await;
    let (id, r) = open(&ctx, &mut b, &app.app_id, false).await;
    assert_eq!(r.json["flow"]["details"]["fields"][0]["missing"], true);
    let blocked = continue_page(&ctx, &mut b, &id, &[]).await;
    assert_eq!(blocked.error_code(), Some("requirements_missing"));
}

#[tokio::test]
async fn an_age_set_while_somebody_is_on_the_pages_counts() {
    let ctx = TestContext::new().await;
    let (app, _) = app_with(&ctx, "beetle", json!({"required_fields": ["dob"]})).await;
    let carbon = ctx.carbon().await;
    sqlx::query("update accounts set dob = $2::text::date where uuid = $1")
        .bind(&carbon.uuid)
        .bind(aged(16))
        .execute(&ctx.state.db)
        .await
        .unwrap();
    let mut b = signed_in(&ctx, &carbon).await;
    let (id, r) = open(&ctx, &mut b, &app.app_id, true).await;
    assert_eq!(r.json["flow"]["step"], "details");
    set_config(&ctx, &app.app_id, eighteen()).await;
    let r = continue_page(&ctx, &mut b, &id, &[]).await;
    assert_eq!(r.json["flow"]["step"], "turned_away", "{}", r.json);
    assert_eq!(memberships_with(&ctx, &app.app_id).await, 0);
}

#[tokio::test]
async fn a_new_carbon_who_is_too_young_keeps_the_account_and_is_turned_away() {
    let ctx = TestContext::new().await;
    let (app, _) = app_with(&ctx, "beetle", eighteen()).await;
    let mut b = Browser::new(&ctx);
    let id = id_of(&new_flow(&ctx, &mut b, &app.app_id, json!({"asks_dob": true})).await);
    email_and_verify(&ctx, &mut b, &id, &random_email("young")).await;
    let r = b
        .post(
            &ctx,
            &format!("/v1/flows/{id}/signup"),
            json!({"dob": aged(15)}),
        )
        .await;
    assert_eq!(r.json["flow"]["step"], "turned_away", "{}", r.json);
    assert_eq!(r.json["flow"]["turned_away"]["by"], "app");
    let uuid = r.json["flow"]["signed_in_as"]["uuid"].as_str().unwrap();
    assert!(load(&ctx, uuid).await.is_active());
    assert_eq!(memberships_with(&ctx, &app.app_id).await, 0);
}

#[tokio::test]
async fn silent_sign_in_says_what_it_says_for_other_details() {
    let ctx = TestContext::new().await;
    let (app, _) = app_with(&ctx, "ages", json!({"required_fields": ["dob"]})).await;
    let carbon = ctx.carbon().await;
    let mut b = signed_in(&ctx, &carbon).await;
    let (id, _) = open(&ctx, &mut b, &app.app_id, true).await;
    continue_page(&ctx, &mut b, &id, &[]).await;
    let silent = async |b: &mut Browser, asks: bool| {
        let f = new_flow(
            &ctx,
            b,
            &app.app_id,
            json!({"prompt": "none", "asks_dob": asks}),
        )
        .await;
        (
            f["step"].as_str().unwrap().to_string(),
            f["redirect_to"]
                .as_str()
                .and_then(|to| query_param(to, "error")),
        )
    };
    assert_eq!(silent(&mut b, true).await, ("complete".into(), None));
    let given = carbon.dob;
    never_gave(&ctx, &carbon).await;
    assert_eq!(
        silent(&mut b, true).await,
        ("failed".into(), Some("interaction_required".into()))
    );
    // Without an age, pages from before go on as they did.
    assert_eq!(silent(&mut b, false).await, ("complete".into(), None));
    set_config(&ctx, &app.app_id, eighteen()).await;
    assert_eq!(
        silent(&mut b, false).await,
        ("failed".into(), Some("interaction_required".into()))
    );
    sqlx::query("update accounts set dob = $2::text::date, dob_given_at = now() where uuid = $1")
        .bind(&carbon.uuid)
        .bind(aged(16))
        .execute(&ctx.state.db)
        .await
        .unwrap();
    assert_eq!(
        silent(&mut b, true).await,
        ("failed".into(), Some("access_denied".into()))
    );
    sqlx::query("update accounts set dob = $2 where uuid = $1")
        .bind(&carbon.uuid)
        .bind(given)
        .execute(&ctx.state.db)
        .await
        .unwrap();
    assert_eq!(silent(&mut b, true).await, ("complete".into(), None));
}

#[tokio::test]
async fn approving_a_terminal_sign_in_needs_the_date_and_the_age() {
    let ctx = TestContext::new().await;
    let mut config = eighteen();
    config["device_flow"] = json!(true);
    let (app, _) = app_with(&ctx, "beetle", config).await;
    let carbon = never_gave(&ctx, &ctx.carbon().await).await;
    let cookie = ctx.browser_session(&carbon).await;
    let approve = async || {
        let user_code = {
            let mut conn = ctx.conn().await;
            let device = tokens::create_device(&mut conn, &ctx.state.keys.pepper, None)
                .await
                .expect("device");
            sqlx::query("update device_authorizations set app_id = $2 where user_code = $1")
                .bind(&device.user_code)
                .bind(&app.app_id)
                .execute(&ctx.state.db)
                .await
                .unwrap();
            device.user_code
        };
        ctx.call(
            router(),
            Req::post(&format!("/v1/device/{user_code}/approve"))
                .session(&ctx.state.settings, &cookie),
        )
        .await
    };
    let r = approve().await;
    assert_eq!(r.status, 409, "{}", r.json);
    assert_eq!(r.error_code(), Some("requirements_missing"));
    assert_eq!(r.json["error"]["details"]["missing"], json!(["dob"]));
    assert!(
        r.json["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("silicon-accounts profile set --dob"),
        "{}",
        r.json
    );
    let set = async |dob: String| {
        sqlx::query(
            "update accounts set dob = $2::text::date, dob_given_at = now() where uuid = $1",
        )
        .bind(&carbon.uuid)
        .bind(dob)
        .execute(&ctx.state.db)
        .await
        .unwrap();
    };
    set(aged(16)).await;
    let r = approve().await;
    assert_eq!(r.status, 403);
    assert_eq!(r.error_code(), Some("too_young"));
    assert_eq!(r.json["error"]["details"]["min_age"], 18);
    set(aged(20)).await;
    assert_eq!(approve().await.status, 204);
}

// ----------------------------------------------------------------------------- ACCOUNTS_MIN_AGE

async fn with_service_age(years: u8) -> TestContext {
    let mut settings = Settings::for_tests();
    settings.min_age = Some(years);
    settings.support_email = Some("help@example.test".into());
    TestContext::with_settings(settings).await
}

#[tokio::test]
async fn below_the_services_age_nothing_of_the_sign_up_stays() {
    let ctx = with_service_age(13).await;
    let (app, _) = ctx.app("briefcase").await;
    let email = random_email("child");
    let mut b = Browser::new(&ctx);
    let id = id_of(&new_flow(&ctx, &mut b, &app.app_id, json!({"asks_dob": true})).await);
    email_and_verify(&ctx, &mut b, &id, &email).await;
    let before = scalar_i64(&ctx, "select count(*) from accounts where $1 <> ''", "x").await;
    let r = b
        .post(
            &ctx,
            &format!("/v1/flows/{id}/signup"),
            json!({"display_name": "Somebody Small", "dob": aged(9)}),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.json);
    let f = &r.json["flow"];
    assert_eq!(f["step"], "turned_away", "{f}");
    assert_eq!(f["turned_away"]["by"], "service");
    assert_eq!(f["turned_away"]["min_age"], 13);
    assert!(f["turned_away"]["support_email"].is_null());
    let retry_at =
        accounts_core::timefmt::parse_rfc3339(f["turned_away"]["retry_at"].as_str().unwrap())
            .unwrap();
    let wait = retry_at - time::OffsetDateTime::now_utc();
    assert!(wait > time::Duration::hours(23) && wait <= time::Duration::hours(24));
    assert!(f["signed_in_as"].is_null() && f["signup"].is_null());
    assert!(b.cookie("sa_signup").is_none() && b.cookie("sa_session").is_none());

    // No account, no session, no photo, no code, no message. Only the keyed hash, which ends.
    let after = scalar_i64(&ctx, "select count(*) from accounts where $1 <> ''", "x").await;
    assert_eq!(before, after);
    let traces: Vec<(String, i64)> = sqlx::query_as(
        "select 'signup_sessions', count(*) from signup_sessions \
         union all select 'otp_challenges', count(*) from otp_challenges \
         union all select 'outbound_messages', count(*) from outbound_messages \
         union all select 'flows', count(*) from signin_flows f where to_jsonb(f)::text ilike '%' || $1 || '%' or to_jsonb(f)::text ilike '%Somebody Small%' \
         union all select 'audit', count(*) from audit_log a where to_jsonb(a)::text ilike '%' || $1 || '%'",
    )
    .bind(&email)
    .fetch_all(&ctx.state.db)
    .await
    .unwrap();
    assert!(traces.iter().all(|(_, n)| *n == 0), "{traces:?}");
    let hashes = scalar_i64(
        &ctx,
        "select count(*) from signup_refusals where $1 <> ''",
        "x",
    )
    .await;
    assert_eq!(hashes, 1);

    // OK goes back to the app.
    let r = b
        .post(
            &ctx,
            &format!("/v1/flows/{id}/review"),
            json!({"approve": false}),
        )
        .await;
    let to = r.json["flow"]["redirect_to"].as_str().unwrap();
    assert_eq!(query_param(to, "error").as_deref(), Some("access_denied"));

    // The same email gets no second question, in any browser; another one in this browser does.
    for mut browser in [b.clone(), Browser::new(&ctx)] {
        let id = id_of(&new_flow(&ctx, &mut browser, &app.app_id, json!({"asks_dob": true})).await);
        let r = email_and_verify(&ctx, &mut browser, &id, &email).await;
        assert_eq!(r.json["flow"]["step"], "turned_away", "{}", r.json);
        assert_eq!(
            r.json["flow"]["turned_away"]["retry_at"],
            accounts_core::timefmt::format_rfc3339_ms(retry_at),
            "trying again doesn't make it longer"
        );
        assert!(browser.cookie("sa_signup").is_none());
    }
    let id = id_of(&new_flow(&ctx, &mut b, &app.app_id, json!({"asks_dob": true})).await);
    let r = email_and_verify(&ctx, &mut b, &id, &random_email("parent")).await;
    assert_eq!(r.json["flow"]["step"], "signup");

    // A day later the question is back, and who is old enough gets an account.
    ctx.exec("update signup_refusals set until = now() - interval '1 second'")
        .await;
    let mut b = Browser::new(&ctx);
    let id = id_of(&new_flow(&ctx, &mut b, &app.app_id, json!({"asks_dob": true})).await);
    let r = email_and_verify(&ctx, &mut b, &id, &email).await;
    assert_eq!(r.json["flow"]["step"], "signup");
    let r = b
        .post(
            &ctx,
            &format!("/v1/flows/{id}/signup"),
            json!({"dob": aged(13)}),
        )
        .await;
    assert_eq!(r.json["flow"]["step"], "details", "{}", r.json);
}

#[tokio::test]
async fn the_services_age_counts_on_every_page_but_not_for_who_has_an_account() {
    let ctx = with_service_age(13).await;
    let (app, _) = ctx.app("briefcase").await;
    // Pages from before can't ask, so no account is made without a date.
    let mut b = Browser::new(&ctx);
    let id = id_of(&new_flow(&ctx, &mut b, &app.app_id, json!({})).await);
    email_and_verify(&ctx, &mut b, &id, &random_email("old-page")).await;
    let r = b
        .post(&ctx, &format!("/v1/flows/{id}/signup"), json!({}))
        .await;
    assert_eq!(r.status, 422, "{}", r.json);
    assert!(r.json["error"]["details"]["fields"]["dob"].is_string());

    // Somebody who has an account signs in, whatever their date says, or if it says nothing.
    for dob in [Some(aged(9)), None] {
        let carbon = ctx.carbon().await;
        match dob {
            Some(dob) => {
                sqlx::query("update accounts set dob = $2::text::date where uuid = $1")
                    .bind(&carbon.uuid)
                    .bind(dob)
                    .execute(&ctx.state.db)
                    .await
                    .unwrap();
            }
            None => {
                never_gave(&ctx, &carbon).await;
            }
        }
        let mut b = signed_in(&ctx, &carbon).await;
        let (id, r) = open(&ctx, &mut b, &app.app_id, true).await;
        assert_eq!(r.json["flow"]["step"], "details", "{}", r.json);
        let done = continue_page(&ctx, &mut b, &id, &[]).await;
        assert_eq!(done.json["flow"]["step"], "complete");
    }

    // An imported account isn't finished, and stays as its app left it.
    let email = random_email("imported");
    let uuid = unclaimed_import(&ctx, &[&email], &[]).await;
    let mut b = Browser::new(&ctx);
    let id = id_of(&new_flow(&ctx, &mut b, &app.app_id, json!({"asks_dob": true})).await);
    email_and_verify(&ctx, &mut b, &id, &email).await;
    let r = b
        .post(
            &ctx,
            &format!("/v1/flows/{id}/signup"),
            json!({"dob": aged(9)}),
        )
        .await;
    assert_eq!(r.json["flow"]["step"], "turned_away", "{}", r.json);
    let account = load(&ctx, &uuid).await;
    assert_eq!(account.status, AccountStatus::Unclaimed);
    assert_eq!(format_date(account.dob), "1991-02-03");
}

#[tokio::test]
async fn without_the_services_age_nobody_is_refused_an_account() {
    let ctx = TestContext::new().await;
    let (app, _) = ctx.app("briefcase").await;
    let mut b = Browser::new(&ctx);
    let id = id_of(&new_flow(&ctx, &mut b, &app.app_id, json!({"asks_dob": true})).await);
    email_and_verify(&ctx, &mut b, &id, &random_email("young")).await;
    let r = b
        .post(
            &ctx,
            &format!("/v1/flows/{id}/signup"),
            json!({"dob": aged(5)}),
        )
        .await;
    assert_eq!(r.json["flow"]["step"], "details", "{}", r.json);
}

/// The sweep forgets refusals that ended, and marks a made-up date that the version before copied to
/// a linked account while both versions ran.
#[tokio::test]
async fn the_sweep_cleans_up_after_both() {
    let ctx = TestContext::new().await;
    ctx.exec("insert into signup_refusals(key_hash,until) values('old'::bytea,now() - interval '1 second'),('new'::bytea,now() + interval '1 hour')").await;
    let personal = never_gave(&ctx, &ctx.carbon().await).await;
    let work = ctx.carbon().await;
    let given = ctx.carbon().await;
    sqlx::query("update accounts set created_at = created_at - interval '2 years', dob = (dob - interval '2 years')::date where uuid = $1")
        .bind(&personal.uuid).execute(&ctx.state.db).await.unwrap();
    let personal = load(&ctx, &personal.uuid).await;
    assert!(!personal.dob_given());
    sqlx::query("update accounts set dob = $2, dob_given_at = null where uuid = $1")
        .bind(&work.uuid)
        .bind(personal.dob)
        .execute(&ctx.state.db)
        .await
        .unwrap();
    ctx.exec("insert into organization_projections(org_id,name) values('testorg','Test')")
        .await;
    for (account, name) in [(&work, "work"), (&given, "given")] {
        sqlx::query("update accounts set org_id = 'testorg', handle = $2 where uuid = $1")
            .bind(&account.uuid)
            .bind(format!("c:{name}.testorg"))
            .execute(&ctx.state.db)
            .await
            .unwrap();
        let mut conn = ctx.conn().await;
        accounts_core::repo::organizations::link(&mut conn, &personal.uuid, &account.uuid)
            .await
            .unwrap();
    }
    assert!(
        load(&ctx, &work.uuid).await.dob_given(),
        "only the copy shows it"
    );
    accounts_auth::sweep::run_once(&ctx.state.db).await.unwrap();
    assert!(!load(&ctx, &work.uuid).await.dob_given());
    assert!(load(&ctx, &given.uuid).await.dob_given());
    assert!(!load(&ctx, &personal.uuid).await.dob_given());
    let left = scalar_i64(
        &ctx,
        "select count(*) from signup_refusals where $1 <> ''",
        "x",
    )
    .await;
    assert_eq!(left, 1);
}
