//! Who may change a date of birth and when it counts as given, also for the accounts an
//! organization makes (`accounts_core::birth_date`).

use accounts_core::events::types;
use accounts_core::models::{Account, Scope};
use accounts_core::repo::{accounts, organizations};
use accounts_core::test_support::{Req, Resp, TestContext, test_settings};
use accounts_core::timefmt::{format_date, today_utc};
use serde_json::{Value, json};

use crate::common::*;

/// As the version before this one left an account nobody gave a date for.
async fn never_gave(ctx: &TestContext, account: &Account) {
    ctx.never_gave_dob(&account.uuid).await;
}

async fn load(ctx: &TestContext, uuid: &str) -> Account {
    let mut conn = ctx.conn().await;
    accounts::require(&mut conn, uuid).await.expect("account")
}

/// A date that makes somebody `years` old.
fn aged(years: i32) -> String {
    format!("{}-01-01", today_utc().year() - years)
}

async fn patch(ctx: &TestContext, account: &Account, body: Value) -> Resp {
    let token = token(ctx, account).await;
    call(ctx, Req::patch("/v1/me").bearer(&token).json(body)).await
}

#[tokio::test]
async fn giving_the_date_for_the_first_time_is_free_and_heard_by_apps_that_may_see_it() {
    let ctx = TestContext::new().await;
    for (dob, same) in [(aged(15), false), (aged(40), false), (String::new(), true)] {
        let carbon = ctx.carbon().await;
        never_gave(&ctx, &carbon).await;
        let sees = member_app(&ctx, "sees", &carbon, &[Scope::Profile, Scope::Dob]).await;
        let blind = member_app(&ctx, "blind", &carbon, &[Scope::Profile]).await;
        let made_up = format_date(load(&ctx, &carbon.uuid).await.dob);
        let r = call(&ctx, Req::get("/v1/me").bearer(&token(&ctx, &carbon).await)).await;
        assert_eq!(r.json["dob"], made_up.as_str());
        assert_eq!(r.json["dob_given"], false);

        // A whole profile sent back as it was says nothing about the date.
        let r = patch(
            &ctx,
            &carbon,
            json!({"display_name": "New Name", "dob": &made_up}),
        )
        .await;
        assert_status(&r, 200);
        assert_eq!(r.json["dob_given"], false);

        // On its own it is an answer, also when it is the same.
        let dob = if same { made_up } else { dob };
        let r = patch(&ctx, &carbon, json!({"dob": &dob})).await;
        assert_status(&r, 200);
        assert_eq!(r.json["dob"], dob.as_str());
        assert_eq!(r.json["dob_given"], true);
        let heard = events(&ctx, &sees, types::ACCOUNT_UPDATED).await;
        let last = &heard.last().expect("event")["data"];
        assert_eq!(last["changed"], json!(["dob"]));
        assert_eq!(last["account"]["dob"], dob.as_str());
        assert_eq!(last["account"]["dob_given"], true);
        let heard = events(&ctx, &blind, types::ACCOUNT_UPDATED).await;
        assert_eq!(heard.len(), 1, "only the new name: {heard:?}");
        assert!(!heard[0].to_string().contains("dob"));
    }
}

#[tokio::test]
async fn under_21_nobody_makes_themselves_older() {
    let mut settings = test_settings();
    settings.support_email = Some("help@example.test".into());
    let ctx = TestContext::with_settings(settings).await;
    for years in [9, 16, 20] {
        let carbon = ctx.carbon().await;
        never_gave(&ctx, &carbon).await;
        assert_status(
            &patch(&ctx, &carbon, json!({"dob": aged(years)})).await,
            200,
        );
        for older in [aged(years + 1), aged(40)] {
            let r = patch(
                &ctx,
                &carbon,
                json!({"dob": older, "display_name": "Older"}),
            )
            .await;
            assert_error(&r, 403, "dob_locked");
            let details = &r.json["error"]["details"];
            assert_eq!(details["dob"], aged(years).as_str());
            assert_eq!(details["support_email"], "help@example.test");
        }
        let account = load(&ctx, &carbon.uuid).await;
        assert_eq!(format_date(account.dob), aged(years));
        assert_ne!(account.display_name, "Older", "all or nothing");
        // The same date again is no change, and being younger opens nothing.
        assert_status(
            &patch(&ctx, &carbon, json!({"dob": aged(years)})).await,
            200,
        );
        assert_status(
            &patch(&ctx, &carbon, json!({"dob": aged(years - 1)})).await,
            200,
        );
        assert_error(
            &patch(&ctx, &carbon, json!({"dob": aged(years)})).await,
            403,
            "dob_locked",
        );
    }
}

