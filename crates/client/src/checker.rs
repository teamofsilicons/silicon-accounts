//! Checks the tokens an app receives without asking Silicon Accounts about the same one every time.
//!
//! [`TokenChecker`] remembers what introspection answered. It receives the `sign_outs` feed
//! ([`EventReceiver`]), which says at once when a sign-in ended, and forgets the answers of that
//! account. The rules, all in [`Memory`]:
//!
//! - Every question to Accounts and every sign-out gets the next number. An answer counts only if
//!   its question was asked after the account's last sign-out, so an answer that was on its way
//!   while the sign-out arrived is never believed later.
//! - While the feed is connected and everything missed was worked through, an answer counts until
//!   the token expires: a sign-out after it was heard. When the feed breaks, that was so until then, so
//!   the answer counts for `remember_for` from then on. A restart of Accounts makes nobody ask again.
//! - Any other answer counts for `remember_for`, also one from before the feed began, or began again
//!   (`Reset`).
//! - The feed doesn't say that a refresh token was exchanged for the next one, so its answers count for
//!   `remember_for` too, unless the app says that it never exchanges them.

use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::sync::watch;
use tokio::task::AbortHandle;
use tokio::time::Instant;

use crate::client::AccountsClient;
use crate::error::{ApiError, Error, OAuthError, Result, TokenError};
use crate::jwt::{Claims, VerifyOptions, verify_access_token};
use crate::receiver::{EventFeed, EventReceiver, Received, SILENCE};
use crate::secret::Secret;
use crate::types::{Introspection, Jwks};

/// Unknown signing keys make the checker read the key set again, at most this often.
const KEYS_AGAIN: Duration = Duration::from_secs(30);
/// The same while it has no key set at all.
const FIRST_KEYS_AGAIN: Duration = Duration::from_secs(3);
/// How long an inactive answer is remembered, so a program that keeps sending an ended token
/// doesn't cost a question each time.
const REMEMBER_INACTIVE: Duration = Duration::from_secs(10);
/// How long the answer about a refresh token that is never exchanged is used at most, so that a new
/// `id` or `username` arrives. An access token lives as long.
const REMEMBER_REFRESH: Duration = Duration::from_secs(30 * 60);
/// The pause after Accounts refused the feed.
const REFUSED_PAUSE: Duration = Duration::from_secs(30);
/// Expired answers are thrown away this often.
const SWEEP_EVERY: Duration = Duration::from_secs(60);

/// Settings of a [`TokenChecker`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenCheckerOptions {
    /// How long an active answer is used while the checker isn't connected to the sign-out feed
    /// (default 3 minutes), counted from the moment the feed was lost or, if that is later, from when
    /// Accounts was asked. It is the longest a sign-out can take to reach your app.
    pub remember_for: Duration,
    /// How many tokens are remembered at most (default 20,000). The oldest answers go first.
    pub max_tokens: usize,
    /// Set it if your app checks refresh tokens and never exchanges them (default `false`). While the
    /// sign-out feed is connected, an answer about one is then used for up to 30 minutes instead of
    /// `remember_for`. A token that was exchanged would still pass as live for that long.
    pub never_refreshes: bool,
}

impl Default for TokenCheckerOptions {
    fn default() -> Self {
        Self {
            remember_for: Duration::from_secs(180),
            max_tokens: 20_000,
            never_refreshes: false,
        }
    }
}

