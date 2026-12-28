//! `GET /v1/internal/analytics`: how Silicon Accounts is doing, for Silicon Observatory only.
//!
//! Silicon Accounts records no telemetry, and this adds none. Every number is counted, at the moment
//! Observatory asks, from the history the service keeps anyway to do its work: accounts, sign-ins,
//! issued tokens and proofs, webhook deliveries and messages. The answer holds counts, app ids and
//! interface ids. It never holds an account, an address or anything a person typed.
//!
//! What is not in that history isn't here: a request that issues nothing (a profile read, a token
//! check) leaves no trace of who sent it. The load balancer counts those, by route.

use std::collections::BTreeMap;

use accounts_core::http::auth::AppAuth;
use accounts_core::http::{Json, Query};
use accounts_core::repo::rate_limit::{self, Limit};
use accounts_core::{ApiError, ApiResult, AppState};
use axum::extract::State;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use time::OffsetDateTime;

/// The one app that may read this.
pub const APP_ID: &str = "observatory";
/// The width of one histogram bar.
const BUCKET_SECONDS: i64 = 300;
const DEFAULT_HOURS: i64 = 72;
/// Short-lived tokens are deleted 7 days after they expired, so a longer window would miss some.
const MAX_HOURS: i64 = 168;
/// The busiest apps, interfaces and pairs that are listed one by one. The totals count all of them.
const LISTED: usize = 100;
/// A dashboard that refreshes needs few answers, and each one reads a lot.
const READS_PER_MINUTE: Limit = Limit::new(30, 60);

/// The bars of `histogram`, in the order the answer explains them.
const SERIES: [&str; 13] = [
    "signins",
    "signins_failed",
    "tokens_issued",
    "short_lived_tokens_issued",
    "proofs_issued",
    "interface_sessions",
    "interface_tokens_issued",
    "carbons_created",
    "silicons_created",
    "webhooks_created",
    "webhooks_failed",
    "messages_created",
    "messages_failed",
];

#[derive(Debug, Deserialize)]
pub struct Window {
    hours: Option<i64>,
}

/// Counts of one app or interface in the window: one total for each kind, and one bar for each bucket.
struct Activity {
    totals: BTreeMap<String, i64>,
    bars: Vec<i64>,
}

impl Activity {
    fn new(buckets: usize) -> Self {
        Self {
            totals: BTreeMap::new(),
            bars: vec![0; buckets],
        }
    }

    fn total(&self, what: &str) -> i64 {
        self.totals.get(what).copied().unwrap_or(0)
    }
}

