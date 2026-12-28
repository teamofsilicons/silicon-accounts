# silicon-accounts-worker (`accounts_worker`)

Last updated: 2026-12-26

## What this is

The background work of Silicon Accounts: it sends webhooks, emails, text messages and notifications, and deletes
expired rows. Nobody calls it over HTTP. `accounts-api` starts it when `ACCOUNTS_WORKER_ENABLED` is true, and any number
of servers may run it at once.

## How it works

The other crates only write rows to Postgres, in the same transaction as the change itself. `spawn_background_until` in
`src/lib.rs` starts four loops that pick those rows up:

| Loop | File | What it does |
|---|---|---|
| Webhooks | `src/webhooks.rs` | sends `webhook_deliveries` to apps, signed, 16 at a time |
| Messages | `src/messages.rs` | sends `outbound_messages` through Postmark or Twilio, 8 at a time |
| Notifications | `src/tings.rs` | sends `silicon_tings` to Ting, the notification service Silicons listen to, 4 at a time |
| Cleanup | `src/cleanup.rs` | every 10 minutes (first after 30 seconds) deletes expired rows, 5,000 per batch |

The three sending loops share `src/pipeline.rs`. A loop claims a row for 60 seconds (`FOR UPDATE SKIP LOCKED`), only
when it has a free slot, and starts it at once, so two servers never send the same row at the same time. A send is cut
after 10 seconds; anything still running 50 seconds after its claim is given up. If a server stops half way, its claims
run out and another server tries again.

## How to run and test it

It runs inside `accounts-api`; `scripts/dev.sh` starts everything. Tests:

```bash
scripts/dev-db.sh
CARGO_TARGET_DIR=target/server cargo test -p silicon-accounts-worker
```

## Settings and addresses

Read in `crates/core/src/config.rs`:

- `ACCOUNTS_WORKER_ENABLED`: run the loops in this process or not.
- `ACCOUNTS_DELIVERY`: `local` sends no email or SMS and marks messages `local` (the dev outbox shows them);
  `providers` really sends.
- `ACCOUNTS_POSTMARK_*` and `ACCOUNTS_TWILIO_*`: the email and SMS providers.
- `SILICON_TING_BACKEND_URL`: the address of Ting.
- `ACCOUNTS_WEBHOOK_ALLOW_PRIVATE`: allow webhooks to private addresses. Only for development; production refuses it.

## Where data is kept

In Postgres: `webhook_events`, `webhook_deliveries`, `webhook_attempts`, `outbound_messages` and `silicon_tings`. The
host's log also has every webhook attempt and message send, failed sends to Ting, and sweeps that deleted something or
failed.

## Things that surprise people

- A webhook can arrive twice. Receivers must ignore an `event_id` they have already seen.
- Silicons get no webhooks. Their events go to Ting.
- Nothing goes to Ting until its event types are registered there. If that fails, notifications wait in the table and
  the worker tries again every 30 seconds.
- A retry uses the webhook's address and secret of that moment, not those of the first try.
- Cleanup never deletes history: accounts, sessions, proofs, deliveries, messages and the audit logs stay.
- It records no telemetry.

## Details

### Webhook delivery (`webhooks`)

- Each attempt uses the target's **current** URL and **current** secret (app webhook in
  `app_signin_configs`, or a Cell link's in `cells_app_links`) and POSTs the stored
  `webhook_events.payload` as-is with `Content-Type: application/json`,
  `User-Agent: SiliconAccounts-Webhooks/1`, `X-Accounts-Event-Id`, `X-Accounts-Event-Type`,
  `X-Accounts-Delivery-Id`, `X-Accounts-Timestamp` (unix seconds) and
  `X-Accounts-Signature: v1=<hex HMAC-SHA256(key = the whole whsec_… string, "{timestamp}.{raw body}")>`.