/// Tells an app whether the tokens it receives are live, and whose they are. It asks Silicon
/// Accounts about a token once, remembers the answer, and hears from Silicon Accounts when the
/// sign-in ends: normally within a second, and at most
/// [`remember_for`](TokenCheckerOptions::remember_for) (3 minutes) later.
///
/// Make one when your app starts and share it: clones are cheap and share everything. It must be
/// used on a tokio runtime. The first check opens the connection that sign-outs arrive on, and
/// dropping the last clone closes it.
///
/// ```no_run
/// # async fn demo(access_token: &str) -> silicon_accounts_client::Result<()> {
/// use silicon_accounts_client::{AccountsClient, TokenChecker};
/// let client = AccountsClient::new("https://backend.accounts.teamofsilicons.com")?;
/// let checker = TokenChecker::new(client, "briefcase", "sa_app_…");
///
/// // On every request your app receives:
/// let token = checker.check(access_token).await?;
/// if token.active {
///     println!("{} is signed in", token.sub.unwrap_or_default());
/// }
/// // Before something that can't be undone, such as moving money:
/// let now = checker.check_live(access_token).await?;
/// # let _ = now;
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct TokenChecker {
    inner: Arc<Inner>,
}

/// What the clones of a checker share. The tasks hold only `Shared`, so this is dropped with the
/// last clone.
struct Inner {
    shared: Arc<Shared>,
    feed: Mutex<Option<AbortHandle>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(feed) = lock(&self.feed).take() {
            feed.abort();
        }
    }
}

struct Shared {
    client: AccountsClient,
    app_id: String,
    secret: Secret,
    keys: RwLock<Option<Arc<Jwks>>>,
    /// When the keys were last read, and whether that worked. Held while reading them.
    reading_keys: tokio::sync::Mutex<Option<(Instant, bool)>>,
    memory: Mutex<Memory>,
}

impl fmt::Debug for TokenChecker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenChecker")
            .field("app_id", &self.inner.shared.app_id)
            .field("client", &self.inner.shared.client)
            .field("hears_sign_outs", &self.hears_sign_outs())
            .finish_non_exhaustive()
    }
}

impl TokenChecker {
    /// A checker for the tokens of `app_id`, with the app's own secret.
    pub fn new(
        client: AccountsClient,
        app_id: impl Into<String>,
        app_secret: impl Into<String>,
    ) -> Self {
        Self::with_options(client, app_id, app_secret, TokenCheckerOptions::default())
    }

    /// The same with other settings.
    pub fn with_options(
        client: AccountsClient,
        app_id: impl Into<String>,
        app_secret: impl Into<String>,
        options: TokenCheckerOptions,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                shared: Arc::new(Shared {
                    client,
                    app_id: app_id.into(),
                    secret: Secret::new(app_secret),
                    keys: RwLock::new(None),
                    reading_keys: tokio::sync::Mutex::new(None),
                    memory: Mutex::new(Memory::new(options)),
                }),
                feed: Mutex::new(None),
            }),
        }
    }

    /// Whether `token` is live, from memory when that is allowed. The answer is what
    /// [`AppClient::introspect`](crate::AppClient::introspect) returns, plus `fid`.
    ///
    /// Access tokens are verified here first (signature, issuer, audience, expiry), so a forged,
    /// expired or foreign token is inactive without a request. Refresh tokens work too, but can only
    /// be asked about, and an answer is used for `remember_for` at most, because the feed doesn't say
    /// when a refresh token was exchanged for the next one (see
    /// [`never_refreshes`](TokenCheckerOptions::never_refreshes)). `id` and `username` are as of when
    /// Accounts was asked; key your data on `sub`.
    ///
    /// Errors never mean that the token is bad. [`Error::Unavailable`]: Accounts could not be asked
    /// and nothing usable is remembered. Answer 503, not 401.
    pub async fn check(&self, token: &str) -> Result<Introspection> {
        self.follow_sign_outs();
        let token = token.trim();
        let remembered = self.inner.shared.memory().recall(&key_of(token));
        match remembered {
            Some(answer) => Ok(answer),
            None => self.ask(token, false).await,
        }
    }

    /// Whether `token` is live right now: always asks Accounts, and remembers the answer. For
    /// actions that must not happen after a sign-out, such as moving money.
    pub async fn check_live(&self, token: &str) -> Result<Introspection> {
        self.follow_sign_outs();
        self.ask(token.trim(), true).await
    }

    /// Whether the checker is connected to the sign-out feed right now. While it isn't, answers
    /// are used for [`remember_for`](TokenCheckerOptions::remember_for) at most.
    pub fn hears_sign_outs(&self) -> bool {
        self.inner.shared.memory().connected
    }

    async fn ask(&self, token: &str, live: bool) -> Result<Introspection> {
        let shared = &self.inner.shared;
        let claims = match shared.read(token).await? {
            Read::NotLive => return Ok(inactive()),
            Read::Access(claims) => Some(claims),
            Read::Refresh => None,
        };
        let mut outcome = match shared.question(token, claims, live) {
            Question::Answered(answer) => return Ok(*answer),
            Question::Asked(outcome) => outcome,
        };
        let outcome = match outcome.wait_for(Option::is_some).await {
            Ok(outcome) => outcome.clone(),
            Err(_) => None,
        };
        outcome
            .unwrap_or_else(|| Err(Failure::unavailable("the check was cut off.")))
            .map_err(Error::from)
    }

    /// Starts the task that listens for sign-outs, unless it runs.
    fn follow_sign_outs(&self) {
        let mut feed = lock(&self.inner.feed);
        if feed.as_ref().is_none_or(AbortHandle::is_finished) {
            let shared = self.inner.shared.clone();
            *feed = Some(tokio::spawn(follow(shared)).abort_handle());
        }
    }
}

