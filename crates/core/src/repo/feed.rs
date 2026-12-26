//! The counting that event feeds are read in (migration 0047).
//!
//! `webhook_events.tx_id` is Postgres' own transaction number, so it means something only together
//! with the database server that gave it out. `webhook_feed.era` counts those servers.

use sqlx::PgPool;

/// True when the current era has a number this Postgres hasn't given out yet, so another one did.
/// On the same server every visible row is older than the next number, also after a restart.
const COUNTED_ELSEWHERE: &str = "select exists(select 1 from webhook_events \
     where feed_era = (select era from webhook_feed) and tx_id >= pg_snapshot_xmax(pg_current_snapshot()))";

/// Starts a new era when the data moved to another Postgres, and returns it. Call it before the
/// first request is answered and before the first event is written. It changes nothing on the
/// server the last event was written on, and copies that start together start one era.
pub async fn notice_move(pool: &PgPool) -> Result<Option<i32>, sqlx::Error> {
    if !sqlx::query_scalar::<_, bool>(COUNTED_ELSEWHERE)
        .fetch_one(pool)
        .await?
    {
        return Ok(None);
    }
    let mut tx = pool.begin().await?;
    // Nobody writes events until the new default is there. Copies that start together wait here,
    // and all but the first find nothing to do.
    sqlx::query("lock table webhook_events in access exclusive mode")
        .execute(&mut *tx)
        .await?;
    if !sqlx::query_scalar::<_, bool>(COUNTED_ELSEWHERE)
        .fetch_one(&mut *tx)
        .await?
    {
        return Ok(None);
    }
    let era: i32 = sqlx::query_scalar("update webhook_feed set era = era + 1 returning era")
        .fetch_one(&mut *tx)
        .await?;
    // An older version of the server may have run here first: its events have low numbers in the
    // last era. They happened after everything that came along, which tells them apart.
    sqlx::query(
        "update webhook_events set feed_era = $1 where feed_era = $1 - 1 \
           and tx_id < pg_snapshot_xmax(pg_current_snapshot()) \
           and occurred_at > (select max(occurred_at) from webhook_events where feed_era = $1 - 1 \
                                and tx_id >= pg_snapshot_xmax(pg_current_snapshot()))",
    )
    .bind(era)
    .execute(&mut *tx)
    .await?;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "alter table webhook_events alter column feed_era set default {era}"
    )))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(era))
}