/// `GET /v1/internal/analytics?hours=72`.
pub async fn read(
    State(state): State<AppState>,
    auth: AppAuth,
    Query(window): Query<Window>,
) -> ApiResult<Response> {
    if auth.app.app_id != APP_ID {
        return Err(ApiError::forbidden(
            "observatory_required",
            "Only Silicon Observatory may read the analytics of Silicon Accounts.",
        ));
    }
    let hours = window.hours.unwrap_or(DEFAULT_HOURS);
    if !(1..=MAX_HOURS).contains(&hours) {
        return Err(ApiError::unprocessable(
            "invalid_window",
            format!("'hours' must be from 1 to {MAX_HOURS}."),
        ));
    }
    rate_limit::enforce_pool(
        &state.db,
        &rate_limit::bucket("analytics:app", &auth.app.app_id),
        READS_PER_MINUTE,
        "reads of the analytics by this app",
    )
    .await?;

    // Whole bars only: the one that is still filling up would always look like a drop.
    let now = OffsetDateTime::now_utc();
    let end = now.unix_timestamp() / BUCKET_SECONDS * BUCKET_SECONDS;
    let start = end - hours * 3600;
    let (from, to) = (at(start)?, at(end)?);
    let buckets = usize::try_from(hours * 3600 / BUCKET_SECONDS).unwrap_or_default();

    // One moment for every number, and never a query that holds up the service.
    let mut tx = state.db.begin().await?;
    sqlx::query("set transaction isolation level repeatable read, read only")
        .execute(&mut *tx)
        .await?;
    sqlx::query("set local statement_timeout = '10s'")
        .execute(&mut *tx)
        .await?;

    let mut histogram: BTreeMap<&str, Vec<i64>> =
        SERIES.iter().map(|s| (*s, vec![0; buckets])).collect();
    let mut apps: BTreeMap<String, Activity> = BTreeMap::new();
    let mut interfaces: BTreeMap<String, Activity> = BTreeMap::new();
    for (sql, by) in [
        (APP_ACTIVITY, Some(&mut apps)),
        (INTERFACE_ACTIVITY, Some(&mut interfaces)),
        (SERVICE_ACTIVITY, None),
    ] {
        let rows: Vec<(Option<String>, String, bool, i64, i64)> = sqlx::query_as(sql)
            .bind(from)
            .bind(to)
            .bind(BUCKET_SECONDS)
            .fetch_all(&mut *tx)
            .await?;
        let mut by = by;
        for (id, what, in_bars, bucket, n) in rows {
            let Ok(bucket) = usize::try_from(bucket) else {
                continue;
            };
            if let Some(bar) = histogram
                .get_mut(what.as_str())
                .and_then(|bars| bars.get_mut(bucket))
            {
                *bar += n;
            }
            if let (Some(by), Some(id)) = (by.as_deref_mut(), id) {
                let one = by.entry(id).or_insert_with(|| Activity::new(buckets));
                *one.totals.entry(what).or_default() += n;
                if in_bars && let Some(bar) = one.bars.get_mut(bucket) {
                    *bar += n;
                }
            }
        }
    }

    let app_rows: Vec<(String, i64, i64)> = sqlx::query_as(APPS).fetch_all(&mut *tx).await?;
    let interface_rows: Vec<(String, i64)> = sqlx::query_as(INTERFACES).fetch_all(&mut *tx).await?;
    let mut body = json!({
        "generated_at": accounts_core::timefmt::format_rfc3339_ms(now),
        "window": {
            "from": accounts_core::timefmt::format_rfc3339_ms(from),
            "to": accounts_core::timefmt::format_rfc3339_ms(to),
            "bucket_seconds": BUCKET_SECONDS,
            "buckets": buckets,
        },
        "accounts": value(&mut tx, ACCOUNTS, None).await?,
        "signins": value(&mut tx, SIGNINS, Some((from, to))).await?,
        "cross_app": value(&mut tx, CROSS_APP, Some((from, to))).await?,
        "deliveries": value(&mut tx, DELIVERIES, Some((from, to))).await?,
    });
    tx.commit().await?;

    let nothing = Activity::new(buckets);
    body["totals"] = histogram
        .iter()
        .map(|(name, bars)| ((*name).to_string(), json!(bars.iter().sum::<i64>())))
        .collect::<Map<_, _>>()
        .into();
    body["totals"]["apps"] = json!(app_rows.len());
    body["totals"]["interfaces"] = json!(interface_rows.len());
    body["apps"] = busiest(app_rows.into_iter().map(|(app_id, users, signed_in)| {
        let a = apps.get(&app_id).unwrap_or(&nothing);
        let entry = json!({
            "app_id": app_id,
            "users": users,
            "signed_in_accounts": signed_in,
            "signins": a.total("signins"),
            "signins_failed": a.total("signins_failed"),
            "tokens_issued": a.total("tokens_issued"),
            "short_lived_tokens_issued": a.total("short_lived_tokens_issued"),
            "proofs_issued": a.total("proofs_issued"),
            "histogram": a.bars,
        });
        (a.bars.iter().sum(), users, entry)
    }));
    body["interfaces"] = busiest(interface_rows.into_iter().map(|(interface_id, live)| {
        let a = interfaces.get(&interface_id).unwrap_or(&nothing);
        let entry = json!({
            "interface_id": interface_id,
            "live_sessions": live,
            "sessions": a.total("interface_sessions"),
            "tokens_issued": a.total("interface_tokens_issued"),
            "app_tokens_issued": a.total("interface_app_tokens_issued"),
            "histogram": a.bars,
        });
        (a.bars.iter().sum(), live, entry)
    }));
    body["histogram"] = json!(histogram);

    let mut response = Json(body).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

fn at(unix: i64) -> ApiResult<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp(unix)
        .map_err(|e| ApiError::internal(format!("the analytics window: {e}")))
}

/// The entries with the most activity first, at most [`LISTED`]; equal ones by their second number.
fn busiest(entries: impl Iterator<Item = (i64, i64, Value)>) -> Value {
    let mut entries: Vec<_> = entries.collect();
    entries.sort_by_key(|(activity, size, _)| std::cmp::Reverse((*activity, *size)));
    entries.truncate(LISTED);
    entries.into_iter().map(|(_, _, entry)| entry).collect()
}

