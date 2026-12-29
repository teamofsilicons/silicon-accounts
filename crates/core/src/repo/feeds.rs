//! Event feeds: what an app's open connection carries, and how far each receiver is (migration
//! 0049). `GET /v1/events/stream` sends them and `POST /v1/events/ack` acknowledges them.
//!
//! The events of a feed are numbered in the order they were committed, so a single number says
//! what a receiver has: everything up to it.

use serde_json::Value;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::ApiResult;

/// How long sign-outs are kept: a little longer than an access token lives.
pub const SIGN_OUTS_KEPT_MINUTES: i32 = 45;
/// After how long without a connection the receivers of a feed are forgotten. A forgotten receiver
/// that comes back is a new one, and is told so (`reset`).
const SIGN_OUT_RECEIVERS_KEPT_DAYS: i32 = 1;
const OTHER_RECEIVERS_KEPT_DAYS: i32 = 30;

/// Which events a connection carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feed {
    /// The events of the app's stream subscription: the bodies its webhook would get.
    AccountEvents,
    /// Whose sign-ins at the app ended.
    SignOuts,
    /// What happened to work accounts, for Silicon Organizations.
    WorkEvents,
}

impl Feed {
    pub const ALL: [Feed; 3] = [Feed::AccountEvents, Feed::SignOuts, Feed::WorkEvents];

    pub fn as_str(self) -> &'static str {
        match self {
            Feed::AccountEvents => "account_events",
            Feed::SignOuts => "sign_outs",
            Feed::WorkEvents => "work_events",
        }
    }

    pub fn parse(name: &str) -> Option<Feed> {
        Feed::ALL.into_iter().find(|feed| feed.as_str() == name)
    }

    /// The number of the last event that was committed, of any app.
    async fn latest(self, conn: &mut PgConnection) -> ApiResult<i64> {
        let sql = match self {
            Feed::AccountEvents => {
                "select coalesce(max(cursor), 0) from webhook_events where cursor is not null"
            }
            Feed::SignOuts => {
                "select greatest(coalesce((select max(cursor) from sign_outs), 0), \
                                 coalesce((select max(cursor) from sign_out_cuts), 0))"
            }
            Feed::WorkEvents => "select coalesce(max(cursor), 0) from organization_work_events",
        };
        Ok(sqlx::query_scalar(sql).fetch_one(conn).await?)
    }
}

/// One event, as a connection sends it.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct FeedEvent {
    pub id: i64,
    #[sqlx(rename = "type")]
    pub event_type: String,
    pub data: Value,
}

/// The next events of an app after a number, oldest first.
pub async fn read(
    db: &PgPool,
    feed: Feed,
    app_id: &str,
    after: i64,
    types: Option<&[String]>,
    limit: i64,
) -> ApiResult<Vec<FeedEvent>> {
    let sql = match feed {
        Feed::AccountEvents => {
            "select e.cursor as id, e.type, e.payload as data from webhook_events e \
             where e.subscription_id = (select id from app_event_subscriptions where app_id = $1 and delivery = 'stream') \
               and e.cursor > $2 and e.identity_migrated_at is null and ($4::text[] is null or e.type = any($4)) \
             order by e.cursor limit $3"
        }
        Feed::SignOuts => {
            "select cursor as id, 'signed_out' as type, jsonb_build_object('account_uuid', account_uuid) as data \
             from sign_outs where app_id = $1 and cursor > $2 and ($4::text[] is null or 'signed_out' = any($4)) \
             order by cursor limit $3"
        }
        Feed::WorkEvents => {
            "select cursor as id, kind as type, jsonb_build_object('cursor',cursor,'event_id',event_id,'org_id',org_id,\
                    'account_uuid',account_uuid,'actor_id',actor_id,'app_id',app_id,'kind',kind,'details',details,'occurred_at',occurred_at) as data \
             from organization_work_events where $1 = 'silicon-organizations' and cursor > $2 and ($4::text[] is null or kind = any($4)) \
             order by cursor limit $3"
        }
    };
    Ok(sqlx::query_as(sql)
        .bind(app_id)
        .bind(after)
        .bind(limit)
        .bind(types)
        .fetch_all(db)
        .await?)
}

/// Where a connection starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Start {
    /// It gets the events after this one.
    pub after: i64,
    /// Events up to there may be missing: the receiver is new, or was away for too long.
    pub reset: bool,
}

/// Gives a receiver to a new connection, whose number is `connection`. `after` is where a receiver
/// starts that isn't known yet.
pub async fn connect(
    db: &PgPool,
    feed: Feed,
    app_id: &str,
    receiver: &str,
    connection: Uuid,
    after: Option<i64>,
) -> ApiResult<Start> {
    let mut tx = db.begin().await?;
    let acked: Option<i64> = sqlx::query_scalar(
        "insert into event_receivers (app_id, feed, receiver, connection, acked) values ($1, $2, $3, $4, $5) \
         on conflict (app_id, feed, receiver) do update set connection = excluded.connection, seen_at = now(), \
            acked = coalesce(event_receivers.acked, excluded.acked) \
         returning acked",
    )
    .bind(app_id)
    .bind(feed.as_str())
    .bind(receiver)
    .bind(connection)
    .bind(after)
    .fetch_one(&mut *tx)
    .await?;
    let cut = cut(&mut tx, feed, app_id).await?;
    let latest = feed.latest(&mut tx).await?;
    let start = match acked {
        // Beyond the last event: the database was put back to an earlier state.
        Some(acked) if acked >= cut && acked <= latest => Start {
            after: acked,
            reset: false,
        },
        _ => {
            forget_position(&mut tx, feed, app_id, receiver).await?;
            Start {
                after: latest,
                reset: true,
            }
        }
    };
    announce(&mut tx, feed, app_id, receiver).await?;
    tx.commit().await?;
    Ok(start)
}

