//! Browser session endpoints: `GET /v1/session`, `POST /v1/session/signout`,
//! `GET /v1/session/return`.

use accounts_core::http::cookies::{
    SESSION_COOKIE, SIGNUP_COOKIE, append_cookie, clear_cookie, signed_in_cookie,
};
use accounts_core::http::{AccountAuth, AuthVia, ClientMeta, check_origin};
use accounts_core::models::ActorKind;
use accounts_core::repo::audit::{self, AuditEntry};
use accounts_core::repo::{sessions, tokens};
use accounts_core::timefmt::format_rfc3339_ms;
use accounts_core::views::AccountSummary;
use accounts_core::{ApiError, ApiResult, AppState};
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::flow::{model, signup};
use crate::providers::callback::found;
use crate::util::{decrypt_text, no_store};
use accounts_core::http::browser_profiles::{BrowserProfiles, choices};

/// `GET /v1/session` (session): the signed-in account and its session.
///
/// Cookie: `{"account": AccountSummary, "session": {"id","kind":"browser","created_at",
/// "expires_at","last_seen_at"}}`. A first-party Bearer token describes its sign-in instead
/// (`"kind":"token"`, `access_token_expires_at`).
pub async fn get_session(
    State(state): State<AppState>,
    auth: Result<AccountAuth, ApiError>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let mut conn = state.db.acquire().await?;
    let mut resumed_cookie = None;
    let auth = match auth {
        Ok(auth) => auth,
        Err(e)
            if !headers.contains_key(axum::http::header::AUTHORIZATION)
                && matches!(e.code.as_ref(), "unauthenticated" | "session_expired") =>
        {
            let profiles = BrowserProfiles::load(&mut conn, &state, &headers).await?;
            let (session, cookie) = profiles.resume(&state).ok_or(e)?;
            resumed_cookie = Some(cookie);
            AccountAuth {
                account: accounts_core::repo::accounts::require(&mut conn, &session.account_uuid)
                    .await?,
                via: AuthVia::Session {
                    session_id: session.id,
                },
            }
        }
        Err(e) => return Err(e),
    };
    let session = match &auth.via {
        AuthVia::Session { session_id } => {
            let s = sessions::get(&mut conn, *session_id)
                .await?
                .ok_or_else(|| {
                    ApiError::unauthenticated(
                        "session_expired",
                        "This browser session no longer exists.",
                    )
                })?;
            json!({
                "id": s.id,
                "kind": "browser",
                "created_at": format_rfc3339_ms(s.created_at),
                "expires_at": format_rfc3339_ms(s.expires_at),
                "last_seen_at": format_rfc3339_ms(s.last_seen_at),
            })
        }
        AuthVia::Bearer { family_id, claims } => {
            let f = tokens::find_family(&mut conn, *family_id)
                .await?
                .ok_or_else(|| {
                    ApiError::unauthenticated(
                        "token_revoked",
                        "The sign-in behind this access token no longer exists.",
                    )
                })?;
            let access_exp = time::OffsetDateTime::from_unix_timestamp(claims.exp)
                .map(format_rfc3339_ms)
                .ok();
            json!({
                "id": f.id,
                "kind": "token",
                "label": f.label,
                "created_at": format_rfc3339_ms(f.created_at),
                "expires_at": format_rfc3339_ms(f.expires_at),
                "last_seen_at": f.last_used_at.map(format_rfc3339_ms),
                "access_token_expires_at": access_exp,
            })
        }
    };
    let mut response = axum::Json(json!({
        "account": AccountSummary::from_account(&auth.account),
        "session": session,
    }))
    .into_response();
    if let Some(cookie) = resumed_cookie {
        append_cookie(response.headers_mut(), &cookie);
    }
    no_store(response.headers_mut());
    Ok(response)
}

fn require_browser(auth: &AccountAuth) -> ApiResult<()> {
    if auth.is_cookie() {
        return Ok(());
    }
    Err(ApiError::forbidden(
        "browser_session_required",
        "This account picker belongs to a signed-in browser.",
    ))
}