#[tokio::test]
async fn from_21_on_a_date_can_be_corrected_freely() {
    let ctx = TestContext::new().await;
    let carbon = ctx.carbon().await;
    for dob in ["1990-03-04", "1980-12-31", "1999-01-02"] {
        let r = patch(&ctx, &carbon, json!({"dob": dob})).await;
        assert_status(&r, 200);
        assert_eq!(r.json["dob"], dob);
    }
}

/// A date given before this version can be told from a made-up one, and is held to the same rule.
#[tokio::test]
async fn a_date_from_before_counts_by_what_it_is() {
    let ctx = TestContext::new().await;
    let carbon = ctx.carbon().await;
    ctx.set_dob(&carbon.uuid, Some(&aged(16))).await;
    ctx.forget_dob_facts(&carbon.uuid).await;
    assert_error(
        &patch(&ctx, &carbon, json!({"dob": aged(30)})).await,
        403,
        "dob_locked",
    );
}

#[tokio::test]
async fn a_silicon_is_never_asked_or_held_to_a_date() {
    let ctx = TestContext::new().await;
    let carbon = ctx.carbon().await;
    let (silicon, _) = ctx.silicon(&carbon.uuid).await;
    let r = call(
        &ctx,
        Req::get("/v1/me").bearer(&token(&ctx, &silicon).await),
    )
    .await;
    assert_eq!(r.json["dob_given"], true);
    // Its whole profile can go back as before, and its date stays the day it was made.
    let r = patch(
        &ctx,
        &silicon,
        json!({"display_name": "Helper", "dob": r.json["dob"]}),
    )
    .await;
    assert_status(&r, 200);
    let r = patch(&ctx, &silicon, json!({"dob": "1990-03-04"})).await;
    assert_error(&r, 422, "dob_immutable");
}

// ----------------------------------------------------------------------------- organizations

const SECRET: &str = "org-test-service-secret";

async fn org_context(min_age: Option<u8>) -> TestContext {
    let mut settings = test_settings();
    settings.min_age = min_age;
    let ctx = TestContext::with_settings(settings).await;
    sqlx::query("insert into apps(app_id,name,secret_hash,status,source) values('silicon-organizations','Organizations',$1,'active','fake')")
        .bind(ctx.state.keys.pepper.hash(SECRET)).execute(&ctx.state.db).await.expect("app");
    ctx.exec("insert into organization_projections(org_id,name) values('testorg','Test')")
        .await;
    ctx
}

async fn org_creates(ctx: &TestContext, body: Value) -> Account {
    let r = call(
        ctx,
        Req::post("/v1/internal/organizations/testorg/accounts")
            .basic(organizations::APP_ID, SECRET)
            .json(body),
    )
    .await;
    assert_status(&r, 201);
    assert!(
        !r.json["account"].to_string().contains("dob"),
        "the organization isn't told: {}",
        r.json
    );
    load(ctx, r.json["account"]["uuid"].as_str().expect("uuid")).await
}

#[tokio::test]
async fn a_silicon_an_organization_makes_has_a_known_date() {
    for min_age in [None, Some(13)] {
        let ctx = org_context(min_age).await;
        let silicon = org_creates(&ctx, json!({"kind": "silicon", "handle": "robot"})).await;
        assert!(silicon.dob_given() && !silicon.is_younger_than(21));
        assert_eq!(silicon.dob, today_utc());
        assert!(silicon.dob_given_at.is_none() && silicon.dob_made_up.is_none());
    }
}

#[tokio::test]
async fn a_work_account_takes_over_the_date_and_whether_it_was_given() {
    let ctx = org_context(None).await;
    for (i, given) in [true, false].into_iter().enumerate() {
        let carbon = ctx.carbon().await;
        if !given {
            never_gave(&ctx, &carbon).await;
            // The account is older than the work account will be.
            sqlx::query("update accounts set created_at=created_at - interval '3 years',dob=(dob - interval '3 years')::date where uuid=$1")
                .bind(&carbon.uuid).execute(&ctx.state.db).await.expect("age");
        }
        let personal = load(&ctx, &carbon.uuid).await;
        assert_eq!(personal.dob_given(), given);
        ctx.membership(organizations::APP_ID, &carbon.uuid, &[Scope::Profile])
            .await;
        let actor = ctx
            .tokens_for(&carbon, organizations::APP_ID, &[Scope::Profile])
            .await
            .access_token;
        for sent_back in [false, true] {
            let mut body = json!({"kind": "carbon", "handle": format!("founder{i}{sent_back}"), "actor_token": actor});
            if sent_back {
                body["dob"] = json!(format_date(personal.dob));
            }
            let work = org_creates(&ctx, body).await;
            assert_eq!(work.dob, personal.dob);
            assert_eq!(work.dob_given(), given, "sent back: {sent_back}");
        }
    }
}

