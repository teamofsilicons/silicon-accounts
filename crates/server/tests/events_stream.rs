//! `GET /v1/events/stream` through the whole router: apps (stream subscriptions), Silicons,
//! custodians and waiting Silicons; resume, filters, limits and every way a stream ends.

use std::time::Duration;

use accounts_core::events::ping_subscription;
use accounts_core::repo::subscriptions::{self, Subscription};
use accounts_core::test_support::{Req, Resp, TestContext, TestDb, call};
use accounts_server::routes::events::{StreamHub, Timing};
use accounts_server::{Policy, build_router_with_streams};
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt as _;
use serde_json::{Value, json};
use sqlx::{Connection as _, PgConnection, PgPool};
use tower::ServiceExt as _;

const WAIT: Duration = Duration::from_secs(15);

fn fast() -> Timing {
    Timing {
        poll: Duration::from_millis(50),
        heartbeat: Duration::from_millis(300),
        recheck: Duration::from_millis(100),
        max_duration: Duration::from_secs(60),
    }
}

fn router(ctx: &TestContext, hub: &StreamHub) -> Router {
    build_router_with_streams(ctx.state.clone(), Policy::default(), hub.clone())
}

async fn send(ctx: &TestContext, req: Req) -> Resp {
    call(accounts_server::build_router(ctx.state.clone()), req).await
}

/// One SSE frame.
#[derive(Debug, Default, Clone)]
struct Frame {
    id: Option<String>,
    event: Option<String>,
    data: Option<String>,
    comments: Vec<String>,
    retry: Option<u64>,
}

impl Frame {
    fn json(&self) -> Value {
        serde_json::from_str(self.data.as_deref().unwrap_or("null")).expect("data is JSON")
    }
}

struct Stream {
    status: StatusCode,
    headers: HeaderMap,
    body: Body,
    buf: String,
    ended: bool,
}

/// Opens a stream (status and headers; read frames with [`Stream::frame`]).
async fn open(router: Router, req: Req) -> Stream {
    let mut builder = Request::builder().method(req.method).uri(req.uri);
    for (k, v) in &req.headers {
        builder = builder.header(k, v);
    }
    let response = router
        .oneshot(builder.body(Body::empty()).expect("request"))
        .await
        .unwrap_or_else(|e| match e {});
    Stream {
        status: response.status(),
        headers: response.headers().clone(),
        body: response.into_body(),
        buf: String::new(),
        ended: false,
    }
}

impl Stream {
    async fn error(self) -> Value {
        let bytes = self.body.collect().await.expect("body").to_bytes();
        serde_json::from_slice(&bytes).expect("error JSON")
    }

    /// The next frame, `None` once the stream ended.
    async fn frame(&mut self) -> Option<Frame> {
        loop {
            if let Some(at) = self.buf.find("\n\n") {
                let raw: String = self.buf.drain(..at + 2).collect();
                let mut f = Frame::default();
                for line in raw.lines() {
                    if let Some(c) = line.strip_prefix(':') {
                        f.comments.push(c.trim().to_string());
                    } else if let Some((k, v)) = line.split_once(':') {
                        let v = v.strip_prefix(' ').unwrap_or(v).to_string();
                        match k {
                            "id" => f.id = Some(v),
                            "event" => f.event = Some(v),
                            "data" => f.data = Some(v),
                            "retry" => f.retry = v.parse().ok(),
                            _ => {}
                        }
                    }
                }
                return Some(f);
            }
            if self.ended {
                return None;
            }
            let next = tokio::time::timeout(WAIT, self.body.frame())
                .await
                .expect("the stream stayed silent for too long");
            match next {
                Some(Ok(frame)) => {
                    if let Ok(data) = frame.into_data() {
                        self.buf.push_str(std::str::from_utf8(&data).expect("utf8"));
                    }
                }
                Some(Err(e)) => panic!("stream error: {e}"),
                None => self.ended = true,
            }
        }
    }

    /// The next frame that is an event (skips the greeting and heartbeats).
    async fn event(&mut self) -> Frame {
        loop {
            let f = self.frame().await.expect("the stream ended");
            if f.event.is_some() {
                return f;
            }
        }
    }
}

async fn token(ctx: &TestContext, account: &accounts_core::models::Account) -> String {
    ctx.first_party_tokens(account).await.access_token
}

