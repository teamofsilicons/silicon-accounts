//! `TokenChecker` and `EventReceiver` against a fake Silicon Accounts whose answers, keys and events
//! the test controls. The rules that count in minutes are tested with paused time in `src/checker.rs`.

#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::body::Body;
use axum::extract::{Form, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::SigningKey;
use ed25519_dalek::pkcs8::EncodePrivateKey as _;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde_json::{Value, json};
use silicon_accounts_client::{
    AccountsClient, Error, EventFeed, EventReceiver, Received, TokenChecker, TokenCheckerOptions,
};
use tokio::sync::{Semaphore, mpsc};

const APP: &str = "briefcase";
const SECRET: &str = "sa_app_briefcase_test_only";

#[derive(Clone)]
struct Fake {
    url: String,
    state: Arc<Mutex<FakeState>>,
    /// Introspections wait for a permit of this.
    gate: Arc<Semaphore>,
}

struct FakeState {
    keys: Vec<SigningKey>,
    key_reads: usize,
    introspections: usize,
    ended: Vec<String>,
    /// Introspection answers with this instead.
    failure: Option<(u16, Value)>,
    has_feed: bool,
    feeds: Vec<mpsc::UnboundedSender<String>>,
    /// The events so far; an event's id is its place, from 1.
    events: Vec<String>,
    /// What each receiver acknowledged.
    acked: HashMap<String, usize>,
    /// Every acknowledgement that arrived, also those that were refused.
    acks: Vec<usize>,
    refuse_acks: bool,
}

fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn kid(key: &SigningKey) -> String {
    format!("key-{}", key.to_bytes()[0])
}

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

impl Fake {
    async fn start() -> Fake {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fake = Fake {
            url: format!("http://{}", listener.local_addr().unwrap()),
            state: Arc::new(Mutex::new(FakeState {
                keys: vec![key(1)],
                key_reads: 0,
                introspections: 0,
                ended: vec![],
                failure: None,
                has_feed: true,
                feeds: vec![],
                events: vec![],
                acked: HashMap::new(),
                acks: vec![],
                refuse_acks: false,
            })),
            gate: Arc::new(Semaphore::new(Semaphore::MAX_PERMITS)),
        };
        let app = axum::Router::new()
            .route("/.well-known/openid-configuration", get(discovery))
            .route("/.well-known/jwks.json", get(jwks))
            .route("/v1/oauth/introspect", post(introspect))
            .route("/v1/events/stream", get(feed))
            .route("/v1/events/ack", post(acknowledge))
            .with_state(fake.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        fake
    }

    fn state<T>(&self, change: impl FnOnce(&mut FakeState) -> T) -> T {
        change(&mut self.state.lock().unwrap())
    }

    fn checker(&self) -> TokenChecker {
        self.checker_with(TokenCheckerOptions::default())
    }

    fn checker_with(&self, options: TokenCheckerOptions) -> TokenChecker {
        let client = AccountsClient::builder()
            .base_url(&self.url)
            .max_retries(0)
            .build()
            .unwrap();
        TokenChecker::with_options(client, APP, SECRET, options)
    }

    fn token(&self, account: &str) -> String {
        self.token_with(&key(1), json!({"sub": account}))
    }

    fn token_with(&self, key: &SigningKey, claims: Value) -> String {
        let mut all = json!({
            "iss": self.url, "aud": APP, "sub": "ada", "iat": now(), "nbf": now(),
            "exp": now() + 1800, "jti": rand::random::<u64>().to_string(), "scope": "profile",
            "kind": "carbon", "id": "c:ada", "mid": "briefcase:ada",
            "fid": "0192a000-0000-7000-8000-000000000001",
        });
        for (name, value) in claims.as_object().unwrap() {
            all[name] = value.clone();
        }
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(kid(key));
        let der = key.to_pkcs8_der().unwrap();
        encode(&header, &all, &EncodingKey::from_ed_der(der.as_bytes())).unwrap()
    }

    fn introspections(&self) -> usize {
        self.state(|s| s.introspections)
    }

    fn tell(&self, frame: &str) {
        let frame = format!("{frame}\n\n");
        self.state(|s| s.feeds.retain(|feed| feed.send(frame.clone()).is_ok()));
    }

    /// Something happens.
    fn event(&self, event: &str, data: &str) {
        let frame = self.state(|s| {
            let id = s.events.len() + 1;
            let frame = format!("event: {event}\ndata: {data}\nid: {id}");
            s.events.push(frame.clone());
            frame
        });
        self.tell(&frame);
    }

    fn sign_out(&self, account: &str) {
        self.state(|s| s.ended.push(account.into()));
        self.event("signed_out", &json!({"account_uuid": account}).to_string());
    }
}

async fn discovery(State(fake): State<Fake>) -> Json<Value> {
    let url = &fake.url;
    Json(json!({
        "issuer": url, "jwks_uri": format!("{url}/.well-known/jwks.json"),
        "authorization_endpoint": format!("{url}/v1/oauth/authorize"),
        "token_endpoint": format!("{url}/v1/oauth/token"),
        "userinfo_endpoint": format!("{url}/v1/oauth/userinfo"),
        "revocation_endpoint": format!("{url}/v1/oauth/revoke"),
        "introspection_endpoint": format!("{url}/v1/oauth/introspect"),
    }))
}

async fn jwks(State(fake): State<Fake>) -> Json<Value> {
    fake.state(|s| {
        s.key_reads += 1;
        let keys: Vec<Value> = s
            .keys
            .iter()
            .map(|k| {
                json!({"kty": "OKP", "crv": "Ed25519", "alg": "EdDSA", "use": "sig", "kid": kid(k),
                       "x": URL_SAFE_NO_PAD.encode(k.verifying_key().to_bytes())})
            })
            .collect();
        Json(json!({"keys": keys}))
    })
}

async fn introspect(
    State(fake): State<Fake>,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    // Decided now, answered when the gate lets it through: that is the race with a sign-out.
    let token = &form["token"];
    let claims: Value = match token.split('.').nth(1) {
        Some(part) => serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap(),
        None => json!({"sub": "ada", "exp": now() + 1800}),
    };
    let sub = claims["sub"].as_str().unwrap().to_owned();
    let answer = fake.state(|s| {
        s.introspections += 1;
        if let Some((status, body)) = &s.failure {
            let status = StatusCode::from_u16(*status).unwrap();
            return (status, Json(body.clone())).into_response();
        }
        if s.ended.contains(&sub) {
            return Json(json!({"active": false})).into_response();
        }
        let kind = match token.starts_with("sar_") {
            true => "refresh_token",
            false => "access_token",
        };
        Json(json!({"active": true, "token_type": kind, "sub": sub, "exp": claims["exp"],
                    "client_id": APP, "aud": APP, "kind": "carbon", "id": "c:ada", "scope": "profile"}))
        .into_response()
    });
    fake.gate.acquire().await.unwrap().forget();
    answer
}

async fn acknowledge(State(fake): State<Fake>, Json(ack): Json<Value>) -> StatusCode {
    let id = usize::try_from(ack["id"].as_u64().unwrap()).unwrap();
    fake.state(|s| {
        s.acks.push(id);
        if s.refuse_acks {
            return StatusCode::SERVICE_UNAVAILABLE;
        }
        s.acked.insert(ack["receiver"].as_str().unwrap().into(), id);
        StatusCode::NO_CONTENT
    })
}

async fn feed(State(fake): State<Fake>, Query(query): Query<HashMap<String, String>>) -> Response {
    let (tx, rx) = mpsc::unbounded_channel::<String>();
    let open = fake.state(|s| {
        if s.has_feed {
            let start = query.get("after").map(|after| after.parse().unwrap());
            let mut text = "retry: 5000\n: connected\n\n".to_owned();
            let from = match s.acked.get(&query["receiver"]).copied().or(start) {
                Some(acked) => acked,
                None => {
                    let latest = s.events.len();
                    text += &format!("event: reset\ndata: {{}}\nid: {latest}\n\n");
                    latest
                }
            };
            for event in &s.events[from..] {
                text += &format!("{event}\n\n");
            }
            tx.send(text + "event: ready\ndata: {}\n\n").unwrap();
            s.feeds.push(tx);
        }
        s.has_feed
    });
    if !open {
        return StatusCode::NOT_FOUND.into_response();
    }
    let frames = futures::stream::unfold(rx, |mut rx| async move {
        let frame = rx.recv().await?;
        Some((Ok::<_, Infallible>(frame), rx))
    });
    let content = [("content-type", "text/event-stream")];
    (content, Body::from_stream(frames)).into_response()
}

/// Waits until `done`, for things that happen in the checker's own tasks.
async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..1_000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("waited too long until {what}");
}

/// A checker that is connected to the feed.
async fn listening(fake: &Fake) -> TokenChecker {
    let checker = fake.checker();
    assert!(!checker.check("nonsense").await.unwrap().active);
    until("the feed is open", || checker.hears_sign_outs()).await;
    checker
}

#[tokio::test]
async fn a_token_is_asked_about_once_until_its_account_signs_out() {
    let fake = Fake::start().await;
    let checker = listening(&fake).await;
    let (ada, bob) = (fake.token("ada"), fake.token("bob"));
    for _ in 0..50 {
        assert!(checker.check(&ada).await.unwrap().active);
        assert!(checker.clone().check(&bob).await.unwrap().active);
    }
    assert_eq!(fake.introspections(), 2);
    let token = checker.check(&ada).await.unwrap();
    assert_eq!(token.sub.as_deref(), Some("ada"));
    assert_eq!(token.client_id.as_deref(), Some(APP));
    assert_eq!(token.token_type.as_deref(), Some("access_token"));
    assert_eq!(
        token.fid.as_deref(),
        Some("0192a000-0000-7000-8000-000000000001")
    );

    fake.sign_out("ada");
    // The event travels on its own connection, so give it a moment.
    let mut active = true;
    for _ in 0..400 {
        active = checker.check(&ada).await.unwrap().active;
        if !active {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(!active);
    assert_eq!(fake.introspections(), 3);
    assert!(checker.check(&bob).await.unwrap().active);
    assert_eq!(fake.introspections(), 3, "bob is still known");
}

#[tokio::test]
async fn forged_expired_and_foreign_tokens_cost_no_request() {
    let fake = Fake::start().await;
    let checker = fake.checker();
    let mut forged = fake.token("ada");
    forged.truncate(forged.len() - 8);
    forged.push_str("AAAAAAAA");
    for token in [
        String::new(),
        "eyJ".into(),
        "sa_app_not_a_token".into(),
        forged,
        fake.token_with(&key(1), json!({"exp": now() - 1})),
        fake.token_with(&key(1), json!({"aud": "other-app"})),
        fake.token_with(&key(1), json!({"iss": "https://accounts.example"})),
        fake.token_with(&key(1), json!({"nbf": now() + 600})),
    ] {
        let answer = checker.check(&token).await.unwrap();
        assert!(!answer.active, "{token}");
        assert!(!checker.check_live(&token).await.unwrap().active);
    }
    assert_eq!(fake.introspections(), 0);
}

#[tokio::test]
async fn unknown_keys_make_it_read_the_key_set_again_but_rarely() {
    let fake = Fake::start().await;
    let checker = fake.checker();
    assert!(checker.check(&fake.token("ada")).await.unwrap().active);
    assert_eq!(fake.state(|s| s.key_reads), 1);
    // Right after reading them, nobody can make it read them again.
    for seed in 10..30 {
        let forged = fake.token_with(&key(seed), json!({}));
        assert!(!checker.check(&forged).await.unwrap().active);
    }
    assert_eq!(fake.state(|s| s.key_reads), 1);

    // A checker that has known its keys for a while reads them when a new one appears. 31 seconds
    // pass on tokio's clock only.
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(31)).await;
    tokio::time::resume();
    fake.state(|s| s.keys.push(key(2)));
    let new = fake.token_with(&key(2), json!({"sub": "bob"}));
    let checks = (0..20).map(|_| checker.check(&new));
    for answer in futures::future::join_all(checks).await {
        assert!(answer.unwrap().active);
    }
    assert_eq!(fake.state(|s| s.key_reads), 2, "one read for everybody");
}

#[tokio::test]
async fn callers_of_the_same_token_share_one_request() {
    let fake = Fake::start().await;
    let checker = fake.checker();
    let token = fake.token("ada");
    fake.gate.forget_permits(Semaphore::MAX_PERMITS);
    let impatient = tokio::time::timeout(Duration::from_millis(50), checker.check(&token));
    assert!(impatient.await.is_err());
    // Its caller is gone, but the request is still the one everybody waits for.
    let checks = futures::future::join_all((0..100).map(|_| checker.check(&token)));
    let open = async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        fake.gate.add_permits(1);
    };
    let (answers, ()) = tokio::join!(checks, open);
    assert!(answers.into_iter().all(|a| a.unwrap().active));
    assert_eq!(fake.introspections(), 1);
}

#[tokio::test]
async fn an_answer_from_before_a_sign_out_is_not_remembered() {
    let fake = Fake::start().await;
    let checker = listening(&fake).await;
    let token = fake.token("ada");
    fake.gate.forget_permits(Semaphore::MAX_PERMITS);
    let early = tokio::spawn({
        let (checker, token) = (checker.clone(), token.clone());
        async move { checker.check(&token).await }
    });
    until("Accounts was asked", || fake.introspections() == 1).await;
    // Accounts decided "active"; the sign-out overtakes that answer.
    fake.sign_out("ada");
    tokio::time::sleep(Duration::from_millis(200)).await;
    // Whoever asks now doesn't join the old question.
    let late = tokio::spawn({
        let (checker, token) = (checker.clone(), token.clone());
        async move { checker.check(&token).await }
    });
    until("Accounts was asked again", || fake.introspections() == 2).await;
    fake.gate.add_permits(10);
    assert!(early.await.unwrap().unwrap().active, "asked before the end");
    assert!(!late.await.unwrap().unwrap().active);
    assert!(!checker.check(&token).await.unwrap().active);
}

#[tokio::test]
async fn check_live_always_asks_and_updates_what_is_known() {
    let fake = Fake::start().await;
    let checker = fake.checker();
    let token = fake.token("ada");
    assert!(checker.check(&token).await.unwrap().active);
    assert!(checker.check_live(&token).await.unwrap().active);
    assert_eq!(fake.introspections(), 2);
    // Ended, but the feed hasn't said so.
    fake.state(|s| s.ended.push("ada".into()));
    assert!(checker.check(&token).await.unwrap().active);
    assert!(!checker.check_live(&token).await.unwrap().active);
    assert!(!checker.check(&token).await.unwrap().active);
    assert_eq!(fake.introspections(), 3);
}

#[tokio::test]
async fn an_outage_is_unavailable_and_never_active() {
    let fake = Fake::start().await;
    let checker = fake.checker();
    let (known, unknown) = (fake.token("ada"), fake.token("bob"));
    assert!(checker.check(&known).await.unwrap().active);
    for status in [500, 503, 429] {
        let body = json!({"error": "temporarily_unavailable", "error_description": "Later."});
        fake.state(|s| s.failure = Some((status, body)));
        assert!(checker.check(&known).await.unwrap().active, "remembered");
        for answer in [
            checker.check(&unknown).await,
            checker.check_live(&known).await,
        ] {
            let error = answer.unwrap_err();
            assert!(matches!(error, Error::Unavailable { .. }), "{error:?}");
            assert_eq!(error.code(), "unavailable");
            assert!(!format!("{error} {error:?}").contains("eyJ"));
        }
    }
    // A wrong secret is the app's mistake and says so.
    let body = json!({"error": "invalid_client", "error_description": "Wrong secret."});
    fake.state(|s| s.failure = Some((401, body)));
    let error = checker.check(&unknown).await.unwrap_err();
    assert_eq!(error.code(), "invalid_client", "{error:?}");
    // Failures aren't remembered.
    fake.state(|s| s.failure = None);
    assert!(checker.check(&unknown).await.unwrap().active);

    // Nothing answers at all, not even with keys.
    let nobody = AccountsClient::builder()
        .base_url("http://127.0.0.1:9")
        .max_retries(0)
        .build()
        .unwrap();
    let checker = TokenChecker::new(nobody, APP, SECRET);
    let error = checker.check(&known).await.unwrap_err();
    assert_eq!(error.code(), "unavailable");
}

#[tokio::test]
async fn it_works_without_the_feed_and_connects_again_when_it_ends() {
    let fake = Fake::start().await;
    // An older Silicon Accounts has no feed.
    fake.state(|s| s.has_feed = false);
    let checker = fake.checker();
    let token = fake.token("ada");
    for _ in 0..10 {
        assert!(checker.check(&token).await.unwrap().active);
    }
    assert!(!checker.hears_sign_outs());
    assert_eq!(fake.introspections(), 1);

    fake.state(|s| s.has_feed = true);
    let checker = listening(&fake).await;
    assert!(checker.check(&token).await.unwrap().active);
    fake.tell("event: stream.closed\ndata: {\"reason\":\"server_restarting\",\"message\":\"\"}");
    until("it notices", || !checker.hears_sign_outs()).await;
    until("it connects again", || checker.hears_sign_outs()).await;
    // A connection that just breaks.
    fake.state(|s| s.feeds.clear());
    until("it notices", || !checker.hears_sign_outs()).await;
    until("it connects again", || checker.hears_sign_outs()).await;
    // What it missed is told when it is back.
    fake.state(|s| s.feeds.clear());
    until("it notices", || !checker.hears_sign_outs()).await;
    fake.sign_out("ada");
    until("it connects again", || checker.hears_sign_outs()).await;
    assert!(!checker.check(&token).await.unwrap().active);

    // The last clone takes the connection with it.
    let clone = checker.clone();
    drop(checker);
    assert!(clone.hears_sign_outs());
    drop(clone);
    until("the feed is closed", || {
        fake.state(|s| s.feeds.iter().all(mpsc::UnboundedSender::is_closed))
    })
    .await;
}

/// Runs a receiver named "main" whose handler writes down what it gets, and fails on what `fails`
/// says.
fn receive(
    fake: &Fake,
    after: Option<i64>,
    fails: impl Fn(&Received) -> bool + Send + Sync + 'static,
) -> (Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<Error>) {
    let client = AccountsClient::builder()
        .base_url(&fake.url)
        .max_retries(0)
        .build()
        .unwrap();
    let mut receiver = EventReceiver::new(client, APP, SECRET, EventFeed::WorkEvents, "main");
    if let Some(after) = after {
        receiver = receiver.starting_after(after);
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let notes = seen.clone();
    let task = tokio::spawn(async move {
        receiver
            .run(|received| {
                let failed = fails(&received);
                let note = match &received {
                    Received::Event(e) => format!("{} {} {}", e.id, e.event_type, e.data),
                    other => format!("{other:?}"),
                };
                let notes = notes.clone();
                async move {
                    tokio::task::yield_now().await;
                    notes.lock().unwrap().push(note);
                    if failed { Err("later") } else { Ok(()) }
                }
            })
            .await
    });
    (seen, task)
}

#[tokio::test]
async fn a_receiver_handles_then_acknowledges_and_goes_on_where_it_was() {
    let fake = Fake::start().await;
    fake.event("one", "1");
    fake.event("two", "2");
    let acked = || fake.state(|s| s.acked.get("main").copied());
    let (seen, task) = receive(&fake, Some(0), |_| false);
    until("both are acknowledged", || acked() == Some(2)).await;
    assert_eq!(*seen.lock().unwrap(), ["1 one 1", "2 two 2"]);
    // Sent again: acknowledged again, not handled again.
    fake.tell("event: two\ndata: 2\nid: 2");
    until("it is acknowledged again", || {
        fake.state(|s| s.acks.ends_with(&[2, 2]))
    })
    .await;
    // The acknowledgement is lost, with it the stream; the event comes again and isn't handled again.
    fake.state(|s| s.refuse_acks = true);
    fake.event("three", "3");
    until("three is refused", || fake.state(|s| s.acks.contains(&3))).await;
    assert_eq!(acked(), Some(2));
    fake.state(|s| s.refuse_acks = false);
    until("three is acknowledged", || acked() == Some(3)).await;
    assert_eq!(*seen.lock().unwrap(), ["1 one 1", "2 two 2", "3 three 3"]);
    task.abort();
    until("the stream is closed", || {
        fake.state(|s| s.feeds.iter().all(mpsc::UnboundedSender::is_closed))
    })
    .await;

    // The next process gets what happened meanwhile, wherever it says it would start.
    fake.event("four", "4");
    let (seen, _task) = receive(&fake, Some(0), |_| false);
    until("four is acknowledged", || acked() == Some(4)).await;
    assert_eq!(*seen.lock().unwrap(), ["4 four 4"]);
}

#[tokio::test]
async fn what_the_handler_could_not_do_comes_again_and_nothing_overtakes_it() {
    let fake = Fake::start().await;
    fake.event("old", "0");
    let left = std::sync::atomic::AtomicI32::new(2);
    let (seen, _task) = receive(&fake, None, move |received| {
        matches!(received, Received::Event(e) if e.event_type == "hard")
            && left.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) > 0
    });
    until("it is connected", || fake.state(|s| s.acks == [1])).await;
    fake.state(|s| {
        for (id, event) in [(2, "easy"), (3, "hard"), (4, "after")] {
            s.events
                .push(format!("event: {event}\ndata: null\nid: {id}"));
        }
        let all = s.events[1..].join("\n\n") + "\n\n";
        s.feeds[0].send(all).unwrap();
    });
    until("all is done", || fake.state(|s| s.acked["main"] == 4)).await;
    let (reset, easy, hard, after) = ("Reset", "2 easy null", "3 hard null", "4 after null");
    assert_eq!(
        *seen.lock().unwrap(),
        [reset, easy, hard, hard, hard, after]
    );
    assert_eq!(fake.state(|s| s.acks.clone()), [1, 2, 4]);
}

#[tokio::test]
async fn a_receiver_that_is_refused_ends_with_the_reason() {
    let fake = Fake::start().await;
    fake.state(|s| s.has_feed = false);
    let (seen, task) = receive(&fake, None, |_| false);
    let error = tokio::time::timeout(Duration::from_secs(5), task).await;
    let error = error.expect("it ends").unwrap();
    assert!(
        matches!(error, Error::Api(ref e) if e.status == 404),
        "{error:?}"
    );
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn refresh_tokens_can_be_checked_too() {
    let fake = Fake::start().await;
    let checker = fake.checker();
    for _ in 0..5 {
        let answer = checker.check("sar_test_only").await.unwrap();
        assert!(answer.active);
        assert_eq!(answer.token_type.as_deref(), Some("refresh_token"));
    }
    assert_eq!(fake.introspections(), 1);
}

#[tokio::test]
async fn debug_shows_no_secret_and_no_token() {
    let fake = Fake::start().await;
    let checker = fake.checker();
    let token = fake.token("ada");
    checker.check(&token).await.unwrap();
    let shown = format!("{checker:?}");
    assert!(shown.contains(APP), "{shown}");
    assert!(
        !shown.contains(SECRET) && !shown.contains(&token),
        "{shown}"
    );
}

/// What the checker is for. Run with `--nocapture` to see the numbers.
#[tokio::test]
async fn a_thousand_checks_of_twenty_tokens() {
    let fake = Fake::start().await;
    let tokens: Vec<String> = (0..20).map(|i| fake.token(&format!("u{i}"))).collect();
    let client = AccountsClient::builder()
        .base_url(&fake.url)
        .build()
        .unwrap();
    for i in 0..1_000 {
        let app = client.as_app(APP, SECRET);
        assert!(app.introspect(&tokens[i % 20]).await.unwrap().active);
    }
    let before = fake.introspections();
    let checker = listening(&fake).await;
    for i in 0..1_000 {
        assert!(checker.check(&tokens[i % 20]).await.unwrap().active);
    }
    let after = fake.introspections() - before;
    println!("introspections for 1,000 checks of 20 tokens: {before} before, {after} after");
    assert_eq!((before, after), (1_000, 20));
}

/// An idle connection can break just when it is used again. Asking about a token changes nothing, so
/// it is asked again, but nobody waits for a second timeout.
#[tokio::test]
async fn a_broken_connection_is_no_outage() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = AccountsClient::builder()
        .base_url(format!("http://{}", listener.local_addr().unwrap()))
        .timeout(Duration::from_millis(400))
        .build()
        .unwrap();
    let asked = Arc::new(Mutex::new(0));
    let counted = asked.clone();
    tokio::spawn(async move {
        let mut open = vec![];
        for number in 1.. {
            let (mut connection, _) = listener.accept().await.unwrap();
            let mut request = vec![];
            while !String::from_utf8_lossy(&request).contains("token=") {
                assert!(connection.read_buf(&mut request).await.unwrap() > 0);
            }
            *counted.lock().unwrap() = number;
            if number == 2 {
                let answer = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 16\r\nconnection: close\r\n\r\n{\"active\":false}";
                connection.write_all(answer.as_bytes()).await.unwrap();
            } else if number > 2 {
                // Never answered.
                open.push(connection);
            }
        }
    });
    let app = client.as_app(APP, SECRET);
    assert!(!app.introspect("sar_one").await.unwrap().active);
    assert_eq!(*asked.lock().unwrap(), 2);
    app.introspect("sar_two").await.unwrap_err();
    assert_eq!(*asked.lock().unwrap(), 3);
}