- 2xx within 10 s → `delivered`. Anything else (status, timeout, connection error) is recorded in
  `webhook_attempts` and `last_error` (precise text, e.g. `HTTP 500 Internal Server Error: … Response
  body: …`) and retried after 10 s, 30 s, 1 min, 5 min, 15 min, 30 min, then hourly until 72 h after
  the event → `failed` (replayable). A replayed delivery gets a fresh 72 h of retries, counted from
  the replay (`requeued_at`, set by the apps crate's replay; a replay made before that column
  existed is measured along the retry schedule). Results are recorded only while the worker still
  holds the lease.
- Not sent: a disabled app (held and retried, so it resumes if re-enabled), a target without a
  webhook URL or signing secret (failed at once with a hint to set one and replay).
- Redirects are not followed and no proxy is used.
- **SSRF guard** (`ACCOUNTS_WEBHOOK_ALLOW_PRIVATE=false`, the production default, which production
  can't turn off): only https; local host names and literal IPs that aren't deliverable are
  refused; host names resolve through `GuardedResolver` (core's `normalize::resolve_checked`),
  which refuses the host when it doesn't resolve or any address isn't deliverable — inside the
  connector, so the checked address is the connected one. Deliverable (`is_deliverable_ip`) is
  core's `normalize::is_public_ip`, the same rule core applies when a webhook URL is set:
  IPv4-mapped, NAT64 (`64:ff9b::/96`) and 6to4 (`2002::/16`) addresses count as the IPv4 address
  they carry, nothing outside global unicast `2000::/3` passes (IPv4-compatible, IPv4-translated,
  local NAT64, discard-only, ULA, link/site-local, multicast), nor do `2001::/23` (Teredo,
  benchmarking, ORCHID) and the documentation ranges. The refusal stored in `last_error` (which app
  owners read) never names the resolved addresses or whether the name resolved at all; the server
  log has them.

### Outbound email and SMS (`messages`)

Sends pending `outbound_messages` through core's sender (Postmark / Twilio) with core's
`claim_due` + `deliver_claimed`: retries with the webhook backoff, at most 8 attempts, OTP messages
stop once their code expired. Core records a result only while its claim still holds; a send that
finished after another node claimed the message again is `claim_lost` (not recorded; counted in
`SendSummary::claim_lost`).

### Notifications to Ting (`tings`)

Each send is `POST {SILICON_TING_BACKEND_URL}/v1/tings` with an App verification proof that lives 5 minutes,
made for that one call. A failed send is tried again after 20 s, doubling up to about 43 minutes. Ting
remembers a message's key for 14 days, so an unclear send is given up after 13 days (`failed`)
rather than sent twice. A row bound to one connection is `cancelled` when that connection ends; it
never turns into a notification for the whole account.

### Cleanup (`cleanup`)

Sign-in flows 1 day after expiry; authorization codes, short-lived tokens and device codes 7 days
after expiry; OTP challenges 1 day after expiry; expired idempotency keys; id reservations 1 day
after they ended; sign-up sessions 7 days after expiry or use; rate-limit windows older than a day;
the used ids of expired Silicon key assertions and federated tokens; the stored replies of refresh
retries once their time is over. Retention matches the owning crates' own sweeps.

### What the tests check

The tests run real deliveries against an axum receiver on 127.0.0.1: signatures, headers, retries on
500 with time travel, the 72 h window, replay windows, rotated secrets and moved URLs, removed
webhooks, disabled apps, Silicon events never reaching a legacy callback, the SSRF guard (incl.
NAT64/6to4/IPv4-compatible literals, a `localhost.` name that resolves to loopback and an
unresolvable name, with no address in the stored text), parallel workers and lease takeover. The loops are run with slow receivers
and senders to check that a claim is held only while its row is being sent (never more claims
than send slots, each send starting right after its claim), that two nodes never send a message
twice, that work past the claim budget is abandoned and left to its claim, and that a graceful
stop claims nothing new and finishes the sends in flight.
