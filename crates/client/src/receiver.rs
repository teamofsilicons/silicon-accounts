//! Receives the events Silicon Accounts pushes to an app (`GET /v1/events/stream`): your code
//! handles an event, then it is acknowledged. What wasn't acknowledged is sent again.

use std::fmt;
use std::time::Duration;

use reqwest::Method;
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::client::{AccountsClient, Auth, Request, error_from_response};
use crate::error::{Error, Result};
use crate::secret::Secret;

/// The stream sends something every 15 s. After this long without, it is dead.
pub(crate) const SILENCE: Duration = Duration::from_secs(45);
/// The pause before connecting again: after a stream that worked, and at first and at most after
/// one that didn't. Twice as long at random, so that not everybody comes back at the same moment.
const PAUSE: Duration = Duration::from_millis(250);
const FIRST_PAUSE: Duration = Duration::from_secs(1);
const LONGEST_PAUSE: Duration = Duration::from_secs(30);
/// No event is longer than this. Whatever sends more isn't Silicon Accounts.
const LONGEST_LINE: usize = 4 * 1024 * 1024;

/// Which events to receive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EventFeed {
    /// The events of your app's stream subscription, with the bodies its webhook would get.
    AccountEvents,
    /// Whose sign-ins at your app ended. [`TokenChecker`](crate::TokenChecker) does this for you.
    SignOuts,
    /// What happened to work accounts. For Silicon Organizations only.
    WorkEvents,
}

impl EventFeed {
    fn as_str(self) -> &'static str {
        match self {
            Self::AccountEvents => "account_events",
            Self::SignOuts => "sign_outs",
            Self::WorkEvents => "work_events",
        }
    }
}

/// One event.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct AccountsEvent {
    /// Its number. Later events have higher ones.
    pub id: i64,
    /// For example `account.updated` or `signed_out`.
    pub event_type: String,
    /// What happened.
    pub data: Value,
}

/// What the handler of an [`EventReceiver`] gets.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Received {
    /// The next event.
    Event(AccountsEvent),
    /// Events may be missing before the next one: this receiver is new to Accounts, or was away for
    /// so long that it was forgotten or its events were deleted. If you keep something that the
    /// events update, read it again.
    Reset,
}

/// Receives the events of one feed, for as long as [`run`](Self::run) runs. It connects, and
/// connects again whenever the stream ends.
///
/// Accounts remembers what each receiver acknowledged, by its name. Give every copy of your app that
/// needs all events for itself (because it keeps something in memory) a name of its own. Copies that
/// share a database share a name; the one that connected last gets the events, and the others try
/// again every half minute.
///
/// ```no_run
/// # async fn save(_: silicon_accounts_client::AccountsEvent) -> Result<(), std::io::Error> { Ok(()) }
/// # async fn demo() -> silicon_accounts_client::Result<()> {
/// use silicon_accounts_client::{AccountsClient, EventFeed, EventReceiver, Received};
/// let client = AccountsClient::new("https://backend.accounts.teamofsilicons.com")?;
/// let receiver = EventReceiver::new(client, "briefcase", "sa_app_…", EventFeed::AccountEvents, "main");
/// let stopped = receiver
///     .run(|received| async move {
///         match received {
///             // Acknowledged when this returns Ok. After an Err it comes again.
///             Received::Event(event) => save(event).await,
///             _ => Ok(()),
///         }
///     })
///     .await;
/// // Only when Accounts refuses, for example because the secret is wrong.
/// eprintln!("no more events: {stopped}");
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct EventReceiver {
    client: AccountsClient,
    app_id: String,
    secret: Secret,
    feed: EventFeed,
    name: String,
    after: Option<i64>,
}

impl fmt::Debug for EventReceiver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventReceiver")
            .field("app_id", &self.app_id)
            .field("feed", &self.feed)
            .field("name", &self.name)
            .field("after", &self.after)
            .finish_non_exhaustive()
    }
}

/// What this receiver has, across streams.
#[derive(Default)]
struct Progress {
    /// The last event that was handled.
    done: Option<i64>,
    /// The last reset that was handled.
    reset: Option<i64>,
}

/// How a stream ended.
enum End {
    /// As streams do: an hour is over, or the server restarts. Another one is there already.
    Normal,
    /// Something failed: wait a little longer each time.
    Failed,
    /// Accounts refused, and will again.
    Refused(Error),
}

