# silicon-accounts-server (`accounts_server`)

Last updated: 2026-12-29

## What this is

The Silicon Accounts service. This crate joins the other crates (auth, oauth, account, silicons, apps, proofs, worker)
into one HTTP API, adds the rules every request passes, and builds the programs that run in production. Browsers, apps,
the command line tool, the developer site and the other Silicon services call it. Its API is described in
[openapi.json](openapi.json), also served at `/openapi.json`.

## How it works

1. `src/serve.rs` reads the settings, connects to Postgres and refuses to start when a migration is missing.
   Then it opens the port and starts the background work (`src/background.rs`).
2. A request passes the layers in `src/middleware/`: request id, log line, compression, security headers and CORS, API
   version, size and time limits, panic recovery. `src/paths.rs` says which path gets which limit.
3. `src/lib.rs` (`build_router`) hands it to the crate that owns the route. This crate owns only health checks,
   discovery, bug reports, the event stream and the development outbox (`src/routes/`).
4. On Ctrl-C or SIGTERM `/readyz` answers 503, event streams close and the running requests finish. That takes at most
   25 seconds. After SIGTERM new requests are still answered for 5 of them, until the load balancer has noticed.

## How to run and test it

```bash
scripts/dev.sh        # from the repository root: database, mocks, API and sites; --help lists the options
scripts/dev-db.sh     # only Postgres, for the tests
CARGO_TARGET_DIR=target/server cargo test -p silicon-accounts-server
```

The programs: `server` (in the container image: `serve` and `migrate`, see [deploy/pods](../../deploy/pods/README.md)),
`accounts-api` (the same as `server serve`), `accounts-migrate` (the same as `server migrate`), `accounts-seed` (loads the
local fake apps) and `accounts-migrate-uuids` (a one-time offline id change, see
[its runbook](../../docs/operations/account-uuid-migration.md)).

## Settings and addresses

- Every setting is an environment variable: `ACCOUNTS_*`, and `SILICON_*` for the addresses of services. The list and
  the defaults are in [`.env.example`](../../.env.example); `crates/core/src/config.rs` reads them. Locally none is
  needed.
