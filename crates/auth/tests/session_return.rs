//! `GET /v1/session/return`: the one navigation through this service that ends a sign-in, a
//! profile switch or a sign-out, sets the live cookies again and goes on.
mod common;

use accounts_core::http::cookies::{FLOW_COOKIE, SESSION_COOKIE, cookie_name};
use accounts_core::test_support::{Req, Resp, TestContext};
use common::*;
use serde_json::json;

fn location(r: &Resp) -> &str {
    assert_eq!(r.status, 302, "{}", r.json);
    assert_eq!(r.headers["cache-control"], "no-store");
    r.headers["location"].to_str().expect("location")
}

fn set_cookies(r: &Resp) -> Vec<&str> {
    r.headers
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect()
}

#[tokio::test]
async fn a_finished_sign_in_goes_to_its_own_redirect_with_its_cookies() {
    let ctx = TestContext::new().await;
    let (app, _) = app_with(&ctx, "return", json!({})).await;
    let mut b = Browser::new(&ctx);
    let started = email_signup(
        &ctx,
        &mut b,
        &app.app_id,
        &random_email("return"),
        json!({}),
    )
    .await;
    let id = id_of(&started);
    // Not finished yet (the review page): back to the sign-in's own page.
    assert_ne!(started["step"], "complete", "{started}");
    let r = b.get(&ctx, &format!("/v1/session/return?flow={id}")).await;
    let page = ctx.state.settings.page(&format!("/authorize/flow/{id}"));
    assert_eq!(location(&r), page);

    let done = finish_pages(&ctx, &mut b, &id, &[]).await.json["flow"].clone();
    assert_eq!(done["step"], "complete", "{done}");
    let redirect = done["redirect_to"]
        .as_str()
        .expect("redirect_to")
        .to_owned();

    let session = cookie_name(&ctx.state.settings, SESSION_COOKIE);
    let token = b.cookie(&session).expect("signed in").to_owned();
    // Whatever else is asked, a flow goes only to the address it stored.
    let r = b
        .get(
            &ctx,
            &format!("/v1/session/return?flow={id}&to=https://evil.example"),
        )
        .await;
    assert_eq!(location(&r), redirect);
    let cookies = set_cookies(&r);
    assert!(
        cookies.iter().any(
            |c| c.starts_with(&format!("{session}={token};")) && c.contains("Max-Age=77760000")
        )
    );
    assert!(
        cookies.iter().any(|c| c.starts_with("sa_profile_")),
        "the saved profile too: {cookies:?}"
    );

    // Another browser, signed in or not, never learns the redirect (it holds the app's code).
    let mut other = b.clone();
    other
        .cookies
        .remove(&cookie_name(&ctx.state.settings, FLOW_COOKIE));
    for browser in [&mut other, &mut Browser::new(&ctx)] {
        let r = browser
            .get(&ctx, &format!("/v1/session/return?flow={id}"))
            .await;
        assert_eq!(location(&r), page);
    }
}

#[tokio::test]
async fn it_goes_only_to_paths_of_the_account_site() {
    let ctx = TestContext::new().await;
    let site = ctx.state.settings.public_url.clone();
    for (query, path) in [
        ("?to=/", "/"),
        ("?to=/privacy", "/privacy"),
        ("?to=%2Fsign-in%3Fx%3D1%26y%3D2", "/sign-in?x=1&y=2"),
        // Anything that isn't one: home.
        ("", "/"),
        ("?to=", "/"),
        ("?to=https://evil.example", "/"),
        ("?to=//evil.example", "/"),
        ("?to=/%5Cevil.example", "/"),
        ("?to=%5C%5Cevil.example", "/"),
        ("?to=.evil.example", "/"),
        ("?to=@evil.example", "/"),
        ("?to=:80@evil.example", "/"),
        ("?to=/%0d%0aSet-Cookie:x=1", "/"),
        ("?to=/%09/evil.example", "/"),
        ("?to=javascript:alert(1)", "/"),
        ("?flow=nope", "/"),
        ("?flow=../../evil", "/"),
        ("?to=/a&to=/b", "/"),
    ] {
        let r = ctx
            .call(router(), Req::get(&format!("/v1/session/return{query}")))
            .await;
        assert_eq!(location(&r), format!("{site}{path}"), "{query}");
        assert!(
            !set_cookies(&r).iter().any(|c| c.contains("sas_")),
            "nothing is signed in: {query}"
        );
    }
}

#[tokio::test]
async fn a_dead_session_is_not_set_again() {
    let ctx = TestContext::new().await;
    let carbon = ctx.carbon().await;
    let token = ctx.browser_session(&carbon).await;
    let mut b = Browser::new(&ctx);
    let name = cookie_name(&ctx.state.settings, SESSION_COOKIE);
    b.cookies.insert(name.clone(), token.clone());
    sqlx::query("update browser_sessions set revoked_at=now() where account_uuid=$1")
        .bind(&carbon.uuid)
        .execute(&ctx.state.db)
        .await
        .expect("revoke");
    let r = b.get(&ctx, "/v1/session/return?to=/").await;
    location(&r);
    let cookies = set_cookies(&r);
    assert!(!cookies.iter().any(|c| c.contains(&token)), "{cookies:?}");
    assert!(cookies.iter().any(|c| c.starts_with("sa_signed_in=;")));
}
