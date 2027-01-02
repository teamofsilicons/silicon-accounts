//! Cleanup of this crate's tables: sign-in flows a day after they expired, sign-up sessions
//! a week after they expired or were used (kept a little longer for support questions), and
//! the photos uploaded on sign-up pages that never became an account's photo (as soon as their
//! sign-up expired or was used).

use std::time::Duration;

use accounts_core::AppState;
use sqlx::PgPool;
use tokio::task::JoinHandle;

/// How often the sweep runs.
pub const SWEEP_INTERVAL: Duration = Duration::from_secs(15 * 60);

/// Rows one sweep deleted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SweepReport {
    pub flows: u64,
    pub signup_sessions: u64,
    /// Sign-up photos whose sign-up expired or finished without them.
    pub signup_photos: u64,
}

/// Deletes long-expired flows and sign-up sessions, and the uploads of sign-ups that ended.
pub async fn run_once(pool: &PgPool) -> Result<SweepReport, sqlx::Error> {
    let signup_photos = accounts_core::repo::photos::sweep_signup_photos(pool).await?;
    // These records hold encrypted broker cookies and reference their underlying
    // Accounts flows. Erase them as soon as the short bridge lifetime ends.
    sqlx::query("update browser_sessions set revoked_at=coalesce(revoked_at,now()) where id in (select browser_session_id from verified_interface_auth_flows where expires_at<=now() and browser_session_id is not null)")
        .execute(pool).await?;
    sqlx::query("delete from verified_interface_auth_flows where expires_at <= now()")
        .execute(pool)
        .await?;
    sqlx::query("delete from interface_login_flows where expires_at < now() - interval '1 day'")
        .execute(pool)
        .await?;
    sqlx::query("delete from signup_refusals where until <= now()")
        .execute(pool)
        .await?;
    // A linked account the server before this one made takes over the date of the account it was
    // made from, also a made-up one. Only the age of the other account shows that (migration 0050).
    sqlx::query(
        "insert into account_birth_dates (account_uuid, made_up) \
         select a.uuid, a.dob from account_links mine join accounts a on a.uuid = mine.account_uuid \
         where a.kind = 'carbon' and not exists (select 1 from account_birth_dates b where b.account_uuid = a.uuid) \
           and exists (select 1 from account_links other join accounts o on o.uuid = other.account_uuid \
             where other.main_uuid = mine.main_uuid and o.uuid <> a.uuid and o.kind = 'carbon' and o.dob = a.dob \
               and abs(o.dob - ((o.created_at at time zone 'UTC')::date - interval '18 years')::date) <= 1) \
         on conflict do nothing",
    )
    .execute(pool)
    .await?;
    let flows = sqlx::query("delete from signin_flows where expires_at < now() - interval '1 day'")
        .execute(pool)
        .await?
        .rows_affected();
    let signup_sessions = sqlx::query(
        "delete from signup_sessions where expires_at < now() - interval '7 days' \
         or consumed_at < now() - interval '7 days'",
    )
    .execute(pool)
    .await?
    .rows_affected();
    Ok(SweepReport {
        flows,
        signup_sessions,
        signup_photos,
    })
}

/// Starts the sweep loop.
pub fn spawn(state: AppState) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(SWEEP_INTERVAL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            match run_once(&state.db).await {
                Ok(report) if report == SweepReport::default() => {}
                Ok(report) => {
                    tracing::debug!(
                        flows = report.flows,
                        signup_sessions = report.signup_sessions,
                        signup_photos = report.signup_photos,
                        "swept expired sign-in flows, sign-up sessions and sign-up photos"
                    );
                }
                Err(e) => tracing::warn!(error = %e, "sign-in sweep failed; will retry"),
            }
        }
    })
}
