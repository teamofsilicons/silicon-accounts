//! Somebody too young for an account at all: what their sign-up proved, and forgetting it
//! (`accounts_core::repo::refusals`).

pub use accounts_core::repo::refusals::{Proven, forget_codes, remember, too_young, until};

use accounts_core::ApiResult;
use accounts_core::models::OtpPurpose;
use accounts_core::repo::photos;
use sqlx::PgConnection;

use crate::flow::signup::{NewSignupSession, SignupSession};

pub fn proven_by_new(new: &NewSignupSession) -> Proven<'_> {
    Proven {
        emails: [new.verified_email.as_deref(), new.provider_email.as_deref()],
        phone: new.verified_phone.as_deref(),
        identity: new.provider.zip(new.provider_subject.as_deref()),
    }
}

pub fn proven_by(session: &SignupSession) -> Proven<'_> {
    Proven {
        emails: [
            session.verified_email.as_deref(),
            session.provider_email.as_deref(),
        ],
        phone: session.verified_phone.as_deref(),
        identity: session.provider.zip(session.provider_subject.as_deref()),
    }
}

/// Deletes what the sign-up kept about the Carbon: its session, its photo, and the codes sent to
/// the email or phone with their messages.
pub async fn forget_signup(conn: &mut PgConnection, session: &SignupSession) -> ApiResult<()> {
    photos::discard_signup_photos(conn, session.id).await?;
    // The same sign-up open in another tab starts over there.
    sqlx::query(
        "update signin_flows set signup_session_id = null, step = 'choose_method' \
         where signup_session_id = $1 and step = 'signup'",
    )
    .bind(session.id)
    .execute(&mut *conn)
    .await?;
    sqlx::query("delete from signup_sessions where id = $1")
        .bind(session.id)
        .execute(&mut *conn)
        .await?;
    let addresses: Vec<&str> = [
        session.verified_email.as_deref(),
        session.verified_phone.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect();
    forget_codes(conn, OtpPurpose::Signin, &addresses).await
}
