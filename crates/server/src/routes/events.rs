//! `GET /v1/events/stream`: an app's event feeds as Server-Sent Events, and `POST /v1/events/ack`.
//!
//! | `?feed=` | what it carries |
//! |---|---|
//! | `account_events` (the default) | the events recorded for the app's stream subscription: the same bodies its webhook gets, filtered by the updates the subscription picked (no stream subscription: 409 `stream_subscription_required`) |
//! | `sign_outs` | `signed_out` with `{"account_uuid"}`: what introspection said about this account's tokens may no longer be true |
//! | `work_events` | what happened to work accounts, for Silicon Organizations only |
//!
//! **Nothing is lost.** `?receiver=` names who receives: a name the app picks, one for each copy
//! that needs every event for itself. The server remembers what each receiver acknowledged. A new
//! stream starts with everything after that, in order, then sends `ready`, then what happens. An
//! event that isn't acknowledged within 10 seconds is sent again, at longer and longer intervals.
//! Delivery is at least once: a receiver drops what it has, by `id`. When events may be missing (the
//! receiver is new, or was away for so long that they were deleted), the stream says `reset` first.
//!
//! Frames: `retry: 5000`; per event `id: <number>`, `event: <type>`, `data: <json>`; `reset` (with
//! the `id` it starts after; acknowledged like an event); `ready`; a `: heartbeat` comment after 15
//! seconds of quiet; and before the server ends a stream, `stream.closed` with
//! `{"reason","message"}` ([`Close`]).
//!
//! **Order.** Events are numbered when they are committed ([`accounts_core::repo::feeds`]), so an
//! acknowledged number stands for every lower one and no late event is passed over.
//!
//! **Load.** A stream waits in memory for [`accounts_core::signals`]; while nothing happens it asks
//! the database nothing. It reads at most 100 events at once, the next ones only after the client
//! took them, and stops at [`WINDOW`] events that wait for an acknowledgement. At most
//! [`MAX_STREAMS_PER_CALLER`] streams per app and [`MAX_STREAMS_PER_NODE`] per API node (429
//! `too_many_streams` / 503 `stream_capacity_reached`, both with `Retry-After`). Credentials are
//! checked again when the app changes, and every stream ends after an hour so connections move
//! between nodes.

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accounts_core::events::APP_EVENT_TYPES;
use accounts_core::http::cookies::read_cookie;
use accounts_core::http::{AppAuth, Json, Query, SESSION_COOKIE};
use accounts_core::models::SubscriptionDelivery;
use accounts_core::repo::apps::{AppAuthError, verify_credentials};
use accounts_core::repo::feeds::{self, Acked, Feed, FeedEvent};
use accounts_core::repo::{organizations, subscriptions};
use accounts_core::signals::{Heard, Listening};
use accounts_core::{ApiError, AppState};
use axum::Extension;
use axum::extract::State;
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::watch;
use tokio::time::Instant;
use uuid::Uuid;

/// Open streams one app may have on one API node: one per process and feed, twice that while the
/// app is being replaced.
pub const MAX_STREAMS_PER_CALLER: usize = 20;
/// Open streams one API node serves at once.
pub const MAX_STREAMS_PER_NODE: usize = 500;
/// Events read per query.
const BATCH: i64 = 100;
/// Events a stream sends without an acknowledgement before it waits for one.
pub const WINDOW: usize = 1000;
/// The longest pause before an event is sent again.
const SLOWEST_RESEND: Duration = Duration::from_secs(300);
/// The pause after the database failed.
const DATABASE_RETRY: Duration = Duration::from_secs(1);
/// How long to wait for the server to listen to the database when a stream opens.
const LISTENING_WITHIN: Duration = Duration::from_secs(5);
/// The reconnect delay clients are told (`retry:`).
pub const RETRY: Duration = Duration::from_secs(5);
/// Most event types one `?types=` may name.
const MAX_TYPES: usize = 20;

/// How often a stream sends heartbeats and unacknowledged events, and how long it lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    pub heartbeat: Duration,
    /// How long an event may stay unacknowledged before it is sent again (doubled every time).
    pub resend: Duration,
    /// How long a stream goes on while the server can't follow the database.
    pub deaf: Duration,
    pub max_duration: Duration,
}