type Key = [u8; 32];
type Outcome = std::result::Result<Introspection, Failure>;

fn key_of(token: &str) -> Key {
    Sha256::digest(token.as_bytes()).into()
}

fn inactive() -> Introspection {
    Introspection::default()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why a question got no answer, for everybody who waits for it.
#[derive(Debug, Clone)]
enum Failure {
    OAuth(Box<OAuthError>),
    Api(Box<ApiError>),
    Unavailable(String),
}

impl Failure {
    fn unavailable(why: impl fmt::Display) -> Self {
        Self::Unavailable(format!(
            "Silicon Accounts could not say whether this token is live: {why}"
        ))
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        let refused = |status: u16| (400..500).contains(&status) && status != 429;
        match error {
            // For example the app's secret is wrong. Trying again doesn't help.
            Error::OAuth(e) if refused(e.status) => Self::OAuth(e),
            Error::Api(e) if refused(e.status) => Self::Api(e),
            e => Self::unavailable(e.message()),
        }
    }
}

impl From<Failure> for Error {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::OAuth(e) => Self::OAuth(e),
            Failure::Api(e) => Self::Api(e),
            Failure::Unavailable(message) => Self::Unavailable {
                message,
                hint:
                    "Answer 503 and let the caller retry in a few seconds; the token may be fine."
                        .to_owned(),
            },
        }
    }
}

/// What a token is before anybody is asked.
enum Read {
    /// Forged, expired, issued to another app, or no token at all.
    NotLive,
    Access(Box<Claims>),
    /// Can only be asked about.
    Refresh,
}

enum Question {
    Answered(Box<Introspection>),
    Asked(watch::Receiver<Option<Outcome>>),
}