/// Starts a receiver over whose events were deleted while it was connected and didn't acknowledge
/// them. Returns where it goes on.
pub async fn start_over(db: &PgPool, feed: Feed, app_id: &str, receiver: &str) -> ApiResult<i64> {
    let mut tx = db.begin().await?;
    forget_position(&mut tx, feed, app_id, receiver).await?;
    let latest = feed.latest(&mut tx).await?;
    tx.commit().await?;
    Ok(latest)
}

async fn forget_position(
    conn: &mut PgConnection,
    feed: Feed,
    app_id: &str,
    receiver: &str,
) -> ApiResult<()> {
    sqlx::query(
        "update event_receivers set acked = null where app_id = $1 and feed = $2 and receiver = $3",
    )
    .bind(app_id)
    .bind(feed.as_str())
    .bind(receiver)
    .execute(conn)
    .await?;
    Ok(())
}

/// The highest number of the app's events that were deleted.
async fn cut(conn: &mut PgConnection, feed: Feed, app_id: &str) -> ApiResult<i64> {
    if feed != Feed::SignOuts {
        return Ok(0);
    }
    Ok(
        sqlx::query_scalar("select cursor from sign_out_cuts where app_id = $1")
            .bind(app_id)
            .fetch_optional(conn)
            .await?
            .unwrap_or(0),
    )
}

/// What the database knows about a receiver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Receiver {
    pub connection: Uuid,
    pub acked: Option<i64>,
    /// See [`cut`].
    pub cut: i64,
}

pub async fn receiver(
    db: &PgPool,
    feed: Feed,
    app_id: &str,
    receiver: &str,
) -> ApiResult<Option<Receiver>> {
    let mut conn = db.acquire().await?;
    let row: Option<(Uuid, Option<i64>)> = sqlx::query_as(
        "select connection, acked from event_receivers where app_id = $1 and feed = $2 and receiver = $3",
    )
    .bind(app_id)
    .bind(feed.as_str())
    .bind(receiver)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((connection, acked)) = row else {
        return Ok(None);
    };
    Ok(Some(Receiver {
        connection,
        acked,
        cut: cut(&mut conn, feed, app_id).await?,
    }))
}

/// What came of an acknowledgement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acked {
    Done,
    /// There is no such receiver (any more).
    UnknownReceiver,
    /// No event has that number yet.
    UnknownEvent,
}

/// Notes that a receiver has every event up to `id`.
pub async fn acknowledge(
    db: &PgPool,
    feed: Feed,
    app_id: &str,
    receiver: &str,
    id: i64,
) -> ApiResult<Acked> {
    let mut tx = db.begin().await?;
    if id < 0 || id > feed.latest(&mut tx).await? {
        return Ok(Acked::UnknownEvent);
    }
    let known = sqlx::query(
        "update event_receivers set acked = greatest(acked, $4), seen_at = now() \
         where app_id = $1 and feed = $2 and receiver = $3",
    )
    .bind(app_id)
    .bind(feed.as_str())
    .bind(receiver)
    .bind(id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if known == 0 {
        return Ok(Acked::UnknownReceiver);
    }
    announce(&mut tx, feed, app_id, receiver).await?;
    tx.commit().await?;
    Ok(Acked::Done)
}

/// Tells the server that has the receiver's connection, whichever it is, what is stored now.
async fn announce(
    conn: &mut PgConnection,
    feed: Feed,
    app_id: &str,
    receiver: &str,
) -> ApiResult<()> {
    sqlx::query(
        "select pg_notify('accounts_receivers', concat_ws(' ', feed, app_id, receiver, connection, acked)) \
         from event_receivers where app_id = $1 and feed = $2 and receiver = $3",
    )
    .bind(app_id)
    .bind(feed.as_str())
    .bind(receiver)
    .execute(conn)
    .await?;
    Ok(())
}

/// Deletes old sign-outs, noting how far, and forgets receivers that stayed away. Returns how many
/// sign-outs went.
pub async fn sweep(db: &PgPool) -> ApiResult<u64> {
    let mut tx = db.begin().await?;
    let deleted: i64 = sqlx::query_scalar(
        "with gone as (delete from sign_outs where ended_at < now() - make_interval(mins => $1) returning app_id, cursor), \
              cuts as (insert into sign_out_cuts (app_id, cursor) select app_id, max(cursor) from gone group by app_id \
                       on conflict (app_id) do update set cursor = greatest(sign_out_cuts.cursor, excluded.cursor)) \
         select count(*) from gone",
    )
    .bind(SIGN_OUTS_KEPT_MINUTES)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "delete from event_receivers \
         where seen_at < now() - make_interval(days => case when feed = 'sign_outs' then $1 else $2 end)",
    )
    .bind(SIGN_OUT_RECEIVERS_KEPT_DAYS)
    .bind(OTHER_RECEIVERS_KEPT_DAYS)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(deleted.unsigned_abs())
}
