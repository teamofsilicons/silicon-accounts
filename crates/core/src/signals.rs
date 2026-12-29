//! What changed in the database, told to this server at once (the triggers of migration 0049).
//!
//! One `LISTEN` connection per server process, opened when the first event feed is and never taken
//! from the pool. What arrives wakes the connections it concerns ([`Signals::follow`]), which then
//! read the database. While nothing happens, nothing is read.
//!
//! **A signal is only a hint; the tables are the truth.** Postgres keeps no notification for a
//! connection that is gone. When it was lost, everybody reads once after a new one is there
//! ([`Listening::times`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::{PgListener, PgPoolOptions};
use tokio::sync::watch;
use uuid::Uuid;

use crate::repo::feeds::Feed;

/// How long the connection may be silent before it is asked whether it still works. The question
/// is an empty one: Postgres answers without a query or a transaction.
const PING_EVERY: Duration = Duration::from_secs(30);
/// How long it may take to answer, and to open.
const ANSWER_WITHIN: Duration = Duration::from_secs(5);
/// Pause between two tries to open the connection.
const RETRY: Duration = Duration::from_secs(1);

const FEEDS: &str = "accounts_feeds";
const RECEIVERS: &str = "accounts_receivers";
const APPS: &str = "accounts_apps";

/// What a feed's connection was told so far. The counters only say that something happened again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Heard {
    /// The feed has new events.
    pub events: u64,
    /// The app changed: check whether the connection may go on.
    pub app: u64,
    /// The receiver has this connection now, and acknowledged up to there.
    pub receiver: Option<(Uuid, Option<i64>)>,
}

/// Whether the database is listened to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Listening {
    pub now: bool,
    /// How many times it began. Something may have been missed between two of them.
    pub times: u64,
}

/// The signals of one server process. Clones share the connection.
#[derive(Clone)]
pub struct Signals {
    inner: Arc<Inner>,
}

struct Inner {
    db: PgPool,
    listening: watch::Sender<Listening>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    started: bool,
    /// By app id.
    followers: HashMap<String, Vec<Follower>>,
}

struct Follower {
    feed: Feed,
    receiver: String,
    heard: watch::Sender<Heard>,
}

impl Signals {
    pub fn new(db: PgPool) -> Signals {
        Signals {
            inner: Arc::new(Inner {
                db,
                listening: watch::Sender::default(),
                state: Mutex::default(),
            }),
        }
    }

    /// Follows one receiver of an app's feed, until the result is dropped.
    pub fn follow(&self, feed: Feed, app_id: &str, receiver: &str) -> watch::Receiver<Heard> {
        let (heard, follow) = watch::channel(Heard::default());
        let mut state = self.inner.state();
        state.followers.retain(|_, followers| {
            followers.retain(|f| !f.heard.is_closed());
            !followers.is_empty()
        });
        let followers = state.followers.entry(app_id.to_string()).or_default();
        followers.push(Follower {
            feed,
            receiver: receiver.to_string(),
            heard,
        });
        follow
    }

    /// Whether the database is listened to; starts listening when nobody has yet.
    pub fn listening(&self) -> watch::Receiver<Listening> {
        let mut state = self.inner.state();
        if !state.started {
            state.started = true;
            tokio::spawn(listen(Arc::downgrade(&self.inner)));
        }
        self.inner.listening.subscribe()
    }
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn hand_out(&self, channel: &str, payload: &str) {
        let mut words = payload.split(' ');
        let mut next = || words.next().unwrap_or_default();
        let feed = match channel {
            APPS => None,
            _ => Feed::parse(next()),
        };
        let app_id = next();
        let state = self.state();
        let Some(followers) = state.followers.get(app_id) else {
            return;
        };
        match channel {
            APPS => {
                for f in followers {
                    f.heard.send_modify(|heard| heard.app += 1);
                }
            }
            RECEIVERS => {
                let (receiver, connection, acked) = (next(), next(), next());
                let Ok(connection) = Uuid::parse_str(connection) else {
                    return;
                };
                let now = Some((connection, acked.parse().ok()));
                for f in followers {
                    if Some(f.feed) == feed && f.receiver == receiver {
                        f.heard.send_modify(|heard| heard.receiver = now);
                    }
                }
            }
            _ => {
                for f in followers.iter().filter(|f| Some(f.feed) == feed) {
                    f.heard.send_modify(|heard| heard.events += 1);
                }
            }
        }
    }
}

/// Listens for as long as somebody holds the [`Signals`].
async fn listen(signals: Weak<Inner>) {
    loop {
        let Some(inner) = signals.upgrade() else {
            return;
        };
        match tokio::time::timeout(ANSWER_WITHIN, open(&inner.db)).await {
            Ok(Ok(mut listener)) => {
                inner.listening.send_modify(|l| {
                    l.now = true;
                    l.times += 1;
                });
                drop(inner);
                let error = receive(&signals, &mut listener).await;
                let Some(inner) = signals.upgrade() else {
                    return;
                };
                inner.listening.send_modify(|l| l.now = false);
                tracing::warn!(%error, "the connection that listens to the database was lost; opening a new one");
            }
            Ok(Err(error)) => tracing::warn!(%error, "could not listen to the database"),
            Err(_) => tracing::warn!("could not listen to the database: it did not answer in time"),
        }
        tokio::time::sleep(RETRY).await;
    }
}

/// A connection of its own, outside the pool that requests use.
async fn open(db: &PgPool) -> Result<PgListener, sqlx::Error> {
    let options = (*db.connect_options()).clone();
    let own = PgPoolOptions::new()
        .max_connections(1)
        .max_lifetime(None)
        .idle_timeout(None)
        .connect_lazy_with(options.application_name("silicon-accounts signals"));
    let mut listener = PgListener::connect_with(&own).await?;
    // A new connection may have missed something: end instead, and start over above.
    listener.eager_reconnect(false);
    listener.listen_all([FEEDS, RECEIVERS, APPS]).await?;
    Ok(listener)
}

/// Hands out what arrives until the connection fails; returns why.
async fn receive(signals: &Weak<Inner>, listener: &mut PgListener) -> String {
    loop {
        match tokio::time::timeout(PING_EVERY, listener.try_recv()).await {
            Ok(Ok(Some(notification))) => match signals.upgrade() {
                Some(inner) => inner.hand_out(notification.channel(), notification.payload()),
                None => return "nobody listens".into(),
            },
            Ok(Ok(None)) => return "the connection was closed".into(),
            Ok(Err(e)) => return e.to_string(),
            // Quiet. A dead network looks the same, so ask.
            Err(_) => {
                if signals.strong_count() == 0 {
                    return "nobody listens".into();
                }
                let ping = sqlx::raw_sql("").execute(&mut *listener);
                match tokio::time::timeout(ANSWER_WITHIN, ping).await {
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => return e.to_string(),
                    Err(_) => return "the database did not answer in time".into(),
                }
            }
        }
    }
}
