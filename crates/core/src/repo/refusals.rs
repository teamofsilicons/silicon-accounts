//! Who is too young for an account at all (`ACCOUNTS_MIN_AGE`, off by default).
//!
//! Somebody who gives a date below that age gets no account, and everything their sign-up brought goes at
//! once: the sign-up session with its proven email, phone or Google or Apple identity, a photo picked on
//! the page, and the codes sent. What stays for [`HOURS`] hours is a keyed hash of what they proved. It
//! says nothing about who it was, but the same email or phone isn't asked for another date right away.

use sqlx::PgConnection;
use time::OffsetDateTime;

use crate::models::{OtpPurpose, Provider};
use crate::timefmt::format_rfc3339_ms;
use crate::{ApiError, ApiResult, AppState};

/// How long the same email, phone or provider identity can't try again.
pub const HOURS: i32 = 24;

/// What a sign-up proved.
#[derive(Debug, Clone, Copy, Default)]
pub struct Proven<'a> {
    pub emails: [Option<&'a str>; 2],
    pub phone: Option<&'a str>,
    pub identity: Option<(Provider, &'a str)>,
}

impl Proven<'_> {
    fn hashes(&self, state: &AppState) -> Vec<Vec<u8>> {
        let mut out: Vec<String> = Vec::new();
        for email in self.emails.iter().flatten() {
            out.push(format!("signup_refusal:email:{email}"));
        }
        if let Some(phone) = self.phone {
            out.push(format!("signup_refusal:phone:{phone}"));
        }
        if let Some((provider, subject)) = self.identity {
            out.push(format!("signup_refusal:{}:{subject}", provider.as_str()));
        }
        out.iter().map(|k| state.keys.pepper.hash(k)).collect()
    }
}

/// Until when this email, phone or identity can't begin a sign-up, if it was refused lately.
pub async fn until(
    conn: &mut PgConnection,
    state: &AppState,
    proven: Proven<'_>,
) -> ApiResult<Option<OffsetDateTime>> {
    if state.settings.min_age.is_none() {
        return Ok(None);
    }
    Ok(sqlx::query_scalar(
        "select max(until) from signup_refusals where key_hash = any($1) and until > now()",
    )
    .bind(proven.hashes(state))
    .fetch_one(&mut *conn)
    .await?)
}

/// Remembers the refusal and returns when a new try is possible.
pub async fn remember(
    conn: &mut PgConnection,
    state: &AppState,
    proven: Proven<'_>,
) -> ApiResult<OffsetDateTime> {
    sqlx::query(
        "insert into signup_refusals (key_hash, until) \
         select distinct k, now() + make_interval(hours => $2) from unnest($1::bytea[]) k \
         on conflict (key_hash) do update set until = excluded.until",
    )
    .bind(proven.hashes(state))
    .bind(HOURS)
    .execute(&mut *conn)
    .await?;
    Ok(
        sqlx::query_scalar("select now() + make_interval(hours => $1)")
            .bind(HOURS)
            .fetch_one(&mut *conn)
            .await?,
    )
}

/// Deletes the codes of this kind sent to these addresses and the messages they were in.
pub async fn forget_codes(
    conn: &mut PgConnection,
    purpose: OtpPurpose,
    addresses: &[&str],
) -> ApiResult<()> {
    sqlx::query("delete from otp_challenges where destination = any($1) and purpose = $2")
        .bind(addresses)
        .bind(purpose)
        .execute(&mut *conn)
        .await?;
    sqlx::query("delete from outbound_messages where to_address = any($1) and purpose = $2")
        .bind(addresses)
        .bind(format!("otp_{purpose}"))
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// 403 `too_young`: no account for somebody below `ACCOUNTS_MIN_AGE`, where no page says it.
pub fn too_young(min_age: u8, retry_at: OffsetDateTime) -> ApiError {
    ApiError::forbidden(
        "too_young",
        format!("Silicon Accounts is for people who are {min_age} or older."),
    )
    .hint("If the date of birth was typed wrong, the same email or phone can try again later.")
    .detail("min_age", min_age)
    .detail("retry_at", format_rfc3339_ms(retry_at))
}