impl Timing {
    /// Production timing.
    pub const STANDARD: Timing = Timing {
        heartbeat: Duration::from_secs(15),
        resend: Duration::from_secs(10),
        deaf: Duration::from_secs(60),
        max_duration: Duration::from_secs(3600),
    };
}

/// The open streams of one API node: counts per caller, the timing, and the switch that ends
/// them all when the server shuts down (so a graceful stop never waits on a stream).
#[derive(Clone)]
pub struct StreamHub {
    inner: Arc<HubInner>,
}

struct HubInner {
    closing: watch::Sender<bool>,
    open: Mutex<HashMap<String, usize>>,
    timing: Timing,
}

impl Default for StreamHub {
    fn default() -> Self {
        StreamHub::new()
    }
}

impl std::fmt::Debug for StreamHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamHub")
            .field("open", &self.open_streams())
            .field("timing", &self.inner.timing)
            .finish()
    }
}

impl StreamHub {
    /// A hub with the production timing.
    pub fn new() -> StreamHub {
        StreamHub::with_timing(Timing::STANDARD)
    }

    /// A hub with other timing (tests).
    pub fn with_timing(timing: Timing) -> StreamHub {
        let (closing, _) = watch::channel(false);
        StreamHub {
            inner: Arc::new(HubInner {
                closing,
                open: Mutex::new(HashMap::new()),
                timing,
            }),
        }
    }

    /// Ends every open stream (`stream.closed` with `server_restarting`) and refuses new ones.
    pub fn close_all(&self) {
        self.inner.closing.send_replace(true);
    }

    /// Whether this server is stopping (`/readyz` answers 503 then).
    pub fn is_closing(&self) -> bool {
        *self.inner.closing.borrow()
    }

    /// Streams open right now.
    pub fn open_streams(&self) -> usize {
        self.inner
            .open
            .lock()
            .map(|m| m.values().sum())
            .unwrap_or(0)
    }

    fn acquire(&self, key: String) -> Result<Permit, ApiError> {
        if *self.inner.closing.borrow() {
            return Err(ApiError::unavailable(
                "stream_capacity_reached",
                "This Silicon Accounts server is restarting, so it opens no new event streams.",
            )
            .hint("Reconnect in a few seconds; another server takes the stream.")
            .retry_after(RETRY.as_secs()));
        }
        let mut open = self
            .inner
            .open
            .lock()
            .map_err(|_| ApiError::internal("stream hub lock poisoned"))?;
        let total: usize = open.values().sum();
        if total >= MAX_STREAMS_PER_NODE {
            return Err(ApiError::unavailable(
                "stream_capacity_reached",
                format!("This Silicon Accounts server already serves {MAX_STREAMS_PER_NODE} event streams."),
            )
            .hint("Reconnect in a little while; what you didn't acknowledge is sent then.")
            .retry_after(30));
        }
        let count = open.entry(key.clone()).or_insert(0);
        if *count >= MAX_STREAMS_PER_CALLER {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_streams",
                format!(
                    "You already have {MAX_STREAMS_PER_CALLER} event streams open on this server, the most one app may have at once."
                ),
            )
            .hint("Close a stream you no longer read, or give it a receiver name you use already: the new stream then replaces that one.")
            .retry_after(10));
        }
        *count += 1;
        Ok(Permit {
            hub: self.clone(),
            key,
        })
    }
}

/// One open stream's place in the hub; freed when the stream ends or the client goes away.
struct Permit {
    hub: StreamHub,
    key: String,
}

impl Drop for Permit {
    fn drop(&mut self) {
        if let Ok(mut open) = self.hub.inner.open.lock()
            && let Some(count) = open.get_mut(&self.key)
        {
            *count = count.saturating_sub(1);
            if *count == 0 {
                open.remove(&self.key);
            }
        }
    }
}

/// `?feed=&receiver=&after=&types=`.
#[derive(Debug, Deserialize)]
pub struct StreamQuery {
    feed: Option<String>,
    receiver: Option<String>,
    /// Where a receiver starts that the server doesn't know: after this event.
    after: Option<i64>,
    /// Comma-separated event types to keep.
    types: Option<String>,
}

