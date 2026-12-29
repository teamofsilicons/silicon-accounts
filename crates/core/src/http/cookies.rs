//! Cookies: `sa_session` (browser session), `sa_flow` (hosted sign-in flow binding),
//! `sa_signup` (sign-up session). With ACCOUNTS_COOKIE_SECURE the names get the `__Host-`
//! prefix (Secure, Path=/, no Domain). All are HttpOnly and SameSite=Lax.
//!
//! Those three stay on the backend's host. `sa_signed_in` ([`signed_in_cookie`]) is the one the
//! account site's own host sees too: it only says "this browser is signed in" (no secret, no
//! identity), so that the site knows which page to render first. It grants nothing.

use axum::http::header::{COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue};
use cookie::{Cookie, SameSite};

use crate::config::Settings;

/// Browser session cookie base name.
pub const SESSION_COOKIE: &str = "sa_session";
/// Flow-binding cookie base name.
pub const FLOW_COOKIE: &str = "sa_flow";
/// Sign-up session cookie base name.
pub const SIGNUP_COOKIE: &str = "sa_signup";

/// The hint for the account site's server: `1` while this browser has a session here.
pub const SIGNED_IN_COOKIE: &str = "sa_signed_in";

/// Session cookie lifetime (900 days).
pub const SESSION_MAX_AGE: time::Duration = time::Duration::days(900);
/// Flow cookie lifetime (60 minutes, like the flow).
pub const FLOW_MAX_AGE: time::Duration = time::Duration::minutes(60);
/// Sign-up cookie lifetime (48 hours, like the sign-up session).
pub const SIGNUP_MAX_AGE: time::Duration = time::Duration::hours(48);

/// The real cookie name: `__Host-{base}` when cookies are secure, else `{base}`.
pub fn cookie_name(settings: &Settings, base: &str) -> String {
    if settings.cookie_secure {
        format!("__Host-{base}")
    } else {
        base.to_string()
    }
}

/// Reads a cookie by base name from the request headers.
pub fn read_cookie(headers: &HeaderMap, settings: &Settings, base: &str) -> Option<String> {
    let name = cookie_name(settings, base);
    for header in headers.get_all(COOKIE) {
        let Ok(raw) = header.to_str() else { continue };
        for c in Cookie::split_parse(raw).flatten() {
            if c.name() == name {
                let v = c.value().trim().to_string();
                if !v.is_empty() {
                    return Some(v);
                }
            }
        }
    }
    None
}

/// Builds a cookie with the standard attributes.
pub fn build_cookie(
    settings: &Settings,
    base: &str,
    value: String,
    max_age: time::Duration,
) -> Cookie<'static> {
    Cookie::build((cookie_name(settings, base), value))
        .http_only(true)
        .same_site(SameSite::Lax)
        .path("/")
        .secure(settings.cookie_secure)
        .max_age(max_age)
        .build()
}

/// `sa_session` cookie for a session token.
pub fn session_cookie(settings: &Settings, token: &str) -> Cookie<'static> {
    build_cookie(settings, SESSION_COOKIE, token.to_string(), SESSION_MAX_AGE)
}

/// `sa_flow` cookie for a flow binding token.
pub fn flow_cookie(settings: &Settings, token: &str) -> Cookie<'static> {
    build_cookie(settings, FLOW_COOKIE, token.to_string(), FLOW_MAX_AGE)
}

/// `sa_signup` cookie for a sign-up session token.
pub fn signup_cookie(settings: &Settings, token: &str) -> Cookie<'static> {
    build_cookie(settings, SIGNUP_COOKIE, token.to_string(), SIGNUP_MAX_AGE)
}

/// A cookie that deletes `base` in the browser.
pub fn clear_cookie(settings: &Settings, base: &str) -> Cookie<'static> {
    let mut c = build_cookie(settings, base, String::new(), time::Duration::ZERO);
    c.set_expires(time::OffsetDateTime::UNIX_EPOCH);
    c
}

/// `sa_signed_in`: set (`1`, as long as a session) or cleared. When the backend's host is below
/// the account site's (`backend.accounts.…` and `accounts.…`) its `Domain` is the site's host, so
/// both see it; otherwise (localhost, where ports share cookies) it has no `Domain`.
pub fn signed_in_cookie(settings: &Settings, signed_in: bool) -> Cookie<'static> {
    let (value, max_age) = if signed_in {
        ("1", SESSION_MAX_AGE)
    } else {
        ("", time::Duration::ZERO)
    };
    let mut c = build_cookie(settings, SIGNED_IN_COOKIE, value.into(), max_age);
    // Never `__Host-`: such a cookie can't have a Domain.
    c.set_name(SIGNED_IN_COOKIE);
    if !signed_in {
        c.set_expires(time::OffsetDateTime::UNIX_EPOCH);
    }
    let host = |url: &str| url::Url::parse(url).ok()?.host_str().map(str::to_owned);
    if let (Some(site), Some(backend)) = (host(&settings.public_url), host(&settings.backend_url))
        && backend.ends_with(&format!(".{site}"))
    {
        c.set_domain(site);
    }
    c
}