impl Shared {
    fn memory(&self) -> MutexGuard<'_, Memory> {
        lock(&self.memory)
    }

    async fn read(&self, token: &str) -> Result<Read> {
        if token.starts_with("sar_") {
            return Ok(Read::Refresh);
        }
        if !token.starts_with("eyJ") {
            return Ok(Read::NotLive);
        }
        let keys = match self.keys() {
            Some(keys) => keys,
            None => self.read_keys(None).await?,
        };
        let options = VerifyOptions::for_app(&self.app_id);
        let mut verified = verify_access_token(&keys, token, &options);
        if let Err(Error::Token(TokenError::UnknownKey { .. } | TokenError::BadSignature)) =
            verified
        {
            let newer = self.read_keys(Some(&keys)).await?;
            if !Arc::ptr_eq(&newer, &keys) {
                verified = verify_access_token(&newer, token, &options);
            }
        }
        match verified {
            // The leeway is for clocks that differ about when a token starts, not when it ends.
            Ok(claims) if claims.exp > now_unix() => Ok(Read::Access(Box::new(claims))),
            Ok(_) | Err(Error::Token(_)) => Ok(Read::NotLive),
            Err(e) => Err(e),
        }
    }

    fn keys(&self) -> Option<Arc<Jwks>> {
        self.keys
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Reads the signing keys again because `known` didn't help. Whoever comes while they are being
    /// read waits for them, and shortly after everybody gets the same ones.
    async fn read_keys(&self, known: Option<&Arc<Jwks>>) -> Result<Arc<Jwks>> {
        let mut last = self.reading_keys.lock().await;
        let current = self.keys();
        if let Some(current) = &current
            && known.is_none_or(|known| !Arc::ptr_eq(known, current))
        {
            return Ok(current.clone());
        }
        let again = match current {
            Some(_) => KEYS_AGAIN,
            None => FIRST_KEYS_AGAIN,
        };
        if let Some((at, worked)) = *last
            && at.elapsed() < again
        {
            return match current {
                Some(current) if worked => Ok(current),
                _ => Err(Failure::unavailable("its signing keys could not be read.").into()),
            };
        }
        let read = self.client.jwks().await;
        *last = Some((Instant::now(), read.is_ok()));
        let keys = Arc::new(read.map_err(|e| Error::from(Failure::unavailable(e.message())))?);
        *self.keys.write().unwrap_or_else(PoisonError::into_inner) = Some(keys.clone());
        Ok(keys)
    }

    /// Asks Accounts about `token`, or joins whoever is asking. A `live` question is always new.
    /// It runs in a task of its own: others may wait for it when this caller has gone away.
    fn question(
        self: &Arc<Self>,
        token: &str,
        claims: Option<Box<Claims>>,
        live: bool,
    ) -> Question {
        let key = key_of(token);
        let (tell, outcome) = watch::channel(None);
        let number = {
            let mut memory = self.memory();
            if !live {
                if let Some(answer) = memory.recall(&key) {
                    return Question::Answered(Box::new(answer));
                }
                let account = claims.as_ref().map(|c| c.sub.as_str());
                if let Some(outcome) = memory.join(&key, account) {
                    return Question::Asked(outcome);
                }
            }
            memory.ask(key, outcome.clone())
        };
        // Whatever ends the task, the question stops counting as open.
        let open = Open {
            shared: self.clone(),
            key,
            number,
        };
        let token = Secret::new(token);
        tokio::spawn(async move {
            let shared = &open.shared;
            let app = shared.client.as_app(&shared.app_id, shared.secret.expose());
            let outcome = match app.introspect(token.expose()).await {
                Ok(mut answer) => {
                    if answer.active {
                        answer.fid = answer.fid.or(claims.and_then(|c| c.fid));
                    }
                    shared.memory().answered(&key, number, &answer);
                    Ok(answer)
                }
                Err(e) => Err(Failure::from(e)),
            };
            drop(open);
            tell.send_replace(Some(outcome));
        });
        Question::Asked(outcome)
    }
}

/// A question that was asked and not answered yet.
struct Open {
    shared: Arc<Shared>,
    key: Key,
    number: u64,
}

impl Drop for Open {
    fn drop(&mut self) {
        self.shared.memory().closed(&self.key, self.number);
    }
}

/// Receives sign-outs for as long as the checker is there.
async fn follow(shared: Arc<Shared>) {
    // Every process has its own memory, so it is a receiver of its own.
    let name = format!("checker-{:032x}", rand::random::<u128>());
    let receiver = EventReceiver::new(
        shared.client.clone(),
        &shared.app_id,
        shared.secret.expose(),
        EventFeed::SignOuts,
        name,
    );
    let mut handler = |received| {
        shared.memory().hear(received);
        std::future::ready(Ok::<(), Infallible>(()))
    };
    loop {
        let connected = |connected| shared.memory().listening(connected);
        // Refused, for example by a Silicon Accounts that is too old. Asking still works.
        receiver.receive(&mut handler, connected).await;
        tokio::time::sleep(REFUSED_PAUSE).await;
    }
}