impl EventReceiver {
    /// A receiver for `app_id`, with the app's own secret. `name` is 1 to 64 letters, digits, `-`,
    /// `_`, `.` or `:`.
    pub fn new(
        client: AccountsClient,
        app_id: impl Into<String>,
        app_secret: impl Into<String>,
        feed: EventFeed,
        name: impl Into<String>,
    ) -> Self {
        Self {
            client,
            app_id: app_id.into(),
            secret: Secret::new(app_secret),
            feed,
            name: name.into(),
            after: None,
        }
    }

    /// Where to start when Accounts doesn't know this receiver yet: after the event with this id,
    /// `0` for the first one there is. Without it, a new receiver starts with what happens next.
    #[must_use]
    pub fn starting_after(mut self, id: i64) -> Self {
        self.after = Some(id);
        self
    }

    /// Receives events and hands them to `handler`, one at a time and in order. An event is
    /// acknowledged after the handler returned `Ok`. After an `Err` the stream is opened again after a
    /// pause, starting with that event.
    ///
    /// Each event arrives at least once. This never hands out the same one twice, but after a crash
    /// between handling and acknowledging, the next process gets it again: do the work and note the
    /// event's id in one transaction.
    ///
    /// Returns only when Accounts refuses the app, the feed or the name, with the reason. To stop
    /// earlier, drop the future.
    pub async fn run<H, F, E>(&self, mut handler: H) -> Error
    where
        H: FnMut(Received) -> F + Send,
        F: Future<Output = std::result::Result<(), E>> + Send,
        E: Send,
    {
        self.receive(&mut handler, |_| {}).await
    }

    /// [`Self::run`] that also says when everything from before the stream opened was handled (true)
    /// and when the stream ended (false).
    pub(crate) async fn receive<H, F, E>(
        &self,
        handler: &mut H,
        current: impl Fn(bool) + Send + Sync,
    ) -> Error
    where
        H: FnMut(Received) -> F + Send,
        F: Future<Output = std::result::Result<(), E>> + Send,
        E: Send,
    {
        let mut progress = Progress::default();
        let mut pause = Duration::ZERO;
        loop {
            let end = {
                // However the stream ends, also when this future is dropped.
                let _ended = Ended(&current);
                self.stream(handler, &current, &mut progress).await
            };
            pause = match end {
                End::Refused(error) => return error,
                End::Normal => Duration::ZERO,
                End::Failed => (pause * 2).clamp(FIRST_PAUSE, LONGEST_PAUSE),
            };
            let pause = pause.max(PAUSE);
            tokio::time::sleep(pause.mul_f64(1.0 + rand::random::<f64>())).await;
        }
    }

    /// One stream, from beginning to end.
    async fn stream<H, F, E>(
        &self,
        handler: &mut H,
        current: &(impl Fn(bool) + Send + Sync),
        progress: &mut Progress,
    ) -> End
    where
        H: FnMut(Received) -> F + Send,
        F: Future<Output = std::result::Result<(), E>> + Send,
        E: Send,
    {
        let mut response = match self.open().await {
            Ok(response) => response,
            Err(end) => return end,
        };
        let mut frames = Frames::default();
        let mut ready = false;
        while let Ok(Ok(Some(chunk))) = timeout(SILENCE, response.chunk()).await {
            let Some(frames) = frames.push(&chunk) else {
                return End::Failed;
            };
            let mut acknowledge = false;
            let mut end = None;
            for frame in frames {
                let received = match (frame.event.as_str(), frame.id) {
                    ("ready", _) => {
                        ready = true;
                        current(true);
                        continue;
                    }
                    ("stream.closed", _) => {
                        // Somebody else has the name, or the server is in trouble: don't hurry.
                        let calm = ["max_duration", "server_restarting"]
                            .iter()
                            .any(|reason| frame.data.contains(reason));
                        end = Some(if calm { End::Normal } else { End::Failed });
                        break;
                    }
                    ("reset", Some(id)) if progress.reset != Some(id) => Received::Reset,
                    // Sent again, because no acknowledgement arrived in time.
                    (_, Some(id)) if progress.done.is_some_and(|done| id <= done) => {
                        acknowledge = true;
                        continue;
                    }
                    (_, Some(id)) => Received::Event(AccountsEvent {
                        id,
                        event_type: frame.event,
                        data: serde_json::from_str(&frame.data).unwrap_or(Value::Null),
                    }),
                    // Something a later version says.
                    (_, None) => continue,
                };
                let reset = received == Received::Reset;
                if handler(received).await.is_err() {
                    end = Some(End::Failed);
                    break;
                }
                acknowledge = true;
                // After a reset the numbers may be lower: Accounts went back to a backup.
                progress.done = frame.id;
                if reset {
                    progress.reset = frame.id;
                }
            }
            if acknowledge
                && let Some(id) = progress.done
                && self.acknowledge(id).await.is_err()
            {
                // It is sent again when the stream is back.
                return End::Failed;
            }
            if let Some(end) = end {
                return end;
            }
        }
        // The connection broke, or there never was a real one.
        if ready { End::Normal } else { End::Failed }
    }

