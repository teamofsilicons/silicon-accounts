//! What the account site's own pages may do from their address, which is not this service's:
//! credentialed CORS for the site's exact origins, and the `sa_signed_in` hint.

use accounts_core::Settings;
use accounts_core::http::cookies::{SESSION_COOKIE, cookie_name};
use accounts_core::test_support::{Req, Resp, TestContext, call};
use axum::http::Method;
use serde_json::json;

const SITE: &str = "https://accounts.teamofsilicons.com";
const BACKEND: &str = "https://backend.accounts.teamofsilicons.com";

/// The names the site and the service have in production, with production's cookies.
async fn production_names() -> TestContext {
    let mut s = Settings::for_tests();
    s.public_url = SITE.into();
    s.public_origin = SITE.into();
    s.backend_url = BACKEND.into();
    s.cookie_secure = true;
    TestContext::with_settings(s).await
}

async fn send(ctx: &TestContext, req: Req) -> Resp {
    call(accounts_server::build_router(ctx.state.clone()), req).await
}

fn header<'a>(r: &'a Resp, name: &str) -> Option<&'a str> {
    r.headers.get(name).and_then(|v| v.to_str().ok())
}

fn varies_by_origin(r: &Resp) -> bool {
    r.headers
        .get_all("vary")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|v| v.trim().eq_ignore_ascii_case("origin"))
}

/// The hint cookies an answer sets: `Some(true)` signed in, `Some(false)` cleared.
fn hint(r: &Resp) -> Option<bool> {
    let mut hints = r
        .headers
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter(|v| v.starts_with("sa_signed_in="));
    let hint = hints.next()?;
    assert!(hints.next().is_none(), "one hint per answer");
    assert!(
        hint.contains("Domain=accounts.teamofsilicons.com"),
        "{hint}"
    );
    Some(hint.starts_with("sa_signed_in=1;"))
}

/// Every request a page of the site makes with a cookie (web/lib/api/endpoints.ts).
const PAGE_REQUESTS: &[(&str, &str)] = &[
    ("GET", "/v1/meta"),
    ("GET", "/v1/ids/available?id=c%3Asomeone"),
    ("POST", "/v1/reports"),
    ("POST", "/v1/flows"),
    ("GET", "/v1/flows/abc"),
    ("POST", "/v1/flows/abc/signup/photo"),
    ("POST", "/v1/flows/abc/passkey/options"),
    ("GET", "/v1/session"),
    ("GET", "/v1/session/accounts"),
    ("POST", "/v1/session/accounts/switch"),
    ("POST", "/v1/session/signout"),
    ("GET", "/v1/device/ABCD-EFGH"),
    ("POST", "/v1/device/ABCD-EFGH/approve"),
    ("GET", "/v1/accounts/someone"),
    ("GET", "/v1/me"),
    ("PATCH", "/v1/me"),
    ("DELETE", "/v1/me"),
    ("POST", "/v1/me/photo"),
    ("DELETE", "/v1/me/emails/a%40example.test"),
    ("POST", "/v1/me/identities/google"),
    ("POST", "/v1/me/passkeys/options"),
    ("GET", "/v1/me/linked-accounts"),
    ("POST", "/v1/interface-auth/flows"),
    ("POST", "/v1/interface-auth/flows/abc/decision"),
    ("GET", "/v1/work-invitations/abc"),
    ("POST", "/v1/work-invitations/abc/verify"),
    // Public, but the site's pages may ask with their cookie, which `*` would refuse.
    ("GET", "/v1/apps/nothing-here/public"),
    ("GET", "/.well-known/openid-configuration"),
];

#[tokio::test]
async fn the_sites_own_pages_may_call_with_their_cookie() {
    let ctx = production_names().await;
    for (method, path) in PAGE_REQUESTS {
        let method: Method = method.parse().expect("method");
        let r = send(&ctx, Req::new(method.clone(), path).header("origin", SITE)).await;
        // Mostly errors here (nobody is signed in): a page must be able to read those too.
        assert_eq!(
            header(&r, "access-control-allow-origin"),
            Some(SITE),
            "{method} {path}"
        );
        assert_eq!(
            header(&r, "access-control-allow-credentials"),
            Some("true"),
            "{method} {path}"
        );
        assert_eq!(
            header(&r, "access-control-expose-headers"),
            Some("x-request-id, retry-after")
        );
        assert!(varies_by_origin(&r), "{method} {path}");

        let r = send(
            &ctx,
            Req::new(Method::OPTIONS, path)
                .header("origin", SITE)
                .header("access-control-request-method", method.as_str())
                .header(
                    "access-control-request-headers",
                    "content-type,idempotency-key,x-accounts-profile,x-other",
                ),
        )
        .await;
        assert_eq!(r.status, 204, "{method} {path}");
        assert_eq!(header(&r, "access-control-allow-origin"), Some(SITE));
        assert_eq!(header(&r, "access-control-allow-credentials"), Some("true"));
        assert_eq!(
            header(&r, "access-control-allow-methods"),
            Some("GET, POST, PATCH, DELETE")
        );
        assert_eq!(
            header(&r, "access-control-allow-headers"),
            Some("content-type, idempotency-key, x-accounts-profile, x-accounts-telemetry")
        );
        assert_eq!(header(&r, "access-control-max-age"), Some("7200"));
        assert!(varies_by_origin(&r));
    }
}