/// One query that answers one JSON value.
async fn value(
    conn: &mut PgConnection,
    sql: &'static str,
    window: Option<(OffsetDateTime, OffsetDateTime)>,
) -> ApiResult<Value> {
    let mut query = sqlx::query_scalar(sql);
    if let Some((from, to)) = window {
        query = query.bind(from).bind(to);
    }
    Ok(query.fetch_one(conn).await?)
}

// The three activity queries answer (id, what, counts for the id's own bars, bucket, how many).

/// By app. An app's bars count what Accounts issued to it: tokens, short-lived tokens and proofs. Each
/// is one request of the app. A sign-in ends in a token, so it is not counted twice.
const APP_ACTIVITY: &str = "\
    select id, what, what not like 'signins%', floor(extract(epoch from at - $1) / $3)::bigint, count(*) \
    from ( \
      select app_id as id, case outcome when 'failed' then 'signins_failed' else 'signins' end as what, at \
        from signin_history where at >= $1 and at < $2 \
      union all \
      select f.app_id, 'tokens_issued', r.created_at \
        from refresh_tokens r join token_families f on f.id = r.family_id \
        where r.created_at >= $1 and r.created_at < $2 \
      union all \
      select app_id, 'short_lived_tokens_issued', created_at \
        from short_lived_tokens where created_at >= $1 and created_at < $2 \
      union all \
      select f.issuing_app, 'proofs_issued', p.created_at \
        from proof_tokens p join proof_families f on f.id = p.family_id \
        where p.kind = 'access' and p.created_at >= $1 and p.created_at < $2 \
    ) e group by 1, 2, 3, 4";

/// By interface: the sessions people started there, the interface's own tokens, and the app tokens it
/// got for them. Those last ones are also in the app's `tokens_issued`.
const INTERFACE_ACTIVITY: &str = "\
    select id, what, what <> 'interface_sessions', floor(extract(epoch from at - $1) / $3)::bigint, count(*) \
    from ( \
      select interface_id as id, 'interface_sessions' as what, created_at as at \
        from interface_sessions where created_at >= $1 and created_at < $2 \
      union all \
      select s.interface_id, 'interface_tokens_issued', t.created_at \
        from interface_refresh_tokens t join interface_sessions s on s.id = t.session_id \
        where t.created_at >= $1 and t.created_at < $2 \
      union all \
      select s.interface_id, 'interface_app_tokens_issued', r.created_at \
        from refresh_tokens r \
        join interface_app_token_families i on i.family_id = r.family_id \
        join interface_sessions s on s.id = i.session_id \
        where r.created_at >= $1 and r.created_at < $2 \
    ) e group by 1, 2, 3, 4";

/// What belongs to no app or interface.
const SERVICE_ACTIVITY: &str = "\
    select null::text, what, false, floor(extract(epoch from at - $1) / $3)::bigint, count(*) \
    from ( \
      select kind || 's_created' as what, created_at as at \
        from accounts where created_at >= $1 and created_at < $2 \
      union all \
      select w, created_at from webhook_deliveries \
        cross join lateral unnest(array['webhooks_created', case status when 'failed' then 'webhooks_failed' end]) w \
        where w is not null and created_at >= $1 and created_at < $2 \
      union all \
      select w, created_at from outbound_messages \
        cross join lateral unnest(array['messages_created', case status when 'failed' then 'messages_failed' end]) w \
        where w is not null and created_at >= $1 and created_at < $2 \
    ) e group by 1, 2, 3, 4";

/// Every app that works: its active users, and how many accounts are signed in to it now.
const APPS: &str = "\
    select a.app_id, \
      (select count(*) from memberships m where m.app_id = a.app_id and m.status = 'active'), \
      (select count(distinct f.account_uuid) from token_families f \
        where f.app_id = a.app_id and f.revoked_at is null and f.expires_at > now()) \
    from apps a where a.status = 'active'";

/// Every interface, and how many sessions are open there now.
const INTERFACES: &str = "\
    select c.interface_id, \
      (select count(*) from interface_sessions s \
        where s.interface_id = c.interface_id and s.revoked_at is null and s.expires_at > now()) \
    from interface_auth_clients c";

