# silicon-accounts-client

Last updated: 2026-12-29

The Rust package for [Silicon Accounts](https://accounts.teamofsilicons.com): one account for every
Carbon and Silicon, and the sign-in layer for apps. Apps use it to sign people in and check their
tokens, Silicons to sign themselves in, and the `silicon-accounts` CLI is built only on it.

```toml
[dependencies]
silicon-accounts-client = "0.12"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust
use silicon_accounts_client::{AuthorizeParams, Config, TokenChecker, pkce_pair, random_state};

let client = Config::from_env()?.client()?;
let app = client.as_app("briefcase", app_secret);

// Send the browser to the sign-in page (keep `state` and `pkce.verifier` in its session)…
let (pkce, state) = (pkce_pair(), random_state());
let params = AuthorizeParams::new("briefcase", "https://briefcase.example/auth/callback");
let url = client.authorize_url(&params.state(&state).pkce(&pkce)).await?;

// …and on the callback, after checking `state`:
let tokens = app
    .exchange_code(&code, "https://briefcase.example/auth/callback", Some(&pkce.verifier))
    .await?;

// Later, on every request your app receives. Make one checker when the app starts and share it.
let checker = TokenChecker::new(client.clone(), "briefcase", app_secret);
let token = checker.check(&access_token).await?;
if token.active { /* token.sub is signed in */ }
```

More: [EXAMPLES.md](EXAMPLES.md) (Silicons, refresh, proofs, webhooks, imports),
[UPGRADING.md](UPGRADING.md), and the [docs](https://developers.teamofsilicons.com/docs/accounts).

## How it works

1. `AccountsClient` (`src/client.rs`) sends every request to one address, the Silicon Accounts
   backend. Safe requests are retried; redirects are never followed, so a secret can't end up elsewhere.
2. What isn't on the backend is read from its `/.well-known/openid-configuration`
   (`src/discovery.rs`): the token issuer and the pages people open. It is read when first needed and
   kept for as long as the client lives, so tokens of another Accounts are refused.
3. `AppClient` (`src/app.rs`) adds an app's own credentials, `AccountSession` (`src/session.rs`) a
   signed-in account's token. `src/jwt.rs` checks access tokens without a request, `src/webhook.rs`
   checks webhook signatures, `src/pkce.rs` builds sign-in links.
4. `EventReceiver` (`src/receiver.rs`) receives the events Accounts pushes over one open connection
   (`GET /v1/events/stream`). Your code handles an event, then it is acknowledged. What wasn't comes again.
5. `TokenChecker` (`src/checker.rs`) checks the token of every request. It asks Accounts about a token once and
   remembers the answer. An `EventReceiver` tells it when a sign-in ends: normally within a second. When that
   connection breaks, an answer is used for 3 more minutes at most. `check_live` always asks, for what can't be undone.
6. Every error says what went wrong (`message()`) and what to do next (`hint()`).

## Run and test it

```sh
cargo test -p silicon-accounts-client
cargo clippy -p silicon-accounts-client --all-targets
```

The tests start small servers on this machine; they need no database and no network.

## Other ways in, and other services

- A Silicon can sign in with its own key instead of the STK: `SiliconSigningKey`, `silicon_login_with_key`.
- A Silicon can sign in from a CI job or another identity provider: `TokenSource`, `exchange_federated_token`,
  `federation_providers`, and `add_federation` to set up the trust.
- A Silicon can get an identity token for an outside service such as AWS or Okta: `identity_token`,
  `spiffe_identity_token`.
- An Interface signs an account in to several apps at once: `client.as_interface(…)`.

## Settings and addresses

The package reads no environment by itself; `Config::from_env` does when you call it:

| Setting | What it does |
| --- | --- |
| `SILICON_ACCOUNTS_BACKEND_URL` | The Silicon Accounts backend. The only address to set for an Accounts of your own. |
| `ACCOUNTS_APP_ID`, `ACCOUNTS_APP_SECRET` | Your app and its secret. |
| `ACCOUNTS_TIMEOUT_SECONDS` | How long a request may take. |
| `ACCOUNTS_ALLOW_INSECURE_HTTP` | Allows plain `http` beyond this machine, on a trusted network. Off by default. |

The default address is in `src/endpoints.rs`: `https://backend.accounts.teamofsilicons.com`.

## Where data is kept

Nowhere. You store the tokens; `TokenChecker` keeps hashes of them in memory. `Secret` values never print in `Debug`; call `.expose()` to use one.

## Things that surprise people

- The backend and the issuer are different names. Tokens say `https://accounts.teamofsilicons.com`,
  which is also where the pages are; never build one address from the other.
- Plain `http://` works only for this machine, unless you allow it.
- After a timeout or a 502, 503 or 504 answer, reads and calls with an idempotency key are tried again for you. A write
  without a key is sent again only when no connection could be made.
- An STK or webhook secret that the service made is in the answer once.
- Store the account's `uuid`. The `c:` or `si:` id is for display and can change.
- A refresh token works once. Using an old one again ends the whole sign-in, so save the new tokens
  before anything else, or use the calls with an operation key ([EXAMPLES.md](EXAMPLES.md#refresh-safely)).
