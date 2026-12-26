//! The counting that event feeds are read in (migration 0047), and how far they can be read.
//!
//! `webhook_events.tx_id` is Postgres' own transaction number, so it means something only together
//! with the database server that gave it out. `webhook_feed.era` counts those servers.

use sqlx::{PgConnection, PgPool};

use crate::error::{ApiError, ApiResult};

/// Up to where every transaction that can still write an event is finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settled {
    pub era: i32,
    /// The first transaction number of `era` that may still be running.
    pub below: u64,
}

/// `pg_snapshot_xmin` counts the running transactions of the whole server, so another database's
/// long import would hold back our feeds. This starts from the same complete list and leaves out
/// only the transactions that surely run in another database: a session of one holds the lock on
/// the number, or it was prepared in one. Everything else holds the feeds back, also a
/// transaction that got its number a moment ago and has no lock on it yet. A normal database user
/// sees all of this about every session (unlike `pg_stat_activity.backend_xid`).
///
/// One that ended while the locks were read has no lock any more either. So whoever is left is
/// asked last (`offset 0` keeps the order) whether it still runs: if not, the next statement sees
/// its events. The same goes for one that is left out by mistake, because its session ended and
/// another database's got the process id.
const SETTLED: &str = "select f.era, coalesce( \
       (select x from \
          (select x from pg_snapshot_xip(pg_current_snapshot()) as x \
           where not exists (select 1 from pg_locks l join pg_stat_activity a on a.pid = l.pid \
                             where l.locktype = 'transactionid' and l.transactionid = x::xid \
                               and l.mode = 'ExclusiveLock' and l.granted \
                               and a.datid <> (select oid from pg_database where datname = current_database())) \
             and not exists (select 1 from pg_prepared_xacts p \
                             where p.transaction = x::xid and p.database <> current_database()) \
           offset 0) as ours \
        where pg_xact_status(x) = 'in progress' order by x limit 1), \
       pg_snapshot_xmax(pg_current_snapshot()))::text \
     from webhook_feed f";

/// How far feeds can be read. Read the events with a later statement that has a snapshot of its
/// own: only then every event below the limit is visible. This looks through the locks of the
/// whole server, so ask only when an event waits.
pub async fn settled(conn: &mut PgConnection) -> ApiResult<Settled> {
    let (era, below): (i32, String) = sqlx::query_as(SETTLED).fetch_one(conn).await?;
    let below = below
        .parse()
        .map_err(|_| ApiError::internal(format!("unreadable transaction number '{below}'")))?;
    Ok(Settled { era, below })
}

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