/// Keeps the hint true: an answer that sets or clears the session cookie does the same to
/// `sa_signed_in`. Called once, on every response (the server's response policy).
pub fn follow_session_cookie(headers: &mut HeaderMap, settings: &Settings) {
    let session = format!("{}=", cookie_name(settings, SESSION_COOKIE));
    let signed_in = headers
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok()?.strip_prefix(&session))
        .next_back()
        .map(|rest| !rest.starts_with(';'));
    if let Some(signed_in) = signed_in {
        append_cookie(headers, &signed_in_cookie(settings, signed_in));
    }
}

/// Appends a `Set-Cookie` header.
pub fn append_cookie(headers: &mut HeaderMap, cookie: &Cookie<'_>) {
    if let Ok(v) = HeaderValue::from_str(&cookie.to_string()) {
        headers.append(SET_COOKIE, v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_attributes() {
        let mut s = Settings::for_tests();
        assert_eq!(cookie_name(&s, SESSION_COOKIE), "sa_session");
        let c = session_cookie(&s, "sas_x").to_string();
        assert!(c.starts_with("sa_session=sas_x"));
        assert!(c.contains("HttpOnly") && c.contains("SameSite=Lax") && c.contains("Path=/"));
        assert!(!c.contains("Secure"));
        s.cookie_secure = true;
        let c = session_cookie(&s, "sas_x").to_string();
        assert!(c.starts_with("__Host-sa_session=sas_x") && c.contains("Secure"));
        assert!(
            clear_cookie(&s, FLOW_COOKIE)
                .to_string()
                .contains("Max-Age=0")
        );
    }

    #[test]
    fn the_hint_follows_the_session_cookie() {
        let mut s = Settings::for_tests();
        let hints = |s: &Settings, set: &[Cookie<'static>]| {
            let mut h = HeaderMap::new();
            for c in set {
                append_cookie(&mut h, c);
            }
            follow_session_cookie(&mut h, s);
            h.get_all(SET_COOKIE)
                .iter()
                .map(|v| v.to_str().unwrap().to_owned())
                .filter(|v| v.starts_with("sa_signed_in="))
                .collect::<Vec<_>>()
        };
        // One host (localhost, two ports): no Domain.
        let set = hints(&s, &[session_cookie(&s, "sas_secret")]);
        assert_eq!(set.len(), 1);
        assert!(set[0].starts_with("sa_signed_in=1;") && !set[0].contains("Domain"));
        assert!(set[0].contains("HttpOnly") && set[0].contains("SameSite=Lax"));
        assert!(!set[0].contains("sas_secret"));

        s.cookie_secure = true;
        s.public_url = "https://accounts.example.test".into();
        s.backend_url = "https://backend.accounts.example.test".into();
        let set = hints(&s, &[session_cookie(&s, "sas_secret")]);
        assert!(set[0].starts_with("sa_signed_in=1;") && set[0].contains("Secure"));
        assert!(set[0].contains("Domain=accounts.example.test"), "{set:?}");
        // Cleared with the same Domain, or the browser would keep it.
        let cleared = hints(&s, &[clear_cookie(&s, SESSION_COOKIE)]);
        assert!(cleared[0].starts_with("sa_signed_in=;") && cleared[0].contains("Max-Age=0"));
        assert!(cleared[0].contains("Domain=accounts.example.test"));
        // The last word on the session counts, and other cookies say nothing.
        let both = [clear_cookie(&s, SESSION_COOKIE), session_cookie(&s, "t")];
        assert!(hints(&s, &both)[0].starts_with("sa_signed_in=1;"));
        assert!(hints(&s, &[clear_cookie(&s, SIGNUP_COOKIE)]).is_empty());

        // A backend that isn't below the site's host can't name it.
        s.backend_url = "https://notaccounts.example.test".into();
        assert!(!hints(&s, &[session_cookie(&s, "t")])[0].contains("Domain"));
    }

    #[test]
    fn reads_cookie_from_headers() {
        let s = Settings::for_tests();
        let mut h = HeaderMap::new();
        h.append(
            COOKIE,
            HeaderValue::from_static("a=1; sa_session=sas_abc; sa_flow=saf_x"),
        );
        assert_eq!(
            read_cookie(&h, &s, SESSION_COOKIE).as_deref(),
            Some("sas_abc")
        );
        assert_eq!(read_cookie(&h, &s, FLOW_COOKIE).as_deref(), Some("saf_x"));
        assert_eq!(read_cookie(&h, &s, SIGNUP_COOKIE), None);
    }
}
