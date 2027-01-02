//! Support corrects a date of birth (`server correct-birth-date`).

use accounts_core::models::Scope;
use accounts_core::test_support::{Req, TestContext};
use accounts_server::correct_birth_date::correct;
use serde_json::Value;
use time::macros::date;

#[tokio::test]
async fn support_corrects_a_date_once_and_everybody_who_should_hears_of_it() {
    let ctx = TestContext::new().await;
    let carbon = ctx.carbon().await;
    sqlx::query("update accounts set dob=(now() - interval '12 years')::date where uuid=$1")
        .bind(&carbon.uuid)
        .execute(&ctx.state.db)
        .await
        .unwrap();
    for (prefix, scopes) in [
        ("sees", &[Scope::Profile, Scope::Dob][..]),
        ("blind", &[Scope::Profile]),
    ] {
        let (app, _) = ctx.app(prefix).await;
        ctx.set_app_webhook(
            &app.app_id,
            &format!("http://127.0.0.1:8593/{}/webhooks", app.app_id),
        )
        .await;
        ctx.membership(&app.app_id, &carbon.uuid, scopes).await;
    }
    let id = carbon.handle.clone().unwrap();
    // Made before the first refusal: a refused correction lets go of the account only when its connection is used again.
    let (silicon, _) = ctx.silicon(&carbon.uuid).await;
    let other = ctx.carbon().await;
    let mut conn = ctx.conn().await;
    let (_, after) = correct(&mut conn, &id, date!(1990 - 03 - 04))
        .await
        .unwrap();
    assert_eq!(after.dob, date!(1990 - 03 - 04));
    assert!(after.dob_given() && after.version == carbon.version + 1);

    let heard: Vec<(String, Value)> = sqlx::query_as(
        "select target_id, payload->'data'->'account'->'dob' from webhook_events where type='account.updated'",
    )
    .fetch_all(&ctx.state.db)
    .await
    .unwrap();
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert!(heard[0].0.starts_with("sees"));
    assert_eq!(heard[0].1, "1990-03-04");

    let token = ctx.first_party_tokens(&carbon).await.access_token;
    let r = ctx
        .call(
            accounts_server::build_router(ctx.state.clone()).with_state(()),
            Req::get("/v1/me/history").bearer(&token),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.json);
    assert!(
        r.json["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["title"] == "Date of birth corrected"),
        "{}",
        r.json
    );

    // Once, and only for a Carbon who has an account.
    let again = correct(&mut conn, &carbon.uuid, date!(1991 - 03 - 04)).await;
    assert_eq!(again.unwrap_err().code, "dob_already_corrected");
    let e = correct(&mut conn, &silicon.uuid, date!(1990 - 03 - 04)).await;
    assert_eq!(e.unwrap_err().code, "dob_immutable");
    let e = correct(&mut conn, "c:nobody-here", date!(1990 - 03 - 04)).await;
    assert_eq!(e.unwrap_err().code, "account_not_found");
    let e = correct(&mut conn, &other.uuid, other.dob).await;
    assert_eq!(e.unwrap_err().code, "dob_unchanged");
}