pub async fn profiles(
    State(state): State<AppState>,
    auth: AccountAuth,
    headers: HeaderMap,
) -> ApiResult<Response> {
    require_browser(&auth)?;
    let mut conn = state.db.acquire().await?;
    let roster = BrowserProfiles::load(&mut conn, &state, &headers).await?;
    let mut response = axum::Json(
        json!({"accounts": choices(&mut conn, auth.uuid(), &roster.accounts(), None).await?}),
    )
    .into_response();
    no_store(response.headers_mut());
    Ok(response)
}

#[derive(serde::Deserialize)]
pub struct SwitchProfile {
    account_uuid: String,
}

pub async fn switch_profile(
    State(state): State<AppState>,
    auth: AccountAuth,
    meta: ClientMeta,
    headers: HeaderMap,
    accounts_core::http::Json(body): accounts_core::http::Json<SwitchProfile>,
) -> ApiResult<Response> {
    require_browser(&auth)?;
    let mut tx = state.db.begin().await?;
    let roster = BrowserProfiles::load(&mut tx, &state, &headers).await?;
    let selection = roster
        .select(&mut tx, &state, &meta, &body.account_uuid, false)
        .await?;
    let target = accounts_core::repo::accounts::require(&mut tx, &body.account_uuid).await?;
    if !target.is_active() {
        return Err(ApiError::forbidden(
            "account_not_active",
            "Choose an active account.",
        ));
    }
    tx.commit().await?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    for cookie in selection.cookies {
        append_cookie(response.headers_mut(), &cookie);
    }
    no_store(response.headers_mut());
    Ok(response)
}

/// Where `GET /v1/session/return` sends the browser on to.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct ReturnTo {
    /// A finished sign-in: its own stored redirect.
    flow: Option<String>,
    /// A path of the account site.
    to: Option<String>,
}

/// `GET /v1/session/return?flow={flow_id}` or `?to=/path`: the browser itself passes here (a
/// top-level navigation, never a fetch) after a page changed who is signed in, and goes on at
/// once (302).
///
/// The site's pages are on another address than this service, and Safari keeps a cookie that
/// such a page's fetch received for 7 days only. Here the same cookies are set again by a
/// navigation, which keeps them for as long as they ask. Only live sessions this browser sent
/// are set again: nothing is created, revoked or extended in the database, so anybody may send
/// a browser here.
///
/// Not an open redirect: `flow` goes only to the address stored in that finished sign-in, and
/// only in the browser that ran it; `to` only to a path of the account site.
pub async fn return_to_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> ApiResult<Response> {
    let asked: ReturnTo =
        serde_urlencoded::from_str(query.as_deref().unwrap_or("")).unwrap_or_default();
    let mut conn = state.db.acquire().await?;
    let location = match asked.flow.as_deref() {
        Some(id) => finished_flow_redirect(&mut conn, &state, &headers, id).await?,
        None => asked
            .to
            .filter(|to| to.starts_with('/') && to.is_ascii())
            .and_then(|to| crate::link::return_url(&state.settings, Some(&to)).ok())
            .unwrap_or_else(|| state.settings.page("/")),
    };
    let mut response = found(&location);
    let cookies = BrowserProfiles::load(&mut conn, &state, &headers)
        .await?
        .renew(&state);
    if cookies.is_empty() {
        // Nobody is signed in here: an old hint must not send this browser round again.
        let gone = signed_in_cookie(&state.settings, false);
        append_cookie(response.headers_mut(), &gone);
    }
    for cookie in cookies {
        append_cookie(response.headers_mut(), &cookie);
    }
    Ok(response)
}

/// The redirect a finished sign-in stored, for the browser that ran it. Otherwise the sign-in's
/// own page on the account site, which says what is wrong with it.
async fn finished_flow_redirect(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    headers: &HeaderMap,
    id: &str,
) -> ApiResult<String> {
    let Some(flow) = model::get(conn, id).await? else {
        return Ok(state.settings.page("/"));
    };
    match &flow.result_redirect {
        Some(stored)
            if flow.step.is_terminal() && model::check_binding(state, headers, &flow).is_ok() =>
        {
            let redirect = decrypt_text(&state.keys.keyring, stored)?;
            // A header holds ASCII only; a browser writes such an address the same way.
            Ok(match url::Url::parse(&redirect) {
                Ok(url) if !redirect.is_ascii() => url.into(),
                _ => redirect,
            })
        }
        _ => Ok(state.settings.page(&format!("/authorize/flow/{}", flow.id))),
    }
}