/// The app's credentials. Carbons and Silicons had streams too; their events moved to Ting.
fn app_credentials(state: &AppState, headers: &HeaderMap) -> Result<(String, String), ApiError> {
    let basic = accounts_core::http::auth::basic_credentials(headers);
    let basic = basic.map_err(|m| {
        ApiError::unauthenticated("invalid_app_credentials", m)
            .hint("Send Authorization: Basic base64(app_id:app_secret).")
    })?;
    if let Some(credentials) = basic {
        return Ok(credentials);
    }
    if headers.contains_key(AUTHORIZATION)
        || read_cookie(headers, &state.settings, SESSION_COOKIE).is_some()
    {
        return Err(accounts_core::ting::retired());
    }
    Err(ApiError::unauthenticated(
        "unauthenticated",
        "The event stream needs an app's credentials: Authorization: Basic base64(app_id:app_secret).",
    )
    .hint("Find the app_id and secret in Silicon Apps."))
}

fn parse_feed(name: Option<&str>, app_id: &str) -> Result<Feed, ApiError> {
    let feed = match name {
        None => Feed::AccountEvents,
        Some(name) => Feed::parse(name).ok_or_else(|| {
            let shown: String = name.chars().take(80).collect();
            ApiError::bad_request("invalid_query", format!("There is no feed '{shown}'."))
                .hint("Use account_events or sign_outs.")
        })?,
    };
    if feed == Feed::WorkEvents && app_id != organizations::APP_ID {
        return Err(ApiError::forbidden(
            "organizations_service_required",
            "Only Silicon Organizations receives work events.",
        ));
    }
    Ok(feed)
}

fn parse_receiver(name: Option<&str>) -> Result<String, ApiError> {
    let name = name.unwrap_or_default();
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':');
    if name.is_empty() || name.len() > 64 || !name.bytes().all(plain) {
        return Err(ApiError::bad_request(
            "invalid_receiver",
            "Name the receiver: 1 to 64 letters, digits, '-', '_', '.' or ':'.",
        )
        .hint("Use one name for each copy of your app that needs every event for itself, and keep it: the server remembers what each name acknowledged."));
    }
    Ok(name.to_string())
}

fn parse_types(raw: Option<&str>, feed: Feed) -> Result<Option<Vec<String>>, ApiError> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let wanted: Vec<String> = raw
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if wanted.len() > MAX_TYPES {
        return Err(ApiError::bad_request(
            "invalid_query",
            format!("The query parameter 'types' names more than {MAX_TYPES} event types."),
        ));
    }
    // The other feeds have one type, or as many as Accounts has things to say.
    if feed == Feed::AccountEvents {
        let unknown: Vec<&str> = wanted
            .iter()
            .map(String::as_str)
            .filter(|t| !APP_EVENT_TYPES.contains(t))
            .collect();
        if !unknown.is_empty() {
            return Err(ApiError::bad_request(
                "invalid_query",
                format!(
                    "The query parameter 'types' names {}, which this stream never carries.",
                    unknown.join(", ")
                ),
            )
            .hint(format!(
                "This stream carries {}; list the ones you want separated by commas, or leave types out.",
                APP_EVENT_TYPES.join(", ")
            ))
            .detail("allowed", APP_EVENT_TYPES.to_vec()));
        }
    }
    Ok(Some(wanted))
}

/// Whether the app has the stream subscription its account events are recorded for.
async fn subscribed(state: &AppState, app_id: &str) -> Result<bool, ApiError> {
    let mut conn = state.db.acquire().await?;
    let subscription =
        subscriptions::by_delivery(&mut conn, app_id, SubscriptionDelivery::Stream).await?;
    Ok(subscription.is_some())
}