async fn invite(ctx: &TestContext, email: &str) -> String {
    let r = call(
        ctx,
        Req::post("/v1/internal/organizations/testorg/invitations")
            .basic(organizations::APP_ID, SECRET)
            .json(json!({"invite_id": email, "handle": "ada", "email": email,
                "return_to": format!("{}/", ctx.state.settings.organizations_url)})),
    )
    .await;
    assert_status(&r, 201);
    format!(
        "/v1/work-invitations/{}",
        r.json["ticket"].as_str().expect("ticket")
    )
}

async fn verify(ctx: &TestContext, path: &str, email: &str, dob: Option<&str>) -> Resp {
    let sent = call(ctx, Req::post(&format!("{path}/email-code"))).await;
    assert_status(&sent, 200);
    let code = accounts_core::delivery::extract_code(&ctx.outbox(email).await[0].1).expect("code");
    let mut body =
        json!({"challenge_id": sent.json["challenge_id"], "code": code, "display_name": "Ada"});
    if let Some(dob) = dob {
        body["dob"] = json!(dob);
    }
    call(ctx, Req::post(&format!("{path}/verify")).json(body)).await
}

#[tokio::test]
async fn an_invitation_needs_the_date_and_gives_it_to_the_work_account() {
    let ctx = org_context(None).await;
    let email = "ada@example.test";
    let path = invite(&ctx, email).await;
    assert!(!verify(&ctx, &path, email, None).await.status.is_success());
    let r = verify(&ctx, &path, email, Some("1990-03-04")).await;
    assert_status(&r, 200);
    let work = org_creates(
        &ctx,
        json!({"kind": "carbon", "handle": "ada", "invitation_id": email, "invitation_proof": r.json["invitation_proof"]}),
    )
    .await;
    assert_eq!(format_date(work.dob), "1990-03-04");
    assert!(work.dob_given());
}

#[tokio::test]
async fn an_invitation_keeps_the_services_age() {
    let ctx = org_context(Some(13)).await;
    let email = "child@example.test";
    let path = invite(&ctx, email).await;
    let r = verify(&ctx, &path, email, Some(&aged(9))).await;
    assert_error(&r, 403, "too_young");
    assert!(r.json["error"]["details"]["retry_at"].is_string());
    assert!(ctx.outbox(email).await.is_empty());
    let kept: (Option<Value>, i64) = sqlx::query_as(
        "select profile,(select count(*) from otp_challenges) from organization_invitations",
    )
    .fetch_one(&ctx.state.db)
    .await
    .expect("invitation");
    assert_eq!(kept, (None, 0));
    let r = verify(&ctx, &path, email, Some("1990-03-04")).await;
    assert_error(&r, 403, "too_young");
}

/// Two first answers at the same moment: the second waits for the first and is held to it, also where the
/// first one is the very date that was made up.
#[tokio::test]
async fn a_second_answer_at_the_same_moment_is_held_to_the_first() {
    let ctx = TestContext::new().await;
    let carbon = ctx.carbon().await;
    never_gave(&ctx, &carbon).await;
    let made_up = format_date(load(&ctx, &carbon.uuid).await.dob);

    let mut first = ctx.state.db.begin().await.unwrap();
    accounts::update_profile(
        &mut first,
        &carbon.uuid,
        &accounts::ProfileUpdate {
            dob: Some(accounts_core::timefmt::parse_date(&made_up).unwrap()),
            ..Default::default()
        },
    )
    .await
    .expect("first");
    let (second, ()) = tokio::join!(patch(&ctx, &carbon, json!({"dob": aged(30)})), async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        first.commit().await.unwrap();
    });
    assert_error(&second, 403, "dob_locked");
    assert_eq!(format_date(load(&ctx, &carbon.uuid).await.dob), made_up);
}