    async fn open(&self) -> std::result::Result<reqwest::Response, End> {
        let mut url = self.client.endpoint(&["v1", "events", "stream"]);
        url.query_pairs_mut()
            .append_pair("feed", self.feed.as_str())
            .append_pair("receiver", &self.name);
        if let Some(after) = self.after {
            url.query_pairs_mut()
                .append_pair("after", &after.to_string());
        }
        let request = self
            .client
            .event_stream(url, &self.app_id, self.secret.expose());
        let Ok(Ok(response)) = timeout(SILENCE, request.send()).await else {
            return Err(End::Failed);
        };
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        // Too many requests, or a server that has a problem.
        if !status.is_client_error() || matches!(status.as_u16(), 408 | 429) {
            return Err(End::Failed);
        }
        let headers = response.headers().clone();
        let Ok(Ok(body)) = timeout(SILENCE, response.bytes()).await else {
            return Err(End::Failed);
        };
        let what = "GET /v1/events/stream";
        Err(End::Refused(error_from_response(
            status, &headers, &body, what,
        )))
    }

    async fn acknowledge(&self, id: i64) -> Result<()> {
        let auth = Auth::Basic {
            username: &self.app_id,
            password: self.secret.expose(),
        };
        let url = self.client.endpoint(&["v1", "events", "ack"]);
        let body = json!({"feed": self.feed.as_str(), "receiver": self.name, "id": id});
        let request = Request::new(Method::POST, url, auth).json(&body)?;
        self.client.execute(request).await.map(|_| ())
    }
}

struct Ended<'a, C: Fn(bool)>(&'a C);

impl<C: Fn(bool)> Drop for Ended<'_, C> {
    fn drop(&mut self) {
        (self.0)(false);
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Frame {
    id: Option<i64>,
    event: String,
    data: String,
}

/// Takes the stream's text apart.
#[derive(Default)]
struct Frames {
    line: Vec<u8>,
    frame: Frame,
}

impl Frames {
    /// The frames that `chunk` completes. `None`: this isn't an event stream.
    fn push(&mut self, chunk: &[u8]) -> Option<Vec<Frame>> {
        let mut frames = Vec::new();
        for &byte in chunk {
            if byte != b'\n' {
                self.line.push(byte);
                if self.line.len() > LONGEST_LINE {
                    return None;
                }
                continue;
            }
            let line = std::mem::take(&mut self.line);
            let line = std::str::from_utf8(&line).ok()?.trim_end_matches('\r');
            if line.is_empty() {
                let frame = std::mem::take(&mut self.frame);
                if !frame.event.is_empty() {
                    frames.push(frame);
                }
            } else if let Some(event) = line.strip_prefix("event:") {
                event.trim().clone_into(&mut self.frame.event);
            } else if let Some(data) = line.strip_prefix("data:") {
                data.trim().clone_into(&mut self.frame.data);
            } else if let Some(id) = line.strip_prefix("id:") {
                self.frame.id = id.trim().parse().ok();
            }
        }
        Some(frames)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_arrive_in_any_pieces() {
        let text = "retry: 5000\n: connected\n\nevent: ready\ndata: {}\n\n: heartbeat\n\nevent: signed_out\r\ndata: {\"account_uuid\":\"ü\"}\r\nid: 7\r\n\r\n";
        let expected = [
            Frame {
                id: None,
                event: "ready".into(),
                data: "{}".into(),
            },
            Frame {
                id: Some(7),
                event: "signed_out".into(),
                data: "{\"account_uuid\":\"ü\"}".into(),
            },
        ];
        for size in 1..text.len() {
            let mut frames = Frames::default();
            let got: Vec<_> = text
                .as_bytes()
                .chunks(size)
                .flat_map(|chunk| frames.push(chunk).expect("a stream"))
                .collect();
            assert_eq!(got, expected, "in pieces of {size}");
        }
        assert!(
            Frames::default()
                .push(&vec![b'x'; LONGEST_LINE + 1])
                .is_none()
        );
    }
}