- Most used here: `ACCOUNTS_BIND_ADDR` (address and port to listen on), `ACCOUNTS_DATABASE_URL`,
  `SILICON_ACCOUNTS_BACKEND_URL` (this service's own address, for programs), `ACCOUNTS_PUBLIC_URL` (the account site and
  token issuer), `SILICON_DEVELOPERS_URL` (the developer site), `ACCOUNTS_WORKER_ENABLED` (background work on or off),
  `TRUSTED_PROXY_NETWORKS` or `ACCOUNTS_TRUST_FORWARDED_FOR` (take the caller's address from the proxy in front), `ACCOUNTS_SITE_KEY` (lets the
  sites name their visitors' addresses).
- Production's addresses and files are in [deploy/README.md](../../deploy/README.md).

## Where data is kept

All of it in Postgres. The tables are made by the files in [`migrations/`](../../migrations). This crate has no tables
of its own.

## Things that surprise people

- The API never applies migrations. Run `accounts-migrate` first, or it stops with exit code 1.
- A merge to `main` does not release this server. It is released by hand; only the web sites publish on merge.
- A new route must also be added to `openapi.json`: `tests/discovery.rs` compares the two.
- It serves no pages, no sign-in buttons and no `/sdk/v1.js`. The site in `web/` does. A page address here is a 404 with
  a hint.
- It records no telemetry. The old telemetry settings are ignored, with a warning at start.

## Details

**Topology.** This service answers programs at `SILICON_ACCOUNTS_BACKEND_URL`
(`https://backend.accounts.teamofsilicons.com`; `http://localhost:8589` locally) and serves no
pages. People open pages on the account site (Next.js, `web/`) at `ACCOUNTS_PUBLIC_URL`
(`https://accounts.teamofsilicons.com`; `http://localhost:8590` locally), which is also the token
issuer. The pages, apps, the CLI and servers all call this service itself. Its cookies belong to its
own address; the CSRF `Origin` guard and the credentialed CORS answers name the site's origin. The
site only redirects here: the Google and Apple callbacks and most of `/.well-known/*` (307).

The client address is the right-most `X-Forwarded-For` entry with
`ACCOUNTS_TRUST_FORWARDED_FOR=true` (Caddy in front must set it), or with `TRUSTED_PROXY_NETWORKS`
the last one outside the load balancer's networks. For the site's
visitors that would be the site's address, so the site names the visitor in
`X-Accounts-Visitor-Address`, which counts only with the shared `ACCOUNTS_SITE_KEY` in
`X-Accounts-Site-Key`.

Saved links are never rewritten. The database keeps a photo's link as `{ACCOUNTS_PUBLIC_URL}/v1/photos/{id}`,
and everything read from it shows `{SILICON_ACCOUNTS_BACKEND_URL}/v1/photos/{id}` (`accounts_core::pfp`).
Accounts also keeps a copy of each interface's logo links for the sign-in page. Links with the old address of
Silicon Interfaces are shown with `SILICON_INTERFACES_BACKEND_URL`.

The developer platform (Next.js, [silicon-developers](https://github.com/teamofsilicons/silicon-developers); `SILICON_DEVELOPERS_URL`,
`https://developers.teamofsilicons.com`; `http://localhost:8600` locally) is a separate site in
front of the same API: its Next server signs Carbons in through the account site's hosted
pages as the first-party public client `developer` (PKCE S256, no secret; it may only return to
`{SILICON_DEVELOPERS_URL}/auth/callback`) and calls `accounts-api` server to server with their
tokens. Those tokens (`aud = developer`) only read the signed-in account (`GET /v1/me`,
`GET /v1/session`) and list and manage its apps (`GET /v1/me/owned-apps`, `GET /v1/me/app-verifications`,
`/v1/apps/{app_id}/…`); every other route answers 401 `token_wrong_audience`. `accounts-migrate` writes this
deployment's callback into the `developer` app's stored sign-in setup
(`first_party::sync_developer_app`; the rule itself is applied in code).

| binary | what it does |
|---|---|
| `accounts-api` | the HTTP API (listens on `ACCOUNTS_BIND_ADDR`, default `127.0.0.1:8589`) and, with `ACCOUNTS_WORKER_ENABLED=true`, the background work |
| `accounts-migrate` | applies the embedded migrations, printing every pending and applied version, and does the data steps of a new version, which need the settings; `--schema-only` leaves those out; `--check` only lists the migrations (exit 3 when some are pending) |
| `accounts-seed` | `--fake-apps testkit/fake-apps.json [--force]`: loads the fake apps through `accounts_apps::seed_fake_apps` (the same upsert as `POST /v1/internal/apps/sync`) |
| `accounts-migrate-uuids` | `prepare` and `migrate`: the offline change of account UUIDs (`docs/operations/account-uuid-migration.md`) |

### Run it locally

One command brings up the whole stack (Postgres, migrations, the fake apps, the testkit's mock
Google/Apple, Postmark/Twilio, Iris and Silicon Apps, the fake app server, accounts-api wired to them on
`127.0.0.1:8589`, the Next.js site on `http://localhost:8590`, and the developer
platform on `http://localhost:8600` when silicon-developers is checked out beside this repository):

```bash
scripts/dev.sh               # foreground, Ctrl-C stops everything; --detach + scripts/stop.sh otherwise
scripts/dev.sh --prod        # the site as a production build (pnpm -C web build, then its standalone server)
scripts/dev.sh --web=proxy   # scripts/dev-proxy.mjs instead of the site: its redirects, no pages
scripts/dev.sh --api-only    # no site: accounts-api's own origin is the public URL
scripts/journeys.sh          # the non-browser journeys against a fresh stack, API only
scripts/journeys.sh --proxy  # the same with scripts/dev-proxy.mjs as the site (its redirects, mimicked)
scripts/journeys.sh --next   # the same with the real Next.js site
```

`scripts/dev.sh --help` lists every flag (`--web=auto|next|proxy|external|none`,
`--developer=auto|on|off`, `--apps=stand-in|on|off`, `--api-only`, `--proxy`, `--detach`, `--prod`,
`--no-build`, `--release`, `--reseed`, `--reset-db`) and the
port/database overrides (the developer platform runs on `DEVELOPER_PORT`: 8600 next to the
default site, else the site's port + 5). Without a
Next.js app in `web/` (no `"next"` dependency in `web/package.json`) it warns and serves the API
only. By hand:

```bash
scripts/dev-db.sh                                   # Postgres on 127.0.0.1:5444
cargo run -p silicon-accounts-server --bin accounts-migrate
cargo run -p silicon-accounts-server --bin accounts-seed -- --fake-apps testkit/fake-apps.json
ACCOUNTS_EXPOSE_DEV_OUTBOX=true ACCOUNTS_TRUST_FORWARDED_FOR=true \
  cargo run -p silicon-accounts-server --bin accounts-api   # 127.0.0.1:8589
PORT=8590 SILICON_ACCOUNTS_BACKEND_URL=http://localhost:8589 pnpm -C web dev   # the site: http://localhost:8590
```

Configuration is the `ACCOUNTS_*` environment, plus `SILICON_<APP>_URL` and
`SILICON_<APP>_BACKEND_URL` for where apps live (see `/.env.example`); development works with no
variables at all. `accounts-api` refuses to start (exit 2) on invalid configuration, and (exit 1) when the database is unreachable or has
pending migrations. On Ctrl-C / SIGTERM, at the same moment, it stops accepting connections and
lets in-flight requests finish (30 s at most), and the worker stops claiming work and finishes the
webhooks and emails it is sending (normally within one 10 s send timeout; anything still running
after 20 s is cut off and, still claimed, retried by a node once its 60 s claim ends). The whole
stop takes at most 30 s. Open event streams (`GET /v1/events/stream`) end at
once with `stream.closed` (`server_restarting`), so clients reconnect elsewhere.

### Endpoints owned here

| route | |
|---|---|
| `GET /healthz` | `200 ok` (liveness; no dependencies checked) |
| `GET /v1/internal/analytics` | counts for Silicon Observatory only, from the history that is kept anyway |
| `GET /readyz` | `200 {"database":"ok"}`, or `503` with an error object |
| `GET /v1/meta` | name, version, environment, pages address (`public_url`), API address (`backend_url`), Silicon Apps URL, docs URL (`docs_url`, ACCOUNTS_DOCS_URL, default `https://developers.teamofsilicons.com/docs/accounts`), developer platform (`developer_url`, SILICON_DEVELOPERS_URL, default `https://developers.teamofsilicons.com`, `http://localhost:8600` outside production), managed providers, delivery mode |
| `POST /v1/reports` | bug report (optional session; 5/hour per IP; message 1..10000 chars; `pr_url` https; `Idempotency-Key`) mailed to every `ACCOUNTS_REPORT_RECIPIENTS` address → `201 {"report_id","status":"queued","recipients":3}` |
| `GET /openapi.json`, `GET /v1/openapi.json` | the OpenAPI 3.1 document (`openapi.json` in this crate, served without indentation; `tests/discovery.rs` keeps it equal to the routes) |
| `GET /.well-known/agent.json` | the A2A agent card |
| `GET /v1/capabilities[?require=a,b]` | what this deployment supports; 422 `capabilities_missing` when a required one isn't |
| `GET /v1/events/stream` | an app's event feeds as Server-Sent Events (`routes::events`: account events, sign-outs, and work events for Silicon Organizations). Triggers in the database number each event when it is committed and notify (migration 0049), one connection per server listens (`accounts_core::signals`), and nothing is polled. Each named receiver starts with what it hasn't acknowledged, and what isn't acknowledged is sent again (`accounts_core::repo::feeds`) |
| `POST /v1/events/ack` | a receiver has every event up to an id |
| `GET /v1/dev/outbox?to=&purpose=&limit=` | recorded messages with the parsed OTP `code`; only with `ACCOUNTS_EXPOSE_DEV_OUTBOX=true` outside production (production answers like an unknown route) |
| anything else | `404 route_not_found` JSON, with a hint that names the account site |

### Middleware (outermost first)

1. **Request id** (core): `X-Request-Id` taken when sane, generated otherwise, on every response.
2. **Linger**: reads and throws away whatever request body the layers below answered without
   reading to its end (the 413 for a declared `Content-Length` over the limit, a 401 or 429 on an
   upload, a streamed body past the limit), so a client or proxy that is still uploading reads the
   answer instead of a reset connection. Without it, a 2 MB + 1 byte photo or a 51 MB import sent
   through the account site got a bare `500` from the site (its proxy hit EPIPE
   mid-upload), and direct clients got `ECONNRESET`. Without `Expect: 100-continue` the rest of
   the body is read first and the answer follows (the connection stays usable when the whole
   body came). With `Expect: 100-continue` and a body nobody asked for, the answer goes out at
   once (no `100 Continue`, so a waiting client never sends the body) and ends once the client
   stopped sending (2 s without a first byte; a proxy that streams anyway is read to the end).
   Bounded: at most 64 MB read, whatever the declared length (a proxy in front must still get the 413), the
   route's time budget, 5 s without data; past those, and after a time-budget 503, the answer
   carries `Connection: close`. HTTP/1 only (HTTP/2 resets an unread stream on its own).
3. **Observe**: one log line per request inside a span carrying the request id (route template,
   method, status, duration — never raw paths or query strings); health probes log at debug
   level. Silicon Accounts records no telemetry: the `X-Accounts-Telemetry` header and the
   `sa_telemetry` cookie older clients send are accepted and ignored.
4. **Policy**: `X-Content-Type-Options: nosniff`, `Referrer-Policy`, HSTS when cookies are secure;
   HTML gets `HTML_CSP` (`frame-ancestors 'none'`) + `X-Frame-Options: DENY`; JSON gets
   `default-src 'none'` and, under `/v1`, `Cache-Control: no-store` unless the handler set one.
   CORS `*` only for `/v1/apps/{app_id}/public`, `/v1/photos/{id}`, `/sdk/*`, `/.well-known/*`, the discovery documents
   (`/openapi.json`, `/v1/openapi.json`, `/v1/capabilities`, `/v1/federation/providers`), the Interface
   token calls (`/v1/interface-auth/token`, `/revoke`, `/introspect`) and `/v1/interface-accounts/me`
   with `/me/id` and `/me/photo` (`paths::is_public_cors_path`; preflights answered here). The routes the account site's pages use
   with their cookie answer the exact origins of `Settings::allowed_origins()` by name, with
   credentials and `Vary: Origin` (`paths::is_site_cors_path`). Every other response leaves without
   CORS headers. Plain-text 4xx/5xx (axum's 405,
   framework rejections) are rewritten into `{"error":{"code","message","hint"}}`.
5. **Version**: `Accounts-Version` on a request pins the API version (400 `unsupported_version`
   with the supported list for any other); every API answer names the version that served it.
6. **Limits**: body limits by route — 64 KB default, 2 MB for the photo uploads
   (`POST /v1/me/photo`, `/v1/me/silicons/{uuid}/photo`, `/v1/flows/{id}/signup/photo`,
   `/v1/interface-accounts/me/photo`), 50 MB
   (+64 KB envelope) `POST /v1/apps/{app_id}/imports`, 5 MB `POST /v1/internal/apps/sync`,
   512 KB `PATCH /v1/apps/{app_id}/signin-config` (two inline logos of up to 128 KB) —
   enforced on `Content-Length` and on the body stream (`413 payload_too_large`); time budgets
   30 s / 60 s (photo, sync) / 5 min (imports) → `503 request_timeout`.
7. **Panic recovery**: a panicking handler becomes `500 internal` with `details.request_id`.

Errors these layers make (413, 503 time budget, 500 panic, rewritten 405 / plain-text errors)
use the API error object everywhere except `/v1/oauth/token`, `/v1/oauth/revoke` and
`/v1/oauth/introspect`, which answer RFC 6749 bodies like their handlers do
(`{"error":"invalid_request"|"temporarily_unavailable"|"server_error","error_description":"…"}`,
same status, `Cache-Control: no-store`, the request id in the description of 5xx).

Static files: `/assets/*` (content-hashed) are `public, max-age=31536000, immutable`; a missing
asset is a 404, never the HTML; other build files are `no-cache`; dotfiles are never served;
text is gzip-compressed when accepted (API JSON is not compressed).

### No telemetry

Silicon Accounts records no telemetry. `POST /v1/telemetry/events` is gone (404; the released
CLI ignores the answer). `ACCOUNTS_TELEMETRY_ENABLED`, `ACCOUNTS_TELEMETRY_TABLE_KEY`,
`SPACE_STATION_HOME` and `SPACE_STATION_URL` are retired: `accounts-api` ignores them and logs a
warning at boot for each one still set.

### Tests

```bash
CARGO_TARGET_DIR=target/server cargo test -p silicon-accounts-server   # needs scripts/dev-db.sh
```

Driven in-process through `build_router` (tower `oneshot`) against a throwaway database:
endpoints, security headers, CORS, that no page is served here, every body-limit class
(64 KB, 2 MB photos — all three routes, 512 KB sign-in config, 5 MB sync, 50 MB imports —
declared and streamed), every time budget, RFC 6749 errors on the OAuth endpoints, panics,
background start/stop, the removed telemetry route and the ignored opt-out, and a custodian's Silicon
photo plus the history entries that name the Silicon.

`tests/early_answers.rs` serves the router on a real socket and talks raw HTTP/1.1 to it, the way
a proxy does: a declared body over the limit (2 MB + 1 byte, 4 MB and 8 MB photos, a 51 MB
import), `Expect: 100-continue` from a client that waits (the 413 comes without `100 Continue`)
and from a proxy that streams the body anyway, a 401 on an upload, and a chunked photo past
2 MB. Each upload must go out in full and its answer must be read; without the linger layer
every one of them fails with ECONNRESET or EPIPE.