/// `GET /v1/events/stream`.
pub async fn stream(
    State(state): State<AppState>,
    Extension(hub): Extension<StreamHub>,
    headers: HeaderMap,
    Query(q): Query<StreamQuery>,
) -> Result<Response, ApiError> {
    let (app_id, secret) = app_credentials(&state, &headers)?;
    let app = verify_credentials(&state.db, &state.keys.pepper, &app_id, &secret)
        .await
        .map_err(|e| e.to_api())?;
    let app_id = app.app_id;
    let feed = parse_feed(q.feed.as_deref(), &app_id)?;
    let receiver = parse_receiver(q.receiver.as_deref())?;
    let types = parse_types(q.types.as_deref(), feed)?;
    if feed == Feed::AccountEvents && !subscribed(&state, &app_id).await? {
        return Err(ApiError::conflict(
            "stream_subscription_required",
            format!("The app '{app_id}' has no stream subscription, so no events are kept for its stream."),
        )
        .hint(format!(
            "Create one with POST /v1/apps/{app_id}/subscriptions {{\"delivery\":\"stream\"}} (pick its updates there), then open the stream again."
        )));
    }
    let permit = hub.acquire(format!("app:{app_id}"))?;
    // Before the first read, so nothing falls in between.
    let mut listening = state.signals.listening();
    let heard = state.signals.follow(feed, &app_id, &receiver);
    let listens = tokio::time::timeout(LISTENING_WITHIN, listening.wait_for(|l| l.now)).await;
    let Ok(Ok(first)) = listens.map(|l| l.map(|l| *l)) else {
        return Err(ApiError::unavailable(
            "events_unavailable",
            "Silicon Accounts can't follow its database right now, so it can't tell you what happens.",
        )
        .hint("Reconnect in a few seconds. Nothing is lost: what you didn't acknowledge is sent then.")
        .retry_after(RETRY.as_secs()));
    };
    let connection = Uuid::now_v7();
    let start = feeds::connect(&state.db, feed, &app_id, &receiver, connection, q.after).await?;
    let timing = hub.inner.timing;
    let now = Instant::now();
    tracing::info!(
        feed = feed.as_str(),
        app_id,
        receiver,
        reset = start.reset,
        "event stream opened"
    );
    let stream = EventStream {
        closing: hub.inner.closing.subscribe(),
        state,
        feed,
        app_id,
        secret,
        receiver,
        connection,
        types,
        heard,
        seen: Heard::default(),
        listening,
        listened: first,
        deaf_since: None,
        acked: start.after,
        reset: start.reset,
        read_to: start.after,
        more: true,
        ready: false,
        check: false,
        look: false,
        pause_until: None,
        pending: VecDeque::from([Frame::Greeting]),
        unacked: VecDeque::new(),
        waiting_since: now,
        resent: 0,
        opened_at: now,
        close_reason: None,
        sent: 0,
        timing,
        _permit: permit,
    };
    let frames = futures::stream::unfold(stream, |mut stream| async move {
        let frame = stream.next_frame().await?;
        Some((Ok::<_, Infallible>(frame), stream))
    });
    let mut response = Sse::new(frames)
        .keep_alive(
            KeepAlive::new()
                .interval(timing.heartbeat)
                .text("heartbeat"),
        )
        .into_response();
    let h = response.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert("x-accel-buffering", HeaderValue::from_static("no"));
    Ok(response)
}

/// Why a stream ends (`stream.closed` `reason`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Close {
    AccessRemoved,
    SubscriptionDeleted,
    Replaced,
    EventsUnavailable,
    MaxDuration,
    ServerRestarting,
}

impl Close {
    fn reason(self) -> &'static str {
        match self {
            Close::AccessRemoved => "access_removed",
            Close::SubscriptionDeleted => "subscription_deleted",
            Close::Replaced => "replaced",
            Close::EventsUnavailable => "events_unavailable",
            Close::MaxDuration => "max_duration",
            Close::ServerRestarting => "server_restarting",
        }
    }

    fn message(self) -> &'static str {
        match self {
            Close::AccessRemoved => {
                "These credentials no longer work (the app's secret changed, or the app was disabled)."
            }
            Close::SubscriptionDeleted => {
                "The app's stream subscription was deleted, so nothing more is kept for this stream."
            }
            Close::Replaced => {
                "A newer stream has this receiver name. Give every running copy a name of its own."
            }
            Close::EventsUnavailable => {
                "This server can't follow its database, so it can't tell you what happens. Reconnect."
            }
            Close::MaxDuration => "Streams last at most an hour. Reconnect.",
            Close::ServerRestarting => "This server is restarting. Reconnect in a few seconds.",
        }
    }
}

/// What waits to be sent.
enum Frame {
    Greeting,
    /// Events up to this one may be missing.
    Reset(i64),
    Event(FeedEvent),
    /// Everything that happened before the stream opened was sent.
    Ready,
}

struct EventStream {
    state: AppState,
    feed: Feed,
    app_id: String,
    secret: String,
    receiver: String,
    connection: Uuid,
    types: Option<Vec<String>>,

