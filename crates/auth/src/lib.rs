//! # silicon-accounts-auth (`accounts_auth`)
//!
//! Signing Carbons in. This crate owns:
//!
//! - **The hosted sign-in flow** (`/flows/*`), driven by the SPA at `/authorize`:
//!   `choose_method → verify_code → signup → details → review → complete`. Email and phone
//!   codes, sign-up with a 48-hour sign-up session, the app's flow pages (what's shared with
//!   the app, required details with an inline code to add a missing email or phone, optional
//!   details unticked until the Carbon ticks them), the optional review page and the
//!   authorization code that ends the flow. See [`flow`] and [`flow::details`].
//! - **Google and Apple** (`/flows/{id}/oauth/{provider}` and
//!   `/oauth/callback/{provider}`): one-click (managed) or bring-your-own credentials, the
//!   Apple ES256 client secret, id_token verification against the provider's JWKS and identity
//!   linking. See [`providers`].
//! - **Connecting Google or Apple to a signed-in Carbon** (`POST /me/identities/{provider}`,
//!   the account site's "Connect Google"): a provider round trip in the browser that links the
//!   provider account and adds its verified email without a code. See [`link`].
//! - **Browser sessions** (`/session`, `/session/signout`).
//! - **Device approval** (`/device/{user_code}`, `…/approve`, `…/deny`): the browser half of
//!   the CLI device flow (the oauth crate owns `/device/authorize` and the polling grant).
//! - **CLI code sign-in** (`/cli/login/start`, `/cli/login/verify`).
//!
//! Two rules every sign-in path here follows, both enforced by core:
//!
//! - only a **verified** email or phone identifies an account (an unfinished import is the one
//!   exception), and whoever proves an address takes over an unproven row of it: core's
//!   `repo::contacts::lookup` / `after_proof`; finishing an import removes its unproven
//!   addresses (`repo::accounts::finish_claim`);
//! - the 10-tries code lockout counts **per address**, across flows, the CLI, requirement codes
//!   and the account site's add codes: core's `repo::otp::verify`.
//!
//! Everything shared (extractors, repositories, events, errors, cookies) comes from
//! `accounts_core`; this crate only adds what is specific to signing in. The only tables it
//! owns are `signin_flows` and `signup_sessions`; it reads and writes the shared ones through
//! core's repositories.

use accounts_core::AppState;
use axum::Router;
use axum::routing::{get, post};
use tokio::task::JoinHandle;

mod cli_login;
mod device;
pub mod flow;
mod interface_registration;
mod interfaces;
pub mod link;
pub mod providers;
mod session;
pub mod suggest;
pub mod sweep;
mod util;

/// HTTP routes of this crate (see the build spec 02-api.md, sections marked `[auth]`).
pub fn router() -> Router<AppState> {
    Router::new()
        .merge(interfaces::router())
        .merge(interface_registration::router())
        // Hosted sign-in flow.
        .route("/flows", post(flow::create::create_flow))
        .route("/flows/{id}", get(flow::handlers::get_flow))
        .route(
            "/flows/{id}/select-account",
            post(flow::handlers::select_account),
        )
        .route("/flows/{id}/continue", post(flow::handlers::continue_as))
        .route(
            "/flows/{id}/switch",
            post(flow::handlers::switch_account),
        )
        .route(
            "/flows/{id}/email",
            post(flow::handlers::send_email_code),
        )
        .route(
            "/flows/{id}/phone",
            post(flow::handlers::send_phone_code),
        )
        .route("/flows/{id}/resend", post(flow::handlers::resend_code))
        .route("/flows/{id}/verify", post(flow::handlers::verify_code))
        .route(
            "/flows/{id}/passkey/options",
            post(flow::passkey::options),
        )
        .route("/flows/{id}/passkey", post(flow::passkey::sign_in))
        // Connecting Google/Apple to the signed-in Carbon (account site).
        .route("/me/identities/{provider}", post(link::start_link))
        .route("/flows/{id}/signup", post(flow::signup::submit_signup))
        .route(
            "/flows/{id}/signup/photo",
            post(flow::signup::upload_signup_photo),
        )
        // The app's flow pages and the review page.
        .route(
            "/flows/{id}/details/add",
            post(flow::details::add_detail),
        )
        .route(
            "/flows/{id}/details/verify",
            post(flow::details::verify_detail),
        )
        .route(
            "/flows/{id}/details/continue",
            post(flow::details::continue_details),
        )
        .route("/flows/{id}/details/back", post(flow::details::back))
        .route("/flows/{id}/review", post(flow::details::review))
        // Google and Apple.
        .route(
            "/flows/{id}/oauth/{provider}",
            post(providers::start::start_provider),
        )
        .route(
            "/oauth/callback/{provider}",
            get(providers::callback::callback_get).post(providers::callback::callback_post),
        )
        // Browser session.
        .route("/session", get(session::get_session))
        .route("/session/accounts", get(session::profiles))
        .route("/session/accounts/switch", post(session::switch_profile))
        .route("/session/signout", post(session::signout))
        // Device approval (the CLI device flow's browser half).
        .route("/device/{user_code}", get(device::show))
        .route("/device/{user_code}/approve", post(device::approve))
        .route("/device/{user_code}/deny", post(device::deny))
        // CLI code sign-in.
        .route("/cli/login/start", post(cli_login::start))
        .route("/cli/login/verify", post(cli_login::verify))
}

/// Background tasks: a sweep that deletes long-expired sign-in flows and sign-up sessions.
pub fn spawn_background(state: AppState) -> Vec<JoinHandle<()>> {
    vec![sweep::spawn(state)]
}