fn now_unix() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// What Accounts answered, and which of it still counts. No token is in here, only hashes.
struct Memory {
    options: TokenCheckerOptions,
    tokens: HashMap<Key, Entry>,
    /// The last number given to a question or a sign-out.
    last: u64,
    /// The questions without an answer yet, and when they were asked.
    open: BTreeMap<u64, Instant>,
    /// The number of each account's last sign-out, for as long as an older answer may exist.
    sign_outs: HashMap<String, u64>,
    /// The number of the last sign-out of any account.
    last_sign_out: u64,
    /// Answers to questions up to this number don't count, whoever they are about.
    forgotten: u64,
    /// Whether every sign-out so far was heard.
    connected: bool,
    /// Since when none was missed.
    complete_since: Option<Instant>,
    /// Before the feed broke last: from when to when no sign-out was missed.
    heard: Option<(Instant, Instant)>,
    swept: Instant,
}

#[derive(Default)]
struct Entry {
    answer: Option<Answer>,
    /// The latest open question about this token.
    asking: Option<(u64, watch::Receiver<Option<Outcome>>)>,
}

struct Answer {
    number: u64,
    /// When the question was asked, not answered: from then on a sign-out counts.
    asked: Instant,
    value: Introspection,
}

impl Memory {
    fn new(options: TokenCheckerOptions) -> Self {
        Self {
            options,
            tokens: HashMap::new(),
            last: 0,
            open: BTreeMap::new(),
            sign_outs: HashMap::new(),
            last_sign_out: 0,
            forgotten: 0,
            connected: false,
            complete_since: None,
            heard: None,
            swept: Instant::now(),
        }
    }

    /// The answer about a token, while it counts.
    fn recall(&self, key: &Key) -> Option<Introspection> {
        let answer = self.tokens.get(key)?.answer.as_ref()?;
        self.counts(answer).then(|| answer.value.clone())
    }

    fn counts(&self, answer: &Answer) -> bool {
        let value = &answer.value;
        let age = answer.asked.elapsed();
        if !value.active {
            return age < REMEMBER_INACTIVE;
        }
        let account = value.sub.as_deref().unwrap_or_default();
        if !self.asked_since_sign_out(answer.number, account)
            || value.exp.is_none_or(|exp| exp <= now_unix())
        {
            return false;
        }
        let announced = match value.token_type.as_deref() {
            Some("access_token") => true,
            Some("refresh_token") => self.options.never_refreshes && age < REMEMBER_REFRESH,
            _ => false,
        };
        let heard = announced
            && self.connected
            && self
                .complete_since
                .is_some_and(|since| answer.asked > since);
        heard || age.min(self.unheard(answer, announced)) < self.options.remember_for
    }

    /// For how long a sign-out may have gone unheard since this answer.
    fn unheard(&self, answer: &Answer, announced: bool) -> Duration {
        match self.heard {
            Some((from, until)) if announced && answer.asked > from => until.elapsed(),
            _ => Duration::MAX,
        }
    }

    fn listening(&mut self, connected: bool) {
        if self.connected && !connected {
            // A dead connection is noticed this late.
            self.heard = self.complete_since.zip(Instant::now().checked_sub(SILENCE));
        }
        self.connected = connected;
    }

    fn asked_since_sign_out(&self, number: u64, account: &str) -> bool {
        number > self.forgotten && self.sign_outs.get(account).is_none_or(|out| number > *out)
    }

    /// The open question about a token, unless its account signed out since it was asked.
    fn join(&self, key: &Key, account: Option<&str>) -> Option<watch::Receiver<Option<Outcome>>> {
        let (number, outcome) = self.tokens.get(key)?.asking.as_ref()?;
        let fresh = match account {
            Some(account) => self.asked_since_sign_out(*number, account),
            None => *number > self.last_sign_out,
        };
        fresh.then(|| outcome.clone())
    }