    closing: watch::Receiver<bool>,
    heard: watch::Receiver<Heard>,
    /// What of `heard` was dealt with.
    seen: Heard,
    listening: watch::Receiver<Listening>,
    listened: Listening,
    deaf_since: Option<Instant>,

    /// The receiver has everything up to here.
    acked: i64,
    /// It must be told that events may be missing, and hasn't acknowledged that yet.
    reset: bool,
    /// Everything up to here was read.
    read_to: i64,
    /// There may be events after `read_to`.
    more: bool,
    ready: bool,
    /// Check whether the app may still have this stream.
    check: bool,
    /// Look up what the database knows about the receiver.
    look: bool,
    /// The database failed: leave it alone until then.
    pause_until: Option<Instant>,

    pending: VecDeque<Frame>,
    /// The numbers that were sent and not acknowledged.
    unacked: VecDeque<i64>,
    /// Since when nothing was acknowledged although something could be.
    waiting_since: Instant,
    /// How many times in a row events were sent again.
    resent: u32,

    opened_at: Instant,
    close_reason: Option<Close>,
    sent: u64,
    timing: Timing,
    _permit: Permit,
}

impl Drop for EventStream {
    fn drop(&mut self) {
        let reason = self.close_reason.map_or("client_closed", Close::reason);
        let seconds = self.opened_at.elapsed().as_secs();
        tracing::info!(
            feed = self.feed.as_str(),
            app_id = self.app_id,
            receiver = self.receiver,
            reason,
            events = self.sent,
            seconds,
            "event stream closed"
        );
    }
}

impl EventStream {
    /// The next frame, or `None` when the stream is over.
    async fn next_frame(&mut self) -> Option<Event> {
        if self.close_reason.is_some() {
            return None;
        }
        loop {
            if let Some(frame) = self.pending.pop_front() {
                return Some(self.send(frame));
            }
            self.notice();
            if let Some(close) = self.must_close() {
                return Some(self.close(close));
            }
            if self.pause_until.is_none_or(|until| Instant::now() >= until) {
                self.pause_until = None;
                match self.work().await {
                    Ok(Some(close)) => return Some(self.close(close)),
                    Ok(None) => {}
                    Err(error) => {
                        tracing::warn!(%error, feed = self.feed.as_str(), "an event stream could not read the database; retrying");
                        self.pause_until = Some(Instant::now() + DATABASE_RETRY);
                    }
                }
            }
            if self.pending.is_empty() {
                self.wait().await;
            }
        }
    }

    /// Takes in what the signals said.
    fn notice(&mut self) {
        let heard = self.heard.borrow_and_update().clone();
        self.more |= heard.events != self.seen.events;
        self.check |= heard.app != self.seen.app;
        if heard.receiver != self.seen.receiver
            && let Some((connection, acked)) = heard.receiver
        {
            match connection == self.connection {
                true => self.acknowledged(acked),
                // Another stream has the name, unless this is old news from before this one.
                false => self.look = true,
            }
        }
        self.seen = heard;
        let listening = *self.listening.borrow_and_update();
        if listening.times != self.listened.times {
            // Whatever happened in between wasn't heard: ask once.
            (self.more, self.check, self.look) = (true, true, true);
        }
        self.listened = listening;
        // A database that can't be read is as bad: the client must not trust the silence.
        self.deaf_since = match listening.now && self.pause_until.is_none() {
            true => None,
            false => self.deaf_since.or_else(|| Some(Instant::now())),
        };
    }

    fn acknowledged(&mut self, acked: Option<i64>) {
        let Some(acked) = acked else { return };
        // While a reset is out, `acked` is where it starts, so its acknowledgement counts too.
        if acked > self.acked || (self.reset && acked >= self.acked) {
            self.acked = acked;
            self.reset = false;
            self.resent = 0;
            self.waiting_since = Instant::now();
            // What was sent before and acknowledged late needn't be sent again.
            self.read_to = self.read_to.max(acked);
        }
        while self.unacked.front().is_some_and(|id| *id <= acked) {
            self.unacked.pop_front();
        }
    }

