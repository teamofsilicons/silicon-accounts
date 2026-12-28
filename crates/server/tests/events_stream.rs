//! `GET /v1/events/stream` and `POST /v1/events/ack` through the whole router: what a receiver gets,
//! what it gets again, filters, limits and every way a stream ends. Which changes end a sign-in is in
//! `sign_outs.rs`.

use std::time::Duration;

use accounts_core::models::App;
use accounts_core::repo::feeds;
use accounts_core::signals::Signals;
use accounts_core::test_support::{Req, Resp, TestContext, call};
use accounts_server::routes::events::{MAX_STREAMS_PER_CALLER, StreamHub, Timing, WINDOW};
use accounts_server::{Policy, build_router_with_streams};
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt as _;
use serde_json::{Value, json};
use tower::ServiceExt as _;

const WAIT: Duration = Duration::from_secs(15);

fn fast() -> Timing {
    Timing {
        heartbeat: Duration::from_millis(300),
        resend: Duration::from_secs(10),
        deaf: Duration::from_millis(600),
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

    fn id(&self) -> i64 {
        let id = self.id.as_deref().expect("an id");
        id.parse().expect("a number")
    }

    /// The account of a `signed_out` event.
    fn account(&self) -> String {
        assert_eq!(self.event.as_deref(), Some("signed_out"), "{self:?}");
        self.json()["account_uuid"]
            .as_str()
            .expect("account")
            .into()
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

    /// The next `n` sign-outs: ids and accounts.
    async fn next(&mut self, n: usize) -> Vec<(i64, String)> {
        let mut all = vec![];
        while all.len() < n {
            let f = self.event().await;
            all.push((f.id(), f.account()));
        }
        all
    }

    /// Nothing but heartbeats for a while.
    async fn quiet(&mut self) {
        let next = tokio::time::timeout(Duration::from_millis(500), self.event()).await;
        assert!(next.is_err(), "unexpected {next:?}");
    }

    async fn closed(&mut self) -> String {
        let f = self.event().await;
        assert_eq!(f.event.as_deref(), Some("stream.closed"), "{f:?}");
        assert!(f.id.is_none(), "control frames carry no id");
        assert!(self.frame().await.is_none(), "the stream ended");
        f.json()["reason"].as_str().expect("reason").into()
    }
}

/// Opens a feed of an app. `query` goes on after the feed's name.
async fn feed(ctx: &TestContext, hub: &StreamHub, app: &(App, String), query: &str) -> Stream {
    let path = format!("/v1/events/stream?feed={query}");
    open(
        router(ctx, hub),
        Req::get(&path).basic(&app.0.app_id, &app.1),
    )
    .await
}

/// Opens the sign-outs of an app for a receiver, and reads up to `ready`. The first element says
/// whether it began with a reset.
async fn sign_outs(
    ctx: &TestContext,
    hub: &StreamHub,
    app: &(App, String),
    receiver: &str,
) -> (Stream, bool, Vec<String>) {
    let mut s = feed(ctx, hub, app, &format!("sign_outs&receiver={receiver}")).await;
    assert_eq!(s.status, 200);
    let (mut reset, mut accounts) = (false, vec![]);
    loop {
        let f = s.event().await;
        match f.event.as_deref() {
            Some("ready") => return (s, reset, accounts),
            Some("reset") => {
                assert!(accounts.is_empty(), "a reset comes first");
                reset = true;
                let id = f.id();
                assert_eq!(ack(ctx, app, "sign_outs", receiver, id).await.status, 204);
            }
            _ => accounts.push(f.account()),
        }
    }
}

/// An account's sign-in at the app ends. (That every way of ending one does this: `sign_outs.rs`.)
fn ended(app: &(App, String), account: &str) -> String {
    let app_id = &app.0.app_id;
    format!("insert into sign_outs (app_id, account_uuid) values ('{app_id}', '{account}')")
}

async fn ack(ctx: &TestContext, app: &(App, String), feed: &str, receiver: &str, id: i64) -> Resp {
    let body = json!({"feed": feed, "receiver": receiver, "id": id});
    let req = Req::post("/v1/events/ack").basic(&app.0.app_id, &app.1);
    send(ctx, req.json(body)).await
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
    let stream_req = || Req::get("/v1/events/stream?receiver=main").basic(&app.app_id, &secret);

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
    // A receiver that is new starts now, and is told so.
    let reset = s.event().await;
    assert_eq!(reset.event.as_deref(), Some("reset"));
    assert_eq!(s.event().await.event.as_deref(), Some("ready"));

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
    assert!(first.id() > reset.id());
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
    assert_eq!(ping.json()["event_id"], r.json["event_id"]);

    // After the first event is acknowledged, the next stream brings the rest, in order. The name
    // moves to it, and the one before ends.
    let app = (app.clone(), secret.clone());
    let done = ack(&ctx, &app, "account_events", "main", first.id()).await;
    assert_eq!(done.status, 204, "{}", done.json);
    let mut resumed = open(router(&ctx, &hub), stream_req()).await;
    assert_eq!(resumed.status, 200);
    assert_eq!(resumed.event().await.id, second.id);
    assert_eq!(resumed.event().await.id, ping.id);
    assert_eq!(resumed.event().await.event.as_deref(), Some("ready"));
    assert_eq!(s.closed().await, "replaced");
    drop(s);
    // A new receiver can say where it starts, and which types it wants.
    let query = format!(
        "account_events&receiver=pings&after={}&types=ping",
        first.id()
    );
    let mut filtered = feed(&ctx, &hub, &app, &query).await;
    assert_eq!(filtered.status, 200);
    assert_eq!(filtered.event().await.id, ping.id);
    assert_eq!(filtered.event().await.event.as_deref(), Some("ready"));
    assert_eq!(hub.open_streams(), 2);

    // Deleting the subscription ends its streams.
    let r = send(
        &ctx,
        Req::delete(&format!("/v1/apps/{}/subscriptions/{sub_id}", app.0.app_id))
            .basic(&app.0.app_id, &app.1),
    )
    .await;
    assert_eq!(r.status, 204);
    assert_eq!(resumed.closed().await, "subscription_deleted");
    assert_eq!(filtered.closed().await, "subscription_deleted");
    drop((resumed, filtered));
    assert_eq!(hub.open_streams(), 0, "permits are freed");
}

#[tokio::test]
async fn wrong_queries_are_refused() {
    let ctx = TestContext::new().await;
    let hub = StreamHub::with_timing(fast());
    let app = ctx.app("notes").await;
    for (query, status, code) in [
        ("sign_outs", 400, "invalid_receiver"),
        ("sign_outs&receiver=two%20words", 400, "invalid_receiver"),
        ("everything&receiver=main", 400, "invalid_query"),
        (
            "account_events&receiver=main&types=silicon.updated",
            400,
            "invalid_query",
        ),
        (
            "work_events&receiver=main",
            403,
            "organizations_service_required",
        ),
    ] {
        let s = feed(&ctx, &hub, &app, query).await;
        assert_eq!(s.status, status, "{query}");
        assert_eq!(s.error().await["error"]["code"], code, "{query}");
    }
    let (s, _, _) = sign_outs(&ctx, &hub, &app, "main").await;
    ctx.exec(&ended(&app, "ada")).await;
    let known = |receiver: &'static str, id| ack(&ctx, &app, "sign_outs", receiver, id);
    for (answer, status, code) in [
        (known("other", 1).await, 404, "receiver_not_found"),
        (known("", 1).await, 400, "invalid_receiver"),
        (known("main", 2).await, 422, "unknown_event_id"),
        (known("main", -1).await, 422, "unknown_event_id"),
    ] {
        assert_eq!(answer.status, status, "{}", answer.json);
        assert_eq!(answer.json["error"]["code"], code);
    }
    let r = ack(&ctx, &app, "work_events", "main", 1).await;
    assert_eq!(r.status, 403);
    let wrong = (app.0.clone(), "sa_app_wrong".to_string());
    assert_eq!(ack(&ctx, &wrong, "sign_outs", "main", 1).await.status, 401);
    drop(s);
}

#[tokio::test]
async fn a_receiver_that_was_away_gets_exactly_what_it_missed() {
    let ctx = TestContext::new().await;
    let hub = StreamHub::with_timing(fast());
    let app = ctx.app("notes").await;
    let other = ctx.app("mail").await;
    let (mut s, reset, _) = sign_outs(&ctx, &hub, &app, "copy-1").await;
    assert!(reset, "a new receiver may have missed something");
    ctx.exec(&ended(&app, "ada")).await;
    let ada = s.next(1).await;
    assert_eq!(ada[0].1, "ada");
    assert_eq!(
        ack(&ctx, &app, "sign_outs", "copy-1", ada[0].0)
            .await
            .status,
        204
    );
    drop(s);

    for account in ["bob", "cat", "ada", "dan"] {
        ctx.exec(&ended(&app, account)).await;
        ctx.exec(&ended(&other, "somebody else")).await;
    }
    let (mut s, reset, missed) = sign_outs(&ctx, &hub, &app, "copy-1").await;
    assert!(!reset);
    assert_eq!(missed, ["bob", "cat", "ada", "dan"]);
    ctx.exec(&ended(&app, "eve")).await;
    let eve = s.next(1).await;
    assert_eq!(eve[0].1, "eve");

    // It crashed before it acknowledged those: all again. An acknowledgement stands for all before.
    drop(s);
    let (s, _, missed) = sign_outs(&ctx, &hub, &app, "copy-1").await;
    assert_eq!(missed, ["bob", "cat", "ada", "dan", "eve"]);
    ack(&ctx, &app, "sign_outs", "copy-1", eve[0].0).await;
    // An older one that arrives late takes nothing back.
    ack(&ctx, &app, "sign_outs", "copy-1", ada[0].0).await;
    drop(s);
    let (_, reset, missed) = sign_outs(&ctx, &hub, &app, "copy-1").await;
    assert!(!reset && missed.is_empty(), "{missed:?}");
}

#[tokio::test]
async fn what_is_not_acknowledged_is_sent_again_and_later_each_time() {
    let ctx = TestContext::new().await;
    let hub = StreamHub::with_timing(Timing {
        resend: Duration::from_millis(400),
        ..fast()
    });
    let app = ctx.app("notes").await;
    let (mut s, _, _) = sign_outs(&ctx, &hub, &app, "main").await;
    ctx.exec(&ended(&app, "ada")).await;
    ctx.exec(&ended(&app, "bob")).await;
    let sent = s.next(2).await;
    let started = std::time::Instant::now();
    assert_eq!(s.next(2).await, sent, "the same ids");
    let first = started.elapsed();
    assert_eq!(s.next(2).await, sent);
    let second = started.elapsed() - first;
    assert!(first >= Duration::from_millis(300), "{first:?}");
    assert!(
        second > first + Duration::from_millis(200),
        "{second:?} after {first:?}"
    );
    // Half of it arrived: only the rest comes again.
    ack(&ctx, &app, "sign_outs", "main", sent[0].0).await;
    assert_eq!(s.next(1).await, sent[1..]);
    ack(&ctx, &app, "sign_outs", "main", sent[1].0).await;
    let quiet = tokio::time::timeout(Duration::from_millis(1500), s.event()).await;
    assert!(quiet.is_err(), "unexpected {quiet:?}");
}

#[tokio::test]
async fn receivers_are_independent_and_a_name_has_one_stream_on_all_servers() {
    let ctx = TestContext::new().await;
    let hub = StreamHub::with_timing(fast());
    let app = ctx.app("notes").await;
    let (mut one, _, _) = sign_outs(&ctx, &hub, &app, "copy-1").await;
    let (mut two, _, _) = sign_outs(&ctx, &hub, &app, "copy-2").await;
    ctx.exec(&ended(&app, "ada")).await;
    let ada = one.next(1).await;
    assert_eq!(two.next(1).await, ada);
    ack(&ctx, &app, "sign_outs", "copy-1", ada[0].0).await;
    drop((one, two));
    let (_one, _, missed) = sign_outs(&ctx, &hub, &app, "copy-1").await;
    assert!(missed.is_empty());
    let (mut two, _, missed) = sign_outs(&ctx, &hub, &app, "copy-2").await;
    assert_eq!(missed, ["ada"]);

    // Another server, with its own connection to the same database.
    let mut state = ctx.state.clone();
    state.signals = Signals::new(state.db.clone());
    let server = build_router_with_streams(state, Policy::default(), hub.clone());
    let path = "/v1/events/stream?feed=sign_outs&receiver=copy-2";
    let mut moved = open(server, Req::get(path).basic(&app.0.app_id, &app.1)).await;
    assert_eq!(moved.next(1).await, ada);
    assert_eq!(moved.event().await.event.as_deref(), Some("ready"));
    assert_eq!(two.closed().await, "replaced");
    // The acknowledgement reaches it from any server.
    ack(&ctx, &app, "sign_outs", "copy-2", ada[0].0).await;
    ctx.exec(&ended(&app, "bob")).await;
    assert_eq!(moved.next(1).await[0].1, "bob");
}

#[tokio::test]
async fn an_event_that_is_committed_late_is_not_skipped() {
    let ctx = TestContext::new().await;
    let hub = StreamHub::with_timing(fast());
    let app = ctx.app("notes").await;
    let (mut s, _, _) = sign_outs(&ctx, &hub, &app, "main").await;
    let record = |account: &str| sqlx::AssertSqlSafe(ended(&app, account));
    // Inserted first, committed last.
    let mut slow = ctx.state.db.begin().await.expect("begin");
    sqlx::query(record("slow"))
        .execute(&mut *slow)
        .await
        .expect("insert");
    let mut undone = ctx.state.db.begin().await.expect("begin");
    sqlx::query(record("undone"))
        .execute(&mut *undone)
        .await
        .expect("insert");
    let mut fast = ctx.state.db.begin().await.expect("begin");
    sqlx::query(record("fast"))
        .execute(&mut *fast)
        .await
        .expect("insert");
    fast.commit().await.expect("commit");
    let first = s.next(1).await;
    assert_eq!(first[0].1, "fast");
    ack(&ctx, &app, "sign_outs", "main", first[0].0).await;
    undone.rollback().await.expect("rollback");
    slow.commit().await.expect("commit");
    let second = s.next(1).await;
    assert_eq!(second[0].1, "slow");
    assert!(second[0].0 > first[0].0);
    drop(s);
    // Also for somebody who comes back.
    let (_, reset, missed) = sign_outs(&ctx, &hub, &app, "main").await;
    assert!(!reset);
    assert_eq!(missed, ["slow"]);
}

#[tokio::test]
async fn whoever_missed_deleted_events_is_told_to_start_over() {
    let ctx = TestContext::new().await;
    let db = &ctx.state.db;
    let hub = StreamHub::with_timing(Timing {
        resend: Duration::from_millis(400),
        ..fast()
    });
    let app = ctx.app("notes").await;
    let old = "update sign_outs set ended_at = now() - interval '1 hour'";
    let (mut s, _, _) = sign_outs(&ctx, &hub, &app, "up-to-date").await;
    let (away, _, _) = sign_outs(&ctx, &hub, &app, "away").await;
    drop(away);
    ctx.exec(&ended(&app, "ada")).await;
    let ada = s.next(1).await;
    ack(&ctx, &app, "sign_outs", "up-to-date", ada[0].0).await;
    assert_eq!(
        feeds::sweep(db).await.expect("sweep"),
        0,
        "it is still needed"
    );
    ctx.exec(old).await;
    assert_eq!(feeds::sweep(db).await.expect("sweep"), 1);
    ctx.exec(&ended(&app, "bob")).await;

    let bob = s.next(1).await;
    assert_eq!(bob[0].1, "bob");
    ack(&ctx, &app, "sign_outs", "up-to-date", bob[0].0).await;
    let (away, reset, missed) = sign_outs(&ctx, &hub, &app, "away").await;
    assert!(reset, "it missed ada");
    assert!(missed.is_empty(), "the reset covers bob too");
    drop(away);

    // The same for one that is connected and doesn't acknowledge.
    ctx.exec(&ended(&app, "cat")).await;
    let cat = s.next(1).await;
    ctx.exec(old).await;
    feeds::sweep(db).await.expect("sweep");
    let f = s.event().await;
    assert_eq!(f.event.as_deref(), Some("reset"));
    assert!(f.id() >= cat[0].0);
    ack(&ctx, &app, "sign_outs", "up-to-date", f.id()).await;
    ctx.exec(&ended(&app, "dan")).await;
    assert_eq!(s.next(1).await[0].1, "dan");
    drop(s);

    // Or for one that hasn't even acknowledged its reset: it gets a new one.
    let mut s = feed(&ctx, &hub, &app, "sign_outs&receiver=slow").await;
    let first = s.event().await;
    assert_eq!(first.event.as_deref(), Some("reset"));
    ctx.exec(&ended(&app, "eve")).await;
    ctx.exec(old).await;
    feeds::sweep(db).await.expect("sweep");
    let second = loop {
        let f = s.event().await;
        if f.event.as_deref() == Some("reset") && f.id() != first.id() {
            break f;
        }
    };
    assert!(second.id() > first.id());
    drop(s);

    // Whoever stays away for a day is forgotten.
    ctx.exec("update event_receivers set seen_at = now() - interval '25 hours'")
        .await;
    feeds::sweep(db).await.expect("sweep");
    let (_s, reset, missed) = sign_outs(&ctx, &hub, &app, "up-to-date").await;
    assert!(reset && missed.is_empty());
}

#[tokio::test]
async fn a_receiver_that_falls_behind_gets_everything_in_order() {
    let ctx = TestContext::new().await;
    let hub = StreamHub::with_timing(fast());
    let app = ctx.app("notes").await;
    let (mut s, _, _) = sign_outs(&ctx, &hub, &app, "main").await;
    let all = 2 * WINDOW + 50;
    let app_id = &app.0.app_id;
    ctx.exec(&format!(
        "insert into sign_outs (app_id, account_uuid) select '{app_id}', 'u' || n from generate_series(1, {all}) n"
    ))
    .await;
    let mut got = s.next(WINDOW).await;
    s.quiet().await;
    while got.len() < all {
        ack(&ctx, &app, "sign_outs", "main", got[got.len() - 1].0).await;
        let next = (all - got.len()).min(WINDOW);
        got.extend(s.next(next).await);
    }
    let expected: Vec<String> = (1..=all).map(|n| format!("u{n}")).collect();
    let accounts: Vec<String> = got.into_iter().map(|(_, account)| account).collect();
    assert_eq!(accounts, expected);
}

/// When each connection to the database last did something.
async fn activity(conn: &mut sqlx::PgConnection) -> Vec<(i32, String)> {
    sqlx::query_as(
        "select pid, state_change::text from pg_stat_activity \
         where datname = current_database() and backend_type = 'client backend' and pid <> pg_backend_pid() order by pid",
    )
    .fetch_all(conn)
    .await
    .expect("activity")
}

#[tokio::test]
async fn while_nothing_happens_the_database_is_asked_nothing() {
    use sqlx::Connection as _;
    let ctx = TestContext::new().await;
    let hub = StreamHub::with_timing(fast());
    let app = ctx.app("notes").await;
    let (mut one, _, _) = sign_outs(&ctx, &hub, &app, "copy-1").await;
    let (_two, _, _) = sign_outs(&ctx, &hub, &app, "copy-2").await;
    let options = (*ctx.state.db.connect_options()).clone();
    let mut own = sqlx::PgConnection::connect_with(&options)
        .await
        .expect("connect");
    tokio::time::sleep(Duration::from_millis(500)).await;
    let before = activity(&mut own).await;
    let listens = "select count(*) from pg_stat_activity where datname = current_database() and application_name = 'silicon-accounts signals'";
    let listeners: i64 = sqlx::query_scalar(listens)
        .fetch_one(&mut own)
        .await
        .expect("count");
    assert_eq!(listeners, 1, "one connection for the whole server");
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(activity(&mut own).await, before);
    // The streams are awake all the same.
    sqlx::query(sqlx::AssertSqlSafe(ended(&app, "ada")))
        .execute(&mut own)
        .await
        .expect("insert");
    assert_eq!(one.next(1).await[0].1, "ada");
    assert_ne!(activity(&mut own).await, before);
}

#[tokio::test]
async fn streams_go_on_when_the_listening_connection_was_lost() {
    let ctx = TestContext::new().await;
    let hub = StreamHub::with_timing(Timing {
        deaf: Duration::from_secs(20),
        ..fast()
    });
    let app = ctx.app("notes").await;
    let (mut s, _, _) = sign_outs(&ctx, &hub, &app, "main").await;
    for account in ["ada", "bob"] {
        // Nobody listens when it happens.
        ctx.exec(&format!(
            "select pg_terminate_backend(pid, 5000) from pg_stat_activity where datname = current_database() and application_name = 'silicon-accounts signals'; {}",
            ended(&app, account)
        ))
        .await;
        let event = s.next(1).await;
        assert_eq!(event[0].1, account);
        ack(&ctx, &app, "sign_outs", "main", event[0].0).await;
    }
    s.quiet().await;
}

/// What a dump looks like in the Postgres it was restored into: the stored transaction numbers are
/// far above the ones given out here. (deploy/pods/two-copies.sh does it with a real dump.)
#[tokio::test]
async fn a_stream_goes_on_after_the_database_moved() {
    let ctx = TestContext::new().await;
    let hub = StreamHub::with_timing(fast());
    let app = ctx.app("mover").await;
    let r = send(
        &ctx,
        Req::post(&format!("/v1/apps/{}/subscriptions", app.0.app_id))
            .basic(&app.0.app_id, &app.1)
            .json(json!({"delivery": "stream"})),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.json);
    let path = format!(
        "/v1/apps/{}/subscriptions/{}/test",
        app.0.app_id,
        r.json["id"].as_str().expect("id")
    );
    let ping = || async {
        let r = send(&ctx, Req::post(&path).basic(&app.0.app_id, &app.1)).await;
        assert_eq!(r.status, 202, "{}", r.json);
        r.json["event_id"].clone()
    };
    let query = "account_events&receiver=main&after=0";
    drop(feed(&ctx, &hub, &app, query).await);
    let mut sent = vec![ping().await, ping().await];
    ctx.exec("update webhook_events set tx_id = (tx_id::text::bigint + 1000000000)::text::xid8, occurred_at = occurred_at - interval '1 hour'")
        .await;
    sent.push(ping().await);
    let mut s = feed(&ctx, &hub, &app, query).await;
    for id in &sent {
        assert_eq!(&s.event().await.json()["event_id"], id);
    }
    assert_eq!(s.event().await.event.as_deref(), Some("ready"));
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
    let app = ctx.app("limited").await;
    let hub = StreamHub::with_timing(fast());
    let mut open_streams = Vec::new();
    for n in 0..MAX_STREAMS_PER_CALLER {
        let (s, _, _) = sign_outs(&ctx, &hub, &app, &format!("copy-{n}")).await;
        open_streams.push(s);
    }
    // One more is told when to come back.
    let s = feed(&ctx, &hub, &app, "sign_outs&receiver=another").await;
    assert_eq!(s.status, 429);
    assert!(s.headers.get("retry-after").is_some());
    let e = s.error().await;
    assert_eq!(e["error"]["code"], "too_many_streams");
    assert!(e["error"]["details"]["retry_after_seconds"].is_u64());
    // Another app has its own, and closing one makes room.
    let mail = ctx.app("mail").await;
    let (other, _, _) = sign_outs(&ctx, &hub, &mail, "main").await;
    drop(open_streams.pop());
    open_streams.push(sign_outs(&ctx, &hub, &app, "another").await.0);

    // Shutting down ends every stream with server_restarting and refuses new ones.
    hub.close_all();
    for s in &mut open_streams {
        assert_eq!(s.closed().await, "server_restarting");
    }
    let s = feed(&ctx, &hub, &app, "sign_outs&receiver=another").await;
    assert_eq!(s.status, 503);
    assert!(s.headers.get("retry-after").is_some());
    drop((open_streams, other));
    assert_eq!(hub.open_streams(), 0);

    // Streams last at most max_duration and send heartbeats while quiet.
    let short = StreamHub::with_timing(Timing {
        max_duration: Duration::from_millis(900),
        ..fast()
    });
    let (mut s, _, _) = sign_outs(&ctx, &short, &app, "main").await;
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
async fn a_stream_outlives_a_database_outage_unless_it_misses_something() {
    use sqlx::Connection as _;
    let ctx = TestContext::new().await;
    let app = ctx.app("outage").await;
    let hub = StreamHub::with_timing(Timing {
        max_duration: Duration::from_secs(3),
        ..fast()
    });
    let (mut quiet, _, _) = sign_outs(&ctx, &hub, &app, "main").await;
    let mail = ctx.app("mail").await;
    let (mut misses, _, _) = sign_outs(&ctx, &hub, &mail, "main").await;
    let options = (*ctx.state.db.connect_options()).clone();
    let mut own = sqlx::PgConnection::connect_with(&options)
        .await
        .expect("connect");
    // The server can't read any more. It hears that there is something, and can't say what.
    ctx.state.db.close().await;
    sqlx::query(sqlx::AssertSqlSafe(ended(&mail, "ada")))
        .execute(&mut own)
        .await
        .expect("insert");
    assert_eq!(misses.closed().await, "events_unavailable");
    assert_eq!(quiet.closed().await, "max_duration");
}