#[tokio::test]
async fn no_other_origin_gets_credentialed_access() {
    let ctx = production_names().await;
    let carbon = ctx.carbon().await;
    let cookie = ctx.browser_session(&carbon).await;
    for origin in [
        "https://evil.example",
        "null",
        "*",
        "https://accounts.teamofsilicons.com.evil.test",
        "https://evilaccounts.teamofsilicons.com",
        "https://accounts.teamofsilicons.com:8443",
        "https://accounts.teamofsilicons.com/",
        "https://ACCOUNTS.teamofsilicons.com",
        "http://accounts.teamofsilicons.com",
        BACKEND,
        // Another app of the family: same site, so the browser would send it the cookie.
        "https://apps.teamofsilicons.com",
        "https://teamofsilicons.com",
    ] {
        // Two spellings no browser sends. The Origin guard has always read them as the site, so with
        // the cookie the writes below would go through; CORS does not know them.
        let guard_reads_as_site = ctx.state.settings.is_allowed_origin(origin);
        for (method, path) in PAGE_REQUESTS {
            let method: Method = method.parse().expect("method");
            let public = path.contains("/public") || path.contains("/.well-known/");
            let mut asked = Req::new(method.clone(), path);
            if !guard_reads_as_site {
                asked = asked.session(&ctx.state.settings, &cookie);
            }
            for req in [
                asked,
                Req::new(Method::OPTIONS, path)
                    .header("access-control-request-method", method.as_str()),
            ] {
                // A write with the cookie is refused before it does anything (the Origin guard);
                // `DELETE /v1/me` and the sign-out are in this list.
                let r = send(&ctx, req.header("origin", origin)).await;
                assert_eq!(
                    header(&r, "access-control-allow-credentials"),
                    None,
                    "{origin} {method} {path}"
                );
                assert_eq!(
                    header(&r, "access-control-allow-origin"),
                    public.then_some("*"),
                    "{origin} {method} {path}"
                );
                assert!(varies_by_origin(&r), "{origin} {method} {path}");
            }
        }
    }
    for origin in ["https://apps.teamofsilicons.com", "null", BACKEND] {
        assert!(!ctx.state.settings.is_allowed_origin(origin), "{origin}");
    }
    // None of it touched the session or the account.
    let r = send(
        &ctx,
        Req::get("/v1/session")
            .session(&ctx.state.settings, &cookie)
            .header("origin", SITE),
    )
    .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.json["account"]["uuid"], carbon.uuid);
    let r = send(
        &ctx,
        Req::post("/v1/session/signout")
            .session(&ctx.state.settings, &cookie)
            .header("origin", "https://apps.teamofsilicons.com")
            .json(json!({})),
    )
    .await;
    assert_eq!(r.status, 403);
    assert_eq!(r.error_code(), Some("origin_not_allowed"));
}

#[tokio::test]
async fn photos_and_token_routes_stay_public_for_everybody() {
    let ctx = production_names().await;
    for path in ["/v1/photos/none", "/v1/interface-auth/token"] {
        for origin in [SITE, "https://evil.example"] {
            let r = send(&ctx, Req::get(path).header("origin", origin)).await;
            assert_eq!(header(&r, "access-control-allow-origin"), Some("*"));
            assert_eq!(header(&r, "access-control-allow-credentials"), None);
        }
    }
    // Routes no page of the site calls answer it like anybody else.
    for path in [
        "/v1/me-too",
        "/v1/device/authorize",
        "/v1/oauth/token",
        "/v1/apps/x/users",
    ] {
        let r = send(&ctx, Req::post(path).header("origin", SITE)).await;
        assert_eq!(header(&r, "access-control-allow-origin"), None, "{path}");
    }
}

#[tokio::test]
async fn the_hint_says_whether_this_browser_is_signed_in() {
    let ctx = production_names().await;
    let carbon = ctx.carbon().await;
    let cookie = ctx.browser_session(&carbon).await;
    let settings = &ctx.state.settings;

    // Reading the session leaves the hint alone.
    let get = Req::get("/v1/session")
        .session(settings, &cookie)
        .header("origin", SITE);
    let r = send(&ctx, get).await;
    assert_eq!((r.status.as_u16(), hint(&r)), (200, None));

    // Passing through sets the session again, on this host only, and with it the hint.
    let r = send(
        &ctx,
        Req::get("/v1/session/return?to=/privacy").session(settings, &cookie),
    )
    .await;
    assert_eq!(r.status, 302);
    assert_eq!(
        header(&r, "location"),
        Some("https://accounts.teamofsilicons.com/privacy")
    );
    assert_eq!(hint(&r), Some(true));
    let session = r
        .headers
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with("__Host-sa_session="))
        .expect("the session cookie")
        .to_owned();
    assert!(session.contains(&cookie) && session.contains("Max-Age=77760000"));
    assert!(
        session.contains("HttpOnly") && session.contains("Secure") && !session.contains("Domain")
    );

    let signout = Req::post("/v1/session/signout")
        .session(settings, &cookie)
        .header("origin", SITE)
        .json(json!({}));
    let r = send(&ctx, signout).await;
    assert_eq!((r.status.as_u16(), hint(&r)), (204, Some(false)));

    // An old hint ends with the first answer that says nobody is signed in: to the page's own
    // question, and to a browser passing through.
    let dead = format!(
        "{}={cookie}; sa_signed_in=1",
        cookie_name(settings, SESSION_COOKIE)
    );
    let r = send(
        &ctx,
        Req::get("/v1/session")
            .header("cookie", &dead)
            .header("origin", SITE),
    )
    .await;
    assert_eq!((r.status.as_u16(), hint(&r)), (401, Some(false)));
    let r = send(&ctx, Req::get("/v1/session/return").header("cookie", &dead)).await;
    assert_eq!((r.status.as_u16(), hint(&r)), (302, Some(false)));
    // Another site's page can't clear it.
    let r = send(
        &ctx,
        Req::get("/v1/session").header("origin", "https://evil.example"),
    )
    .await;
    assert_eq!((r.status.as_u16(), hint(&r)), (401, None));
}