/// `POST /v1/session/signout` (session): revokes this browser session (or, with a Bearer
/// token, its first-party sign-in) and clears the cookies. 204. Signing out of the account
/// site doesn't sign the account out of apps.
///
/// Without a live session or token: 401 `unauthenticated`, and the session and sign-up
/// cookies are cleared only when the request comes from the site's own pages (its `Origin`
/// passes the CSRF guard), so no other website can sign a browser out.
pub async fn signout(
    State(state): State<AppState>,
    meta: ClientMeta,
    headers: HeaderMap,
    auth: Option<AccountAuth>,
) -> Response {
    let clear = |mut r: Response| {
        append_cookie(
            r.headers_mut(),
            &clear_cookie(&state.settings, SESSION_COOKIE),
        );
        append_cookie(
            r.headers_mut(),
            &clear_cookie(&state.settings, SIGNUP_COOKIE),
        );
        no_store(r.headers_mut());
        r
    };
    let Some(auth) = auth else {
        let e = ApiError::unauthenticated(
            "unauthenticated",
            "Nothing to sign out: this request carries no live session cookie or access token.",
        )
        .hint("The browser is already signed out.");
        // Clearing a stale cookie is only for the site's own pages. A cross-site top-level form
        // POST lands here too (SameSite=Lax keeps the cookie home), but the browser still
        // applies this answer's Set-Cookie: clearing there would let any website sign its
        // visitors out and drop a sign-up in progress (logout CSRF). A live cookie never gets
        // here from elsewhere: the CSRF guard refuses it first (403 origin_not_allowed).
        if check_origin(&state.settings, &headers, &Method::POST).is_ok() {
            return clear(e.into_response());
        }
        let mut r = e.into_response();
        no_store(r.headers_mut());
        return r;
    };
    match do_signout(&state, &meta, &headers, &auth).await {
        Ok(cookies) => {
            let mut response = StatusCode::NO_CONTENT.into_response();
            for cookie in cookies {
                append_cookie(response.headers_mut(), &cookie);
            }
            append_cookie(
                response.headers_mut(),
                &clear_cookie(&state.settings, SIGNUP_COOKIE),
            );
            no_store(response.headers_mut());
            response
        }
        Err(e) => e.into_response(),
    }
}

async fn do_signout(
    state: &AppState,
    meta: &ClientMeta,
    headers: &HeaderMap,
    auth: &AccountAuth,
) -> ApiResult<Vec<cookie::Cookie<'static>>> {
    let mut tx = state.db.begin().await?;
    let mut changes = Vec::new();
    let what = match &auth.via {
        AuthVia::Session { session_id } => {
            changes = BrowserProfiles::load(&mut tx, state, headers)
                .await?
                .sign_out(&mut tx, state, auth.uuid())
                .await?;
            sessions::revoke(&mut tx, auth.uuid(), *session_id).await?;
            // A sign-up started in this browser shouldn't outlive the sign-out (shared devices).
            if let Some(s) = signup::from_cookie(&mut tx, state, headers).await?
                && s.is_live()
            {
                signup::expire_session(&mut tx, s.id).await?;
            }
            "browser"
        }
        AuthVia::Bearer { family_id, .. } => {
            tokens::revoke_family(
                &mut tx,
                *family_id,
                accounts_core::events::signout_reason::USER_SIGNED_OUT,
            )
            .await?;
            "token"
        }
    };
    audit::record(
        &mut tx,
        &AuditEntry {
            account_uuid: Some(auth.uuid()),
            target_kind: Some("session"),
            details: json!({"kind": what}),
            ip: meta.ip.as_deref(),
            ..AuditEntry::new(ActorKind::Account, Some(auth.uuid()), "session.signed_out")
        },
    )
    .await?;
    tx.commit().await?;
    Ok(changes)
}