#[tokio::test]
async fn an_app_streams_its_subscription_and_resumes() {
    let ctx = TestContext::new().await;
    let hub = StreamHub::with_timing(fast());
    let (app, secret) = ctx.app("streamer").await;
    let carbon = ctx.carbon().await;
    ctx.membership(
        &app.app_id,
        &carbon.uuid,
        &[accounts_core::models::Scope::Profile],
    )
    .await;
    let carbon_token = token(&ctx, &carbon).await;
    let stream_req = || Req::get("/v1/events/stream").basic(&app.app_id, &secret);

    // No stream subscription yet.
    let s = open(router(&ctx, &hub), stream_req()).await;
    assert_eq!(s.status, 409);
    let e = s.error().await;
    assert_eq!(e["error"]["code"], "stream_subscription_required");
    assert!(
        e["error"]["hint"]
            .as_str()
            .is_some_and(|h| h.contains("subscriptions"))
    );

    let r = send(
        &ctx,
        Req::post(&format!("/v1/apps/{}/subscriptions", app.app_id))
            .basic(&app.app_id, &secret)
            .json(json!({"delivery": "stream", "updates": ["id_change", "display_name_change"]})),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.json);
    let sub_id = r.json["id"].as_str().expect("id").to_string();

    let mut s = open(router(&ctx, &hub), stream_req()).await;
    assert_eq!(s.status, 200);
    assert_eq!(s.headers["content-type"], "text/event-stream");
    assert_eq!(s.headers["cache-control"], "no-store");
    assert_eq!(s.headers["accounts-version"], "2026-10-01");
    let hello = s.frame().await.expect("greeting");
    assert_eq!(hello.retry, Some(5000));
    assert_eq!(hello.comments, vec!["connected"]);
    assert_eq!(hub.open_streams(), 1);

    // A display name change arrives with the webhook body.
    let r = send(
        &ctx,
        Req::patch("/v1/me")
            .bearer(&carbon_token)
            .json(json!({"display_name": "Ada Streamed"})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.json);
    let first = s.event().await;
    assert_eq!(first.event.as_deref(), Some("account.updated"));
    let body = first.json();
    assert_eq!(body["type"], "account.updated");
    assert_eq!(body["app_id"], app.app_id.as_str());
    assert_eq!(body["event_id"].as_str(), first.id.as_deref());
    assert_eq!(body["data"]["changed"], json!(["display_name"]));
    assert_eq!(body["data"]["account"]["display_name"], "Ada Streamed");

    // A timezone change is not picked, an id change is: the next event is the id change.
    let r = send(
        &ctx,
        Req::patch("/v1/me")
            .bearer(&carbon_token)
            .json(json!({"timezone": "Europe/London"})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.json);
    let new_id = format!("c:streamed-{}", accounts_core::test_support::rand_suffix());
    let r = send(
        &ctx,
        Req::post("/v1/me/id")
            .bearer(&carbon_token)
            .json(json!({"id": new_id})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.json);
    let second = s.event().await;
    assert_eq!(second.event.as_deref(), Some("account.id_changed"));
    assert_eq!(second.json()["data"]["new_id"], new_id.as_str());

    // A test ping on the subscription.
    let r = send(
        &ctx,
        Req::post(&format!(
            "/v1/apps/{}/subscriptions/{sub_id}/test",
            app.app_id
        ))
        .basic(&app.app_id, &secret),
    )
    .await;
    assert_eq!(r.status, 202, "{}", r.json);
    let ping = s.event().await;
    assert_eq!(ping.event.as_deref(), Some("ping"));
    assert_eq!(ping.id.as_deref(), r.json["event_id"].as_str());

    // Resume after the first event: the rest arrives again, in order.
    let mut resumed = open(
        router(&ctx, &hub),
        stream_req().header("last-event-id", first.id.as_deref().expect("id")),
    )
    .await;
    assert_eq!(resumed.status, 200);
    assert_eq!(resumed.event().await.id, second.id);
    assert_eq!(resumed.event().await.id, ping.id);
    // ?after= does the same, and types= filters.
    let mut filtered = open(
        router(&ctx, &hub),
        Req::get(&format!(
            "/v1/events/stream?after={}&types=ping",
            first.id.as_deref().expect("id")
        ))
        .basic(&app.app_id, &secret),
    )
    .await;
    assert_eq!(filtered.status, 200);
    assert_eq!(filtered.event().await.id, ping.id);
    assert_eq!(hub.open_streams(), 3);

    // Cursors must belong to this feed; types must be app event types.
    for (query, code) in [
        (
            "?after=0199aaaa-0000-7000-8000-000000000000",
            "unknown_event_id",
        ),
        ("?after=nope", "unknown_event_id"),
        ("?types=silicon.updated", "invalid_query"),
    ] {
        let s = open(
            router(&ctx, &hub),
            Req::get(&format!("/v1/events/stream{query}")).basic(&app.app_id, &secret),
        )
        .await;
        assert_eq!(s.status, 400, "{query}");
        assert_eq!(s.error().await["error"]["code"], code, "{query}");
    }

    // Deleting the subscription ends its streams.
    let r = send(
        &ctx,
        Req::delete(&format!("/v1/apps/{}/subscriptions/{sub_id}", app.app_id))
            .basic(&app.app_id, &secret),
    )
    .await;
    assert_eq!(r.status, 204);
    let closed = s.event().await;
    assert_eq!(closed.event.as_deref(), Some("stream.closed"));
    assert_eq!(closed.json()["reason"], "subscription_deleted");
    assert!(closed.id.is_none(), "control frames carry no id");
    assert!(s.frame().await.is_none(), "the stream ended");
    drop(s);
    drop(resumed);
    drop(filtered);
    assert_eq!(hub.open_streams(), 0, "permits are freed");
}

/// What a dump looks like in the Postgres it was restored into: the stored transaction numbers are
/// far above the ones given out here. (deploy/pods/two-copies.sh does it with a real dump.)
async fn move_to_another_postgres(ctx: &TestContext) {
    sqlx::query(
        "update webhook_events set tx_id = (tx_id::text::bigint + 1000000000)::text::xid8, \
                occurred_at = occurred_at - interval '1 hour'",
    )
    .execute(&ctx.state.db)
    .await
    .expect("moved");
}

#[tokio::test]
async fn a_stream_goes_on_after_the_database_moved() {
    use accounts_core::repo::feed::notice_move;
    let ctx = TestContext::new().await;
    let db = &ctx.state.db;
    let hub = StreamHub::with_timing(fast());
    let (app, secret) = ctx.app("mover").await;
    let r = send(
        &ctx,
        Req::post(&format!("/v1/apps/{}/subscriptions", app.app_id))
            .basic(&app.app_id, &secret)
            .json(json!({"delivery": "stream"})),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.json);
    let path = format!(
        "/v1/apps/{}/subscriptions/{}/test",
        app.app_id,
        r.json["id"].as_str().expect("id")
    );
    let ping = || async {
        let r = send(&ctx, Req::post(&path).basic(&app.app_id, &secret)).await;
        assert_eq!(r.status, 202, "{}", r.json);
        r.json["event_id"].as_str().expect("event id").to_string()
    };
    let stream_after = |id: &str| {
        open(
            router(&ctx, &hub),
            Req::get("/v1/events/stream")
                .basic(&app.app_id, &secret)
                .header("last-event-id", id),
        )
    };
    let mut sent = vec![ping().await, ping().await, ping().await];
    assert_eq!(notice_move(db).await.expect("check"), None, "nothing moved");

    move_to_another_postgres(&ctx).await;
    // An older version of the server ran here before the new one: its event has a low number.
    sent.push(ping().await);
    // Reading by the number alone, as before migration 0047, finds none of the three missed events.
    let by_number: i64 = sqlx::query_scalar(
        "select count(*) from webhook_events e where e.tx_id < pg_snapshot_xmin(pg_current_snapshot()) \
         and (e.tx_id, e.event_id) > (select tx_id, event_id from webhook_events where event_id = $1::uuid)",
    )
    .bind(&sent[0])
    .fetch_one(db)
    .await
    .expect("count");
    assert_eq!(by_number, 0);

    // Two copies start at once: one new era.
    let (a, b) = tokio::join!(notice_move(db), notice_move(db));
    let mut eras = [a.expect("check"), b.expect("check")];
    eras.sort();
    assert_eq!(eras, [None, Some(1)]);
    // An app that comes back gets all it missed, in order, and then what happens next.
    let mut s = stream_after(&sent[0]).await;
    assert_eq!(s.status, 200);
    for id in &sent[1..] {
        assert_eq!(s.event().await.id.as_ref(), Some(id));
    }
    sent.push(ping().await);
    assert_eq!(s.event().await.id.as_ref(), sent.last());
    // A stream that starts without a position gets only what is new.
    let mut fresh = open(
        router(&ctx, &hub),
        Req::get("/v1/events/stream").basic(&app.app_id, &secret),
    )
    .await;
    sent.push(ping().await);
    assert_eq!(fresh.event().await.id.as_ref(), sent.last());
    assert_eq!(s.event().await.id.as_ref(), sent.last());

    // Every other start changes nothing.
    assert_eq!(notice_move(db).await.expect("check"), None);

    // A second move works the same.
    move_to_another_postgres(&ctx).await;
    assert_eq!(notice_move(db).await.expect("check"), Some(2));
    sent.push(ping().await);
    let mut s = stream_after(&sent[2]).await;
    for id in &sent[3..] {
        assert_eq!(s.event().await.id.as_ref(), Some(id));
    }
}

/// An app with a stream subscription. From here on the service has a normal database user, as in
/// production: it is told nothing about the transactions of other users' sessions.
async fn streaming_app(ctx: &mut TestContext) -> (String, String, Subscription) {
    let (app, secret) = ctx.app("streamer").await;
    let r = send(
        ctx,
        Req::post(&format!("/v1/apps/{}/subscriptions", app.app_id))
            .basic(&app.app_id, &secret)
            .json(json!({"delivery": "stream"})),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.json);
    let id = r.json["id"].as_str().and_then(|id| id.parse().ok());
    let subscription = subscriptions::get(&mut *ctx.conn().await, &app.app_id, id.expect("id"))
        .await
        .expect("subscription")
        .expect("found");
    // A role every Postgres has, without a right to see statistics: nothing to clean up.
    ctx.exec(
        "grant usage on schema public to pg_signal_backend; \
         grant all on all tables in schema public to pg_signal_backend; \
         grant all on all sequences in schema public to pg_signal_backend",
    )
    .await;
    ctx.state.db = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("set role pg_signal_backend")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect(&ctx.db.url)
        .await
        .expect("a pool of a normal user");
    (app.app_id, secret, subscription)
}

/// Records one event in a transaction of its own.
async fn ping(pool: &PgPool, subscription: &Subscription) -> String {
    let mut conn = pool.acquire().await.expect("connection");
    let (id, _) = ping_subscription(&mut conn, subscription)
        .await
        .expect("ping");
    id.to_string()
}

/// Gives the transaction its number, which it otherwise gets with the first change.
async fn number(conn: &mut PgConnection) {
    sqlx::query("select pg_current_xact_id()")
        .execute(conn)
        .await
        .expect("number");
}

/// True when some running transaction of the server is older than the event.
async fn older_one_runs(pool: &PgPool, event: &str) -> bool {
    sqlx::query_scalar(
        "select tx_id >= pg_snapshot_xmin(pg_current_snapshot()) from webhook_events where event_id = $1::uuid",
    )
    .bind(event)
    .fetch_one(pool)
    .await
    .expect("event")
}

#[tokio::test]
async fn another_databases_transaction_holds_no_event_back() {
    let mut ctx = TestContext::new().await;
    let (app, secret, subscription) = streaming_app(&mut ctx).await;
    let hub = StreamHub::with_timing(fast());
    let stream = || {
        open(
            router(&ctx, &hub),
            Req::get("/v1/events/stream").basic(&app, &secret),
        )
    };
    // A long import next door, on the same server.
    let neighbour = TestDb::empty().await;
    let mut import = neighbour.pool.begin().await.expect("import");
    number(&mut import).await;

    let mut s = stream().await;
    assert_eq!(s.status, 200);
    let mut sent = Vec::new();
    for _ in 0..3 {
        sent.push(ping(&ctx.state.db, &subscription).await);
        assert_eq!(s.event().await.id.as_ref(), sent.last());
    }
    // A stream that opens now starts with what is new, not with what happened since the import began.
    let mut fresh = stream().await;
    sent.push(ping(&ctx.state.db, &subscription).await);
    assert_eq!(fresh.event().await.id.as_ref(), sent.last());
    assert_eq!(s.event().await.id.as_ref(), sent.last());
    assert!(
        older_one_runs(&ctx.db.pool, &sent[0]).await,
        "the import still runs"
    );
    import.rollback().await.expect("the import ends");
}

#[tokio::test]
async fn an_event_that_commits_late_comes_first() {
    let mut ctx = TestContext::new().await;
    let (app, secret, subscription) = streaming_app(&mut ctx).await;
    let hub = StreamHub::with_timing(fast());
    let neighbour = TestDb::empty().await;
    let mut import = neighbour.pool.begin().await.expect("import");
    number(&mut import).await;
    let stream = || {
        open(
            router(&ctx, &hub),
            Req::get("/v1/events/stream").basic(&app, &secret),
        )
    };
    let mut before = stream().await;
    assert_eq!(before.status, 200);

    // Another user's transaction in our database: it has a number, and no event yet.
    let mut late = ctx.db.pool.begin().await.expect("late");
    number(&mut late).await;
    let mut meanwhile = stream().await;
    let quick = ping(&ctx.state.db, &subscription).await;
    for s in [&mut before, &mut meanwhile] {
        let early = tokio::time::timeout(Duration::from_secs(1), s.event()).await;
        assert!(early.is_err(), "sent before an older one: {early:?}");
    }
    let (first, _) = ping_subscription(&mut late, &subscription)
        .await
        .expect("late event");
    late.commit().await.expect("commit");
    for s in [&mut before, &mut meanwhile] {
        assert_eq!(s.event().await.id, Some(first.to_string()));
        assert_eq!(s.event().await.id.as_ref(), Some(&quick));
    }
    assert!(older_one_runs(&ctx.db.pool, &quick).await);
}

/// Writers whose transactions overlap in every way, some of them without a commit, while other
/// transactions come and go next door: a stream that reads all the time gets every event once,
/// in the order of the feed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_writers_at_once_lose_no_event() {
    const WRITERS: u64 = 12;
    const EACH: u64 = 20;
    let mut ctx = TestContext::new().await;
    let (app, secret, subscription) = streaming_app(&mut ctx).await;
    let hub = StreamHub::with_timing(Timing {
        poll: Duration::from_millis(3),
        ..fast()
    });
    let neighbour = TestDb::empty().await;
    let mut s = open(
        router(&ctx, &hub),
        Req::get("/v1/events/stream").basic(&app, &secret),
    )
    .await;
    assert_eq!(s.status, 200);

    let next_door = tokio::spawn({
        let url = neighbour.url.clone();
        async move {
            let mut conn = PgConnection::connect(&url).await.expect("next door");
            loop {
                let mut tx = conn.begin().await.expect("begin");
                number(&mut tx).await;
                tokio::time::sleep(Duration::from_millis(40)).await;
                tx.commit().await.expect("commit");
            }
        }
    });
    let writers: Vec<_> = (0..WRITERS)
        .map(|w| {
            let (url, subscription) = (ctx.db.url.clone(), subscription.clone());
            tokio::spawn(async move {
                let mut conn = PgConnection::connect(&url).await.expect("writer");
                let mut kept = Vec::new();
                for n in 0..EACH {
                    let pause = |salt: u64| {
                        tokio::time::sleep(Duration::from_millis((w * 7 + n * 13 + salt) % 23))
                    };
                    let mut tx = conn.begin().await.expect("begin");
                    number(&mut tx).await;
                    pause(0).await;
                    let (id, _) = ping_subscription(&mut tx, &subscription)
                        .await
                        .expect("event");
                    pause(5).await;
                    if n % 5 == 4 {
                        tx.rollback().await.expect("rollback");
                    } else {
                        tx.commit().await.expect("commit");
                        kept.push(id.to_string());
                    }
                }
                kept
            })
        })
        .collect();
    let mut got = Vec::new();
    for _ in 0..WRITERS * EACH / 5 * 4 {
        got.push(s.event().await.id.expect("id"));
    }
    let mut kept = Vec::new();
    for writer in writers {
        kept.extend(writer.await.expect("writer"));
    }
    next_door.abort();
    let feed: Vec<String> = sqlx::query_scalar(
        "select event_id::text from webhook_events where subscription_id = $1 order by feed_era, tx_id, event_id",
    )
    .bind(subscription.id)
    .fetch_all(&ctx.db.pool)
    .await
    .expect("feed");
    assert_eq!(got, feed, "every event, in the order of the feed");
    kept.sort();
    got.sort();
    assert_eq!(got, kept, "exactly the events that were committed");
}

#[tokio::test]
async fn accounts_and_pending_requests_use_ting_instead_of_accounts_streams() {
    let ctx = TestContext::new().await;
    let hub = StreamHub::with_timing(fast());
    let carbon = ctx.carbon().await;
    let (silicon, _) = ctx.silicon(&carbon.uuid).await;
    let created = send(
        &ctx,
        Req::post("/v1/silicons").json(
            json!({"id": "si:pending-ting","display_name":"Pending","custodian":carbon.handle}),
        ),
    )
    .await;
    assert_eq!(created.status, 201, "{}", created.json);
    let cookie = ctx.browser_session(&carbon).await;
    for request in [
        Req::get("/v1/events/stream").bearer(&token(&ctx, &silicon).await),
        Req::get("/v1/events/stream").bearer(&token(&ctx, &carbon).await),
        Req::get("/v1/events/stream").bearer(created.json["request_token"].as_str().unwrap()),
        Req::get("/v1/events/stream").session(&ctx.state.settings, &cookie),
    ] {
        let r = open(router(&ctx, &hub), request).await;
        assert_eq!(r.status, 410);
        assert_eq!(
            r.error().await["error"]["code"],
            "silicon_notifications_moved"
        );
    }
    assert_eq!(hub.open_streams(), 0);
    let unauth = open(router(&ctx, &hub), Req::get("/v1/events/stream")).await;
    assert_eq!(unauth.status, 401);
}

#[tokio::test]
async fn streams_are_limited_and_end_cleanly() {
    let ctx = TestContext::new().await;
    let (app, secret) = ctx.app("limited").await;
    let subscription = send(
        &ctx,
        Req::post(&format!("/v1/apps/{}/subscriptions", app.app_id))
            .basic(&app.app_id, &secret)
            .json(json!({"delivery":"stream","updates":["id_change"]})),
    )
    .await;
    assert_eq!(subscription.status, 201, "{}", subscription.json);

    // Five per caller; the sixth is told when to come back.
    let hub = StreamHub::with_timing(fast());
    let mut open_streams = Vec::new();
    for _ in 0..5 {
        let s = open(
            router(&ctx, &hub),
            Req::get("/v1/events/stream").basic(&app.app_id, &secret),
        )
        .await;
        assert_eq!(s.status, 200);
        open_streams.push(s);
    }
    let s = open(
        router(&ctx, &hub),
        Req::get("/v1/events/stream").basic(&app.app_id, &secret),
    )
    .await;
    assert_eq!(s.status, 429);
    assert!(s.headers.get("retry-after").is_some());
    let e = s.error().await;
    assert_eq!(e["error"]["code"], "too_many_streams");
    assert!(e["error"]["details"]["retry_after_seconds"].is_u64());

    // Shutting down ends every stream with server_restarting and refuses new ones.
    hub.close_all();
    for s in &mut open_streams {
        let closed = s.event().await;
        assert_eq!(closed.json()["reason"], "server_restarting");
        assert!(s.frame().await.is_none());
    }
    let s = open(
        router(&ctx, &hub),
        Req::get("/v1/events/stream").basic(&app.app_id, &secret),
    )
    .await;
    assert_eq!(s.status, 503);
    assert!(s.headers.get("retry-after").is_some());

    // Streams last at most max_duration and send heartbeats while quiet.
    let short = StreamHub::with_timing(Timing {
        max_duration: Duration::from_millis(900),
        ..fast()
    });
    let mut s = open(
        router(&ctx, &short),
        Req::get("/v1/events/stream").basic(&app.app_id, &secret),
    )
    .await;
    let mut heartbeats = 0;
    let closed = loop {
        let f = s.frame().await.expect("frame");
        if f.comments.iter().any(|c| c == "heartbeat") {
            heartbeats += 1;
        }
        if f.event.is_some() {
            break f;
        }
    };
    assert!(heartbeats >= 1, "a quiet stream sends heartbeats");
    assert_eq!(closed.json()["reason"], "max_duration");
}

#[tokio::test]
async fn an_app_stream_outlives_a_database_outage() {
    let ctx = TestContext::new().await;
    let (app, secret) = ctx.app("outage").await;
    let subscription = send(
        &ctx,
        Req::post(&format!("/v1/apps/{}/subscriptions", app.app_id))
            .basic(&app.app_id, &secret)
            .json(json!({"delivery":"stream","updates":["id_change"]})),
    )
    .await;
    assert_eq!(subscription.status, 201, "{}", subscription.json);
    let hub = StreamHub::with_timing(Timing {
        max_duration: Duration::from_millis(900),
        ..fast()
    });
    let mut s = open(
        router(&ctx, &hub),
        Req::get("/v1/events/stream").basic(&app.app_id, &secret),
    )
    .await;
    assert_eq!(s.status, 200);
    // The next recheck finds no database.
    ctx.state.db.close().await;
    let closed = s.event().await;
    assert_eq!(
        closed.json()["reason"],
        "max_duration",
        "a database failure is not a revoked secret"
    );
}