    fn must_close(&self) -> Option<Close> {
        if *self.closing.borrow() {
            return Some(Close::ServerRestarting);
        }
        if self.opened_at.elapsed() >= self.timing.max_duration {
            return Some(Close::MaxDuration);
        }
        self.deaf_since
            .is_some_and(|since| since.elapsed() >= self.timing.deaf)
            .then_some(Close::EventsUnavailable)
    }

    /// When unacknowledged events are sent again.
    fn resend_at(&self) -> Option<Instant> {
        let factor = 1u32 << self.resent.min(10);
        let after = (self.timing.resend * factor).min(SLOWEST_RESEND);
        (!self.unacked.is_empty()).then(|| self.waiting_since + after)
    }

    /// Everything there is to ask the database. Nothing, most of the time.
    async fn work(&mut self) -> Result<Option<Close>, ApiError> {
        if self.check {
            let close = self.may_go_on().await?;
            self.check = false;
            if close.is_some() {
                return Ok(close);
            }
        }
        let resend = self.resend_at().is_some_and(|at| Instant::now() >= at);
        if self.look || resend {
            let db = self.state.db.clone();
            let known = feeds::receiver(&db, self.feed, &self.app_id, &self.receiver).await?;
            let Some(known) = known.filter(|known| known.connection == self.connection) else {
                return Ok(Some(Close::Replaced));
            };
            self.look = false;
            self.acknowledged(known.acked);
            if known.cut > self.acked {
                self.acked =
                    feeds::start_over(&db, self.feed, &self.app_id, &self.receiver).await?;
                self.start_again(true);
            }
        }
        if resend && !self.unacked.is_empty() {
            self.resent += 1;
            tracing::info!(
                feed = self.feed.as_str(),
                app_id = self.app_id,
                receiver = self.receiver,
                events = self.unacked.len(),
                "events were not acknowledged; sending them again"
            );
            self.start_again(self.reset);
        }
        if self.reset && self.read_to == self.acked && self.unacked.is_empty() && self.more {
            // Before anything else, and before it is known whether there is anything else.
            self.pending.push_back(Frame::Reset(self.acked));
        }
        if self.more && self.unacked.len() < WINDOW {
            let types = self.types.as_deref();
            let events = feeds::read(
                &self.state.db,
                self.feed,
                &self.app_id,
                self.read_to,
                types,
                BATCH,
            )
            .await?;
            self.more = i64::try_from(events.len()).is_ok_and(|n| n == BATCH);
            if let Some(last) = events.last() {
                self.read_to = last.id;
            }
            self.pending.extend(events.into_iter().map(Frame::Event));
        }
        if !self.more && !self.ready {
            self.ready = true;
            self.pending.push_back(Frame::Ready);
        }
        Ok(None)
    }

    /// Reads again from what was acknowledged.
    fn start_again(&mut self, reset: bool) {
        self.reset = reset;
        self.read_to = self.acked;
        self.unacked.clear();
        self.more = true;
    }

    /// Whether the app may still have this stream; the reason when not.
    async fn may_go_on(&self) -> Result<Option<Close>, ApiError> {
        let (db, pepper) = (&self.state.db, &self.state.keys.pepper);
        match verify_credentials(db, pepper, &self.app_id, &self.secret).await {
            Ok(_) => {}
            Err(e @ AppAuthError::Internal(_)) => return Err(e.to_api()),
            Err(_) => return Ok(Some(Close::AccessRemoved)),
        }
        let gone =
            self.feed == Feed::AccountEvents && !subscribed(&self.state, &self.app_id).await?;
        Ok(gone.then_some(Close::SubscriptionDeleted))
    }

    /// Until something happens or is due.
    async fn wait(&mut self) {
        let ends = self.opened_at + self.timing.max_duration;
        let deaf = self.deaf_since.map(|since| since + self.timing.deaf);
        let at = match self.pause_until {
            Some(retry) => Some(retry),
            None => self.resend_at(),
        };
        let at = [at, deaf].into_iter().flatten().fold(ends, Instant::min);
        tokio::select! {
            _ = self.heard.changed() => {}
            _ = self.listening.changed() => {}
            _ = self.closing.changed() => {}
            _ = tokio::time::sleep_until(at) => {}
        }
    }