/// Carbons and Silicons by status, and how many got or renewed a token lately. A signed-in app renews
/// its token every 30 minutes, so an hour is the shortest honest `now`.
const ACCOUNTS: &str = "\
    select jsonb_object_agg(k.name, counts.j || used.j) \
    from (values ('carbon', 'carbons'), ('silicon', 'silicons')) k (kind, name) \
    cross join lateral ( \
      select jsonb_build_object( \
        'active', count(*) filter (where status = 'active'), \
        'work', count(*) filter (where status = 'active' and org_id is not null), \
        'unclaimed', count(*) filter (where status = 'unclaimed'), \
        'pending_custodian', count(*) filter (where status = 'pending_custodian'), \
        'archived', count(*) filter (where status = 'archived'), \
        'deleted', count(*) filter (where status = 'deleted'), \
        'created_last_day', count(*) filter (where created_at > now() - interval '1 day'), \
        'created_last_7_days', count(*) filter (where created_at > now() - interval '7 days'), \
        'created_last_30_days', count(*) filter (where created_at > now() - interval '30 days')) as j \
      from accounts a where a.kind = k.kind \
    ) counts \
    cross join lateral ( \
      select jsonb_build_object( \
        'used_last_hour', count(*) filter (where last > now() - interval '1 hour'), \
        'used_last_day', count(*) filter (where last > now() - interval '1 day'), \
        'used_last_7_days', count(*) filter (where last > now() - interval '7 days'), \
        'used_last_30_days', count(*)) as j \
      from ( \
        select f.account_uuid, max(coalesce(f.last_used_at, f.created_at)) as last \
        from token_families f join accounts a on a.uuid = f.account_uuid \
        where a.kind = k.kind and coalesce(f.last_used_at, f.created_at) > now() - interval '30 days' \
        group by 1 \
      ) f \
    ) used";

/// Sign-ins in the window by method and outcome.
const SIGNINS: &str = "\
    select coalesce(jsonb_agg(jsonb_build_object('method', method, 'outcome', outcome, 'count', n) \
      order by n desc, method, outcome), '[]') \
    from (select method, outcome, count(*) as n from signin_history \
      where at >= $1 and at < $2 group by 1, 2) s";

/// Which app got a proof to call which other app. One proof can be used for many calls until it
/// expires, and one that names two apps is in two rows.
const CROSS_APP: &str = "\
    select coalesce(jsonb_agg(jsonb_build_object( \
      'from', issuing_app, 'to', audience, 'kind', kind, 'proofs', n) order by n desc, issuing_app, audience, kind), '[]') \
    from ( \
      select f.issuing_app, audience, f.kind, count(*) as n \
      from proof_tokens p join proof_families f on f.id = p.family_id \
      cross join lateral unnest(f.audiences) audience \
      where p.kind = 'access' and p.created_at >= $1 and p.created_at < $2 \
      group by 1, 2, 3 order by n desc, 1, 2, 3 limit 100 \
    ) c";

/// Webhooks and messages: what waits now, and how the ones created in the window went.
const DELIVERIES: &str = "\
    select jsonb_build_object( \
      'webhooks', (select jsonb_build_object( \
          'delivered', count(*) filter (where status = 'delivered'), \
          'failed', count(*) filter (where status = 'failed'), \
          'median_ms', percentile_disc(0.5) within group (order by ms), \
          'p95_ms', percentile_disc(0.95) within group (order by ms)) \
        from (select status, (extract(epoch from delivered_at - created_at) * 1000)::bigint as ms \
          from webhook_deliveries where created_at >= $1 and created_at < $2) w) \
        || (select jsonb_build_object('waiting', count(*), \
          'oldest_waiting_seconds', extract(epoch from now() - min(created_at))::bigint) \
          from webhook_deliveries where status = 'pending'), \
      'messages', (select jsonb_build_object( \
          'sent', count(*) filter (where status in ('sent', 'local')), \
          'failed', count(*) filter (where status = 'failed'), \
          'emails', count(*) filter (where channel = 'email'), \
          'texts', count(*) filter (where channel = 'sms'), \
          'median_ms', percentile_disc(0.5) within group (order by ms), \
          'p95_ms', percentile_disc(0.95) within group (order by ms)) \
        from (select status, channel, (extract(epoch from sent_at - created_at) * 1000)::bigint as ms \
          from outbound_messages where created_at >= $1 and created_at < $2) m) \
        || (select jsonb_build_object('waiting', count(*), \
          'oldest_waiting_seconds', extract(epoch from now() - min(created_at))::bigint) \
          from outbound_messages where status = 'pending'))";