    /// Notes a new question about a token and returns its number.
    fn ask(&mut self, key: Key, outcome: watch::Receiver<Option<Outcome>>) -> u64 {
        self.last += 1;
        self.open.insert(self.last, Instant::now());
        self.tokens.entry(key).or_default().asking = Some((self.last, outcome));
        self.last
    }

    /// Remembers an answer, unless a newer question was answered already.
    fn answered(&mut self, key: &Key, number: u64, value: &Introspection) {
        let Some(asked) = self.open.get(&number).copied() else {
            return;
        };
        let entry = self.tokens.entry(*key).or_default();
        if entry.answer.as_ref().is_none_or(|a| a.number < number) {
            entry.answer = Some(Answer {
                number,
                asked,
                value: value.clone(),
            });
        }
        if self.tokens.len() > self.options.max_tokens || self.swept.elapsed() >= SWEEP_EVERY {
            self.sweep();
        }
    }

    /// A question is over, answered or not.
    fn closed(&mut self, key: &Key, number: u64) {
        self.open.remove(&number);
        if let Some(entry) = self.tokens.get_mut(key) {
            if entry.asking.as_ref().is_some_and(|(n, _)| *n == number) {
                entry.asking = None;
            }
            if entry.asking.is_none() && entry.answer.is_none() {
                self.tokens.remove(key);
            }
        }
    }

    fn hear(&mut self, received: Received) {
        match received {
            Received::Event(event) => match event.data["account_uuid"].as_str() {
                Some(account) => self.signed_out(account.to_owned()),
                // It might have been about anybody.
                None => self.forget_everybody(),
            },
            // Sign-outs may be missing before now.
            Received::Reset => self.complete_since = Some(Instant::now()),
        }
    }

    fn forget_everybody(&mut self) {
        self.last += 1;
        self.last_sign_out = self.last;
        self.forgotten = self.last;
        self.sign_outs.clear();
    }

    /// Nothing asked before now counts for this account any more, also when its answer is still on
    /// the way.
    fn signed_out(&mut self, account: String) {
        self.last += 1;
        self.last_sign_out = self.last;
        self.sign_outs.insert(account, self.last);
        if self.sign_outs.len() > self.options.max_tokens {
            self.sweep();
        }
        // Too many while a question is open: forget everybody's answers instead of growing.
        if self.sign_outs.len() > self.options.max_tokens {
            self.forget_everybody();
        }
    }