    fn send(&mut self, frame: Frame) -> Event {
        let (id, event) = match frame {
            Frame::Greeting => return Event::default().retry(RETRY).comment("connected"),
            Frame::Ready => return Event::default().event("ready").data("{}"),
            Frame::Reset(id) => (id, Event::default().event("reset").data("{}")),
            Frame::Event(e) => {
                self.sent += 1;
                let event = Event::default().event(e.event_type);
                (e.id, event.data(e.data.to_string()))
            }
        };
        if self.unacked.is_empty() {
            self.waiting_since = Instant::now();
        }
        self.unacked.push_back(id);
        event.id(id.to_string())
    }

    fn close(&mut self, close: Close) -> Event {
        self.close_reason = Some(close);
        Event::default()
            .event("stream.closed")
            .data(json!({"reason": close.reason(), "message": close.message()}).to_string())
    }
}

/// `POST /v1/events/ack`.
#[derive(Debug, Deserialize)]
pub struct Acknowledgement {
    feed: Option<String>,
    receiver: Option<String>,
    /// The receiver has every event up to this one.
    id: i64,
}

/// `POST /v1/events/ack` → 204. Any API server takes it; the one with the stream hears of it.
pub async fn acknowledge(
    State(state): State<AppState>,
    auth: AppAuth,
    Json(ack): Json<Acknowledgement>,
) -> Result<StatusCode, ApiError> {
    let app_id = &auth.app.app_id;
    let feed = parse_feed(ack.feed.as_deref(), app_id)?;
    let receiver = parse_receiver(ack.receiver.as_deref())?;
    match feeds::acknowledge(&state.db, feed, app_id, &receiver, ack.id).await? {
        Acked::Done => Ok(StatusCode::NO_CONTENT),
        Acked::UnknownReceiver => Err(ApiError::not_found(
            "receiver_not_found",
            format!("'{receiver}' never opened this feed, or stayed away for so long that it was forgotten."),
        )
        .hint("Open GET /v1/events/stream with this receiver name; it starts with a reset.")),
        Acked::UnknownEvent => Err(ApiError::unprocessable(
            "unknown_event_id",
            format!("No event of this feed has the id {} yet.", ack.id),
        )
        .hint("Acknowledge the id of the last event you processed.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permits_count_per_caller_and_free_on_drop() {
        let hub = StreamHub::new();
        let mut held = Vec::new();
        for _ in 0..MAX_STREAMS_PER_CALLER {
            held.push(hub.acquire("app:briefcase".into()).expect("permit"));
        }
        let e = hub
            .acquire("app:briefcase".into())
            .err()
            .expect("over the per-caller limit");
        assert_eq!(e.status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(e.code, "too_many_streams");
        assert!(e.retry_after.is_some());
        assert!(
            hub.acquire("app:dm".into()).is_ok(),
            "other callers are separate"
        );
        assert_eq!(hub.open_streams(), MAX_STREAMS_PER_CALLER);
        held.pop();
        assert!(hub.acquire("app:briefcase".into()).is_ok());
        drop(held);
        assert_eq!(hub.open_streams(), 0);
        hub.close_all();
        let e = hub.acquire("app:dm".into()).err().expect("closing");
        assert_eq!(e.status, StatusCode::SERVICE_UNAVAILABLE);
    }

    #[test]
    fn queries_are_checked() {
        let feed = Feed::AccountEvents;
        assert_eq!(parse_types(None, feed).expect("none"), None);
        assert_eq!(
            parse_types(Some(" account.updated , ping "), feed).expect("ok"),
            Some(vec!["account.updated".to_string(), "ping".to_string()])
        );
        let e = parse_types(Some("silicon.updated"), feed).expect_err("not an app event");
        assert_eq!(e.code, "invalid_query");
        assert_eq!(parse_feed(None, "notes").expect("default"), feed);
        assert_eq!(
            parse_feed(Some("sign_outs"), "notes").ok(),
            Some(Feed::SignOuts)
        );
        assert!(parse_feed(Some("work_events"), "notes").is_err());
        assert!(parse_feed(Some("work_events"), organizations::APP_ID).is_ok());
        assert!(parse_feed(Some("everything"), "notes").is_err());
        assert!(parse_receiver(Some("copy-1.eu:7_a")).is_ok());
        let long = "x".repeat(65);
        for name in [
            None,
            Some(""),
            Some("two words"),
            Some("ü"),
            Some(long.as_str()),
        ] {
            assert!(parse_receiver(name).is_err(), "{name:?}");
        }
    }
}