    /// Throws away what doesn't count any more and, when that isn't enough, the oldest answers.
    fn sweep(&mut self) {
        self.swept = Instant::now();
        let mut tokens = std::mem::take(&mut self.tokens);
        tokens.retain(|_, entry| {
            entry.answer = entry.answer.take().filter(|a| self.counts(a));
            entry.answer.is_some() || entry.asking.is_some()
        });
        if tokens.len() > self.options.max_tokens {
            // An eighth more than needed, so this doesn't happen for every new token.
            let keep = self.options.max_tokens - self.options.max_tokens / 8;
            let mut asked: Vec<Instant> = tokens
                .values()
                .filter_map(|entry| entry.answer.as_ref().map(|a| a.asked))
                .collect();
            asked.sort_unstable_by(|a, b| b.cmp(a));
            if let Some(oldest) = asked.get(keep).copied() {
                tokens.retain(|_, entry| {
                    entry.asking.is_some()
                        || entry.answer.as_ref().is_some_and(|a| a.asked > oldest)
                });
            }
        }
        self.tokens = tokens;
        // Every answer kept is newer than its account's sign-out. Only an open question can still
        // bring an older one.
        let oldest_open = self.open.keys().next().copied();
        self.sign_outs
            .retain(|_, out| oldest_open.is_some_and(|open| open < *out));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receiver::AccountsEvent;

    const MINUTE: Duration = Duration::from_secs(60);

    fn memory(max_tokens: usize) -> Memory {
        Memory::new(TokenCheckerOptions {
            max_tokens,
            ..Default::default()
        })
    }

    fn active(account: &str) -> Introspection {
        Introspection {
            active: true,
            token_type: Some("access_token".into()),
            sub: Some(account.into()),
            exp: Some(now_unix() + 86_400),
            ..Default::default()
        }
    }

    /// Asks about `token`; answer with `answered` and `closed`.
    fn ask(memory: &mut Memory, token: &str) -> (Key, u64) {
        let key = key_of(token);
        (key, memory.ask(key, watch::channel(None).1))
    }

    fn remember(memory: &mut Memory, token: &str, answer: &Introspection) {
        let (key, number) = ask(memory, token);
        memory.answered(&key, number, answer);
        memory.closed(&key, number);
    }

    /// The feed is there.
    fn hears(memory: &mut Memory) {
        memory.hear(Received::Reset);
        memory.listening(true);
    }

    fn event(data: serde_json::Value) -> Received {
        Received::Event(AccountsEvent {
            id: 1,
            event_type: "signed_out".into(),
            data,
        })
    }

    fn signed_out(account: &str) -> Received {
        event(serde_json::json!({"account_uuid": account}))
    }

    fn known(memory: &Memory, token: &str) -> bool {
        memory.recall(&key_of(token)).is_some()
    }

    #[tokio::test(start_paused = true)]
    async fn without_the_feed_an_answer_counts_for_three_minutes() {
        let mut m = memory(10);
        remember(&mut m, "a", &active("ada"));
        tokio::time::advance(3 * MINUTE - Duration::from_secs(1)).await;
        assert!(known(&m, "a"));
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(!known(&m, "a"));
    }

    #[tokio::test(start_paused = true)]
    async fn with_the_feed_it_counts_until_the_token_expires() {
        let mut m = memory(10);
        remember(&mut m, "before", &active("ada"));
        hears(&mut m);
        tokio::time::advance(Duration::from_secs(1)).await;
        remember(&mut m, "after", &active("ada"));
        let refresh = Introspection {
            token_type: Some("refresh_token".into()),
            ..active("kim")
        };
        remember(&mut m, "refresh", &refresh);
        tokio::time::advance(60 * MINUTE).await;
        assert!(!known(&m, "before"), "asked before the feed was there");
        assert!(known(&m, "after"));
        assert!(!known(&m, "refresh"), "its exchange isn't announced");

        // An app that never exchanges its refresh tokens.
        m.options.never_refreshes = true;
        remember(&mut m, "kept", &refresh);
        tokio::time::advance(30 * MINUTE - Duration::from_secs(1)).await;
        assert!(known(&m, "kept"));
        m.listening(false);
        assert!(known(&m, "kept"), "it was so until the feed broke");
        m.listening(true);
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(!known(&m, "kept"), "a new name must arrive");
        remember(&mut m, "kept", &refresh);
        m.hear(signed_out("kim"));
        assert!(!known(&m, "kept"));

        // Tokens expire by the clock on the wall, which a paused test can't move.
        let ended = Introspection {
            exp: Some(now_unix()),
            ..active("ada")
        };
        remember(&mut m, "ended", &ended);
        assert!(!known(&m, "ended"));

        // The feed is lost, maybe up to 45 seconds ago: the old answer has the rest of 3 minutes, and
        // a new one all of them.
        remember(&mut m, "young", &active("bob"));
        m.listening(false);
        tokio::time::advance(3 * MINUTE - SILENCE - Duration::from_secs(1)).await;
        // Trying again and failing doesn't make it longer.
        m.listening(false);
        assert!(known(&m, "after"));
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(!known(&m, "after"));
        assert!(known(&m, "young"));
        tokio::time::advance(SILENCE).await;
        assert!(!known(&m, "young"));

        // It is back, and said what was missed: answers about the others count again.
        m.hear(signed_out("ada"));
        assert!(!known(&m, "young"), "not before everything was heard");
        m.listening(true);
        assert!(!known(&m, "after"));
        assert!(known(&m, "young"));

        // It was away for too long, so it doesn't know what was missed since it was lost.
        m.listening(false);
        m.hear(Received::Reset);
        m.listening(true);
        assert!(known(&m, "young"));
        tokio::time::advance(3 * MINUTE - SILENCE).await;
        assert!(!known(&m, "young"));
        tokio::time::advance(Duration::from_secs(1)).await;
        remember(&mut m, "young", &active("bob"));
        tokio::time::advance(60 * MINUTE).await;
        assert!(known(&m, "young"));
        // A sign-out that can't be read might be about anybody.
        m.hear(event(serde_json::Value::Null));
        assert!(!known(&m, "young"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_sign_out_forgets_answers_that_are_still_on_the_way() {
        let mut m = memory(10);
        hears(&mut m);
        remember(&mut m, "a", &active("ada"));
        remember(&mut m, "b", &active("bob"));
        let (key, number) = ask(&mut m, "a2");
        assert!(m.join(&key, Some("ada")).is_some());
        assert!(m.join(&key, None).is_some());
        m.signed_out("ada".into());
        assert!(!known(&m, "a"));
        assert!(known(&m, "b"));
        assert!(m.join(&key, Some("ada")).is_none(), "ask again instead");
        assert!(m.join(&key, None).is_none());
        m.answered(&key, number, &active("ada"));
        m.closed(&key, number);
        assert!(!known(&m, "a2"), "Accounts was asked before the sign-out");
        // The next question counts, also after the sign-out itself was forgotten.
        remember(&mut m, "a2", &active("ada"));
        assert!(known(&m, "a2"));
        m.sweep();
        assert!(m.sign_outs.is_empty());
        assert!(known(&m, "a2") && !known(&m, "a"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_sweep_keeps_the_sign_outs_an_open_question_needs() {
        let mut m = memory(10);
        let (key, number) = ask(&mut m, "a");
        m.signed_out("ada".into());
        m.sweep();
        m.answered(&key, number, &active("ada"));
        assert!(!known(&m, "a"));
    }

    #[tokio::test(start_paused = true)]
    async fn an_older_answer_never_replaces_a_newer_one() {
        let mut m = memory(10);
        let (key, first) = ask(&mut m, "a");
        let (_, second) = ask(&mut m, "a");
        m.answered(&key, second, &inactive());
        m.closed(&key, second);
        m.answered(&key, first, &active("ada"));
        m.closed(&key, first);
        assert_eq!(m.recall(&key), Some(inactive()));
        tokio::time::advance(REMEMBER_INACTIVE).await;
        assert!(!known(&m, "a"), "inactive answers are remembered briefly");
    }

    #[tokio::test(start_paused = true)]
    async fn memory_is_bounded() {
        let mut m = memory(80);
        hears(&mut m);
        for i in 0..1_000 {
            tokio::time::advance(Duration::from_millis(1)).await;
            remember(&mut m, &format!("t{i}"), &active(&format!("u{i}")));
            assert!(m.tokens.len() <= 80);
        }
        assert!(known(&m, "t999"), "the newest answers stay");
        assert!(!known(&m, "t0"));

        // Sign-outs are bounded too, even while a question stays open.
        let (key, number) = ask(&mut m, "open");
        for i in 0..1_000 {
            m.signed_out(format!("u{i}"));
            assert!(m.sign_outs.len() <= 80);
        }
        m.answered(&key, number, &active("u5"));
        assert!(!known(&m, "open"));
        m.closed(&key, number);
        assert!(m.open.is_empty());

        // A question without an answer leaves nothing behind.
        let (key, number) = ask(&mut m, "failed");
        m.closed(&key, number);
        assert!(!m.tokens.contains_key(&key));

        // Expired answers go without being asked for.
        remember(&mut m, "last", &active("ada"));
        m.listening(false);
        tokio::time::advance(3 * MINUTE).await;
        remember(&mut m, "next", &active("ada"));
        assert_eq!(m.tokens.len(), 1);
    }
}
