# silicon-accounts-apps (`accounts_apps`)

Last updated: 2026-12-26

## What this is

Everything an app can set up and see in Silicon Accounts: its sign-in page and branding, its users, user imports, its
webhook and event stream, and the copy of app records that comes from Silicon Apps. App servers call it with their app
secret. The developer site, the `silicon-accounts` tool and the people who manage an app call it with their own
sign-in. Proofs are in `crates/proofs`, tokens in `crates/oauth`.

## How it works

1. A request for `/v1/apps/{app_id}/…` first passes `AppOrOwner` in `crates/core`: it must come from the app itself or
   from somebody who manages the app.
2. The file for that subject does the work: `src/signin_config.rs` (sign-in setup), `src/users.rs` (the app's users),
   `src/webhooks.rs` and `src/subscriptions.rs` (where updates go), `src/imports/` (imports),
   `src/account_verification.rs` (requests for a manual review). `src/apps.rs` lists an account's apps.
3. An import is only stored during the request. A background worker (`src/imports/worker.rs`) then handles the rows in
   order, 500 at a time, and records what happened to each.
4. Apps themselves are created in Silicon Apps, which sends them to `POST /v1/internal/apps/sync` (`src/sync.rs`).
   Interfaces come the same way through `/v1/internal/interfaces/…` (`src/interfaces.rs`).

All routes are in [crates/server/openapi.json](../server/openapi.json).

## How to run and test it

It runs inside `accounts-api`; `scripts/dev.sh` starts everything, with 15 fake apps already loaded. Tests:

```sh
scripts/dev-db.sh   # Postgres on 127.0.0.1:5444
CARGO_TARGET_DIR=target/apps cargo test -p silicon-accounts-apps
CARGO_TARGET_DIR=target/apps cargo test -p silicon-accounts-apps --test imports_big -- --ignored --nocapture   # slow
```

## Settings and addresses

Read in `crates/core/src/config.rs`:

- `ACCOUNTS_INTERNAL_TOKEN`: the shared secret of the `/v1/internal/apps…` calls. Without it they are off.
- `ACCOUNTS_INTERFACES_INTERNAL_TOKEN`: the same for `/v1/internal/interfaces/…`.
- `SILICON_APPS_URL`, `SILICON_DEVELOPERS_URL`, `ACCOUNTS_PUBLIC_URL`: links in answers and emails.
- `ACCOUNTS_REPORT_RECIPIENTS`: who gets the bug reports and review requests that Silicon Apps mails through here.
- `ACCOUNTS_IRIS_BASE_URL`: the service that draws default photos.

## Where data is kept

In Postgres: `apps`, `app_authors`, `app_organization_publishers`, `app_signin_configs`, `app_config_history`,
`app_event_subscriptions`, `import_jobs`, `import_job_rows`, `account_verification_requests` and
`interface_auth_clients`. An app's users are its rows in `memberships`. App secrets are stored as hashes; webhook
secrets and an app's own Google or Apple secrets are encrypted.

## Things that surprise people

- You cannot create an app here. Silicon Apps owns them; this crate keeps a copy.
- Not only the owner manages an app. Accepted co-authors do too. When the app belongs to an organization, only its
  members with publishing rights do.
- An import never emails anybody and never signs anybody in. It makes unfinished accounts that the person finishes at
  the first sign-in.
- When an account removes an app's access, the app still sees the row but none of the account's data.
- An app has at most one webhook and one stream. Saving a new webhook address keeps the old signing secret.

## Details

The product contract is `understanding/UNDERSTANDING.md`.

```rust
accounts_apps::router()                                  // Router<AppState>, merged by the server
accounts_apps::spawn_background(state, stop)             // the import job worker
accounts_apps::seed_fake_apps(&state, path, force)       // accounts-seed --fake-apps <path> [--force]
accounts_apps::sync::sync_apps(&state, &apps, mode)      // the shared upsert
accounts_apps::imports::run_pending_jobs(&state)         // process queued imports now (tests)
```

### Routes

`app-or-owner` = `Authorization: Basic base64(app_id:app_secret)` of that app, or the session (cookie,
or a Bearer token of `silicon-accounts`, `developer` or `silicon-apps`) of an account that manages it: its
owner (a Carbon or a Silicon) or an accepted co-author (`app_authors`), or, for an app of an organization, a member
with publishing rights (403 `app_mismatch` / `not_app_owner`, 404 `unknown_app`; a disabled app's credentials get 403
`app_disabled`, the people who manage it still can).

| route | auth | notes |
|---|---|---|
| `GET /v1/apps/{app_id}/public` | public | `{"app_id","name","logo_url","logo_dark_url","homepage_url","methods","branding","copy","allowed_origins"}`. `Access-Control-Allow-Origin: *` (errors too), `Cache-Control: no-cache`. `methods` = enabled methods in order, managed Google/Apple hidden without managed credentials. `allowed_origins` are the origins that may frame the embed and use the SDK: the account site builds the embed page's `frame-ancestors` from them (a CSP is public anyway). |
| `GET /v1/me/owned-apps` | session (Carbon or Silicon) | the apps this account manages: owned, co-authored and its organization's (`organization_id`). `users` = live members (active + imported, deleted accounts excluded). Paginated. |
| `GET /v1/apps/{app_id}/account-verification-request` | first-party account session + current manager | own latest manual account verification request or null; see below |
| `POST /v1/apps/{app_id}/account-verification-request` | first-party account session + current manager, optional Idempotency-Key | `{reason}`; one pending request per account; two durable email notifications |
| `GET /v1/apps/{app_id}` | app-or-owner | + `updated_at`. `signin_config` has `google.client_secret_set` / `apple.private_key_set`; `webhook {url, secret_set}`; `stats {users, active_last_30d, imported_unclaimed}` (deleted accounts are never counted). |
| `PATCH /v1/apps/{app_id}/signin-config` | app-or-owner, Idempotency-Key | see below; returns the GET body. 512 KB body limit. |
| `GET /v1/apps/{app_id}/signin-config/history` | app-or-owner | `{version, actor, actor_account, changes, at}`, newest first. |
| `GET /v1/apps/{app_id}/users` | app-or-owner | `q, status (active, imported, access_removed, deleted), kind, source, limit, cursor`; items + `account_status`. |
| `GET /v1/apps/{app_id}/users/{uuid}` | app-or-owner | + `history` (last 20 sign-ins at this app: `at, method, outcome`; no IPs). 404 `user_not_found`. |
| `POST /v1/apps/{app_id}/imports` | app-or-owner, Idempotency-Key | CSV or JSON → 202 `{"job": ImportJob}`. 50 MB / 100,000 rows; budgets below. |
| `GET /v1/apps/{app_id}/imports`, `…/imports/{job_id}` | app-or-owner | list / `{"job": ImportJob}`; 404 `import_not_found`. |
| `GET /v1/apps/{app_id}/imports/{job_id}/rows` | app-or-owner | `outcome, level, code, limit, cursor`; file order. In a dry run, matched rows have `account_uuid` and `id` null. |
| `PUT /v1/apps/{app_id}/webhook` | app-or-owner, Idempotency-Key | `{"url","events"?,"preserve_secret"?}` → `{"url","secret","events"}`; `no-store`. Keeps the stored secret (`secret` null) and, without `events`, the current picks (`null` = every update; a bad list is 422 `invalid_webhook_events`); a new secret only when none is stored (the first save, or after `DELETE`). `preserve_secret` is accepted and ignored. A retry with the same key (and body) gets the same answer back (`Idempotent-Replayed: true`); the same key with another URL is 409 `idempotency_key_reused`. Responses carrying a secret are replayable for 10 minutes and stored sealed with the keyring (core's `idempotency::run`), never in clear. |
| `GET /v1/apps/{app_id}/webhook` | app-or-owner | `{"url","secret_set","events","subscription_id","status"}`. |
| `DELETE /v1/apps/{app_id}/webhook` | app-or-owner | 204; removes the URL and the secret; pending deliveries become `failed` (replayable). Idempotent. |
| `POST /v1/apps/{app_id}/webhook/rotate-secret` | app-or-owner, Idempotency-Key | `{"secret"}`; 409 `webhook_not_set`. |
| `POST /v1/apps/{app_id}/webhook/generate-secret` | app-or-owner, Idempotency-Key | makes a signing secret before a webhook address is set, so the receiver can be ready first. |
| `GET`, `POST /v1/apps/{app_id}/subscriptions`; `GET`, `PATCH`, `DELETE …/{subscription_id}`; `POST …/{subscription_id}/test` | app-or-owner | where the app's updates go: at most one `webhook` and one `stream` subscription, each with its own choice of updates, active or paused (`src/subscriptions.rs`). The webhook subscription and `PUT …/webhook` manage the same thing. |
| `POST /v1/apps/{app_id}/webhook/test` | app-or-owner, Idempotency-Key | 202 `{"event_id","delivery_id","type":"ping"}`; a retry with the same key queues no second ping. |
| `GET /v1/apps/{app_id}/webhook/deliveries[/{id}]` | app-or-owner | `status, limit, cursor`; detail adds `attempts` (list), `payload` and `payload_redacted` (+ `payload_redacted_reason`). |
| `POST /v1/apps/{app_id}/webhook/replay` | app-or-owner, Idempotency-Key | `{"delivery_ids":[…]}` or `{"status":"failed","since"?}` (max 100) → `{"replayed":[ids],"skipped":[{delivery_id,reason,message}],"remaining","not_replayable","url"}`. |
| `POST /v1/internal/apps/sync` | `Bearer ACCOUNTS_INTERNAL_TOKEN` | `{"apps":[…]}` or a bare array → `{"apps":[SyncedApp]}`. 5 MB body limit. 403 `internal_api_disabled` when the token isn't configured. |
| `GET /v1/internal/apps` | `Bearer ACCOUNTS_INTERNAL_TOKEN` | the app records kept here, for Silicon Apps to compare with its own. |
| `POST /v1/internal/apps/mail` | `Bearer ACCOUNTS_INTERNAL_TOKEN` | mail that Silicon Apps asks this service to send (`src/service_mail.rs`). |
| `/v1/internal/interfaces/…` | `Bearer ACCOUNTS_INTERFACES_INTERNAL_TOKEN` | the Interface registry: `sync`, `sync/ack`, `sync/reconcile`, `accounts/{id}`, `eligibility/{uuid}`, `{id}/requests` (`src/interfaces.rs`). |

### Sign-in setup (PATCH)

#### Manual account verification request

The sign-in setup page offers **Request account verification** for an account that wants to
run an app's sign-in and authorization on its own domain. This workflow requests manual
review only. It does not mark an account verified, grant domain eligibility, alter sign-in
configuration, or provision custom-domain hosting. The response may take **up to 48 hours**;
`response_expected_by` is a response estimate, not an automatic approval or expiry.

`GET` and `POST /v1/apps/{app_id}/account-verification-request` accept only the account-site
session cookie or live first-party `silicon-accounts`/`developer` tokens. The account must currently
manage the app (see `app-or-owner` above). App Basic credentials and Apps/other-app tokens
are rejected with 401; a non-manager gets 403 `not_app_owner`. Every read/submission checks
current permissions, including before an idempotent response is replayed.

`POST` body is `{reason}`: trim whitespace, require 1–5,000 Unicode characters, reject NUL
and unknown fields. Invalid reasons return 422 `validation_failed`, `details.fields.reason`.
New requests return 201 `{request,created:true,response_time_hours:48}`. If that account
already has a pending request, even from another app, return 200 with the existing request
and `created:false`; its original reason and context stay unchanged and no new mail is queued.
An optional `Idempotency-Key` replays its exact first response; another body with the same key
returns 409. The durable pending uniqueness rule also handles a crash after transaction commit
but before the idempotency response is stored.

`GET` returns `{request:null|Request,response_time_hours:48}` for the requester's own latest
request, never another author's request on the same app. Both endpoints send `no-store`.
`Request` is `{request_id,account_uuid,context_app:{app_id,name,logo_url,logo_dark_url,homepage_url},
reason,status,submitted_at,response_expected_by,reviewed_at}`. A submission is always `pending`
with `reviewed_at:null`; the schema reserves `approved`/`rejected` for a later manual decision,
but this feature adds no decision endpoint or verified-account flag.

Migration 0009 adds retained requests and `account_verification_request_notifications`,
which links each request to both exact `outbound_messages` IDs and recipients. A transaction
locks the requester account, rechecks its active status and app management, inserts the
request, queues one notification for **lords@teamofsilicons.com** and one for
**saket@teamofsilicons.com**, and records `account.verification.requested`. If either enqueue
fails, all these writes roll back. A partial unique index permits only one pending request
per immutable account UUID across all apps, including concurrent submissions.

Recipients and purpose are fixed server-side. Plain-text notifications include the request ID,
immutable requester UUID, current public ID/name, app, reason, submission time, response
estimate and portal context link. The primary email is included only when currently verified;
an account without one can still request review. Credentials and STKs are never read into the
notification. Account/request state and both outbox rows remain durable if delivery fails.
The existing Postmark worker retries delivery; `sent`/`provider_message_id` means provider
acceptance, not confirmed inbox delivery. Provider delivery is at least once, so a lost provider
response may result in a retry; duplicate API requests do not enqueue another pair. Existing
outbound-message retention keeps the request-to-message foreign keys valid.

#### Configuration changes

Body = partial SigninConfig (objects merge, arrays and scalars replace, `null` resets a field) +
optional `"expected_version": n` (409 `config_version_conflict` with `details.current_version`) +
optional BYO secrets `{"google":{"client_secret":"…"}}`, `{"apple":{"private_key":"-----BEGIN PRIVATE KEY-----…"}}`
(`null` removes). Secrets are validated (the Apple key must parse as a PKCS#8 P-256 key; `\n`
escapes are accepted), stored AES-GCM-encrypted in the `*_enc` columns, never in the document,
never returned. The read-only masks `client_secret_set` / `private_key_set` are accepted and
ignored, so a client can PATCH back what it GETs. Validation is core's
(`SigninConfig::apply_patch`): 422 `validation_failed` with `details.fields` keyed by path
(`branding.light.primary`, `redirect_uris[0]`; button and page text below 4.5:1 contrast — WCAG AA —
is refused with the measured ratio in the message). No change → no new
version. Each change → `version + 1`, `app_config_history` row `changes: [{path, before, after}]`
(secrets as `"[redacted]"` with `"secret": true`), audit `app.signin_config.updated`.

**Details and flows.** `required_fields` / `optional_fields` are disjoint subsets of email, phone,
dob, timezone (the developer site ticks a detail as required; it can be switched to optional).
`flow` decides the pages that ask for them:
`{"steps": [{"id": "contact", "fields": ["email","phone"], "title", "subtitle", "continue_label", "layout"}…], "review": bool}`
— 1 to 8 steps, ids `[a-z0-9-]{1,40}` unique, every requested detail on exactly one step and
nothing else, title ≤ 80 / subtitle ≤ 200 / continue_label ≤ 30 characters of plain text, layout
`card|split|minimal` or null (= `branding.layout`); errors keyed `flow.steps[1].fields[0]` etc.
`flow: null` (the default) = one page with every requested detail and no review. A PATCH without
`flow` keeps the stored flow valid: a detail no longer requested leaves its step, an emptied step
is dropped (no steps left → `null`), a newly requested detail joins the last step. A PATCH with a
`flow` object is validated as sent; while the stored flow is `null` the object merges into the
default flow (`{"flow":{"review":true}}` turns the review page on). An app with no details can't
have a flow (422 `flow.steps`). `copy` also takes `opening_title` (the page before Google/Apple,
≤ 80, placeholders `{provider}` and `{app}` only), `signup_title` (≤ 80) and `signup_subtitle`
(≤ 200) for `intent=signup`. The first-party apps `silicon-accounts` and `developer` never ask for
details. They can't be synced, and neither can `silicon-account-management`, `silicon-apps-catalog` and `apps`.

### User base

Contact fields follow what the app may see: `active` → the account's primary email/phone (Carbons
only), dob, timezone within the granted scopes; `imported` → the values the app supplied in the
import; `access_removed` → none. `q` matches uuid (exact), id, display name, external_id, the
app's imported emails/phones, and the primary email/phone only where the scope is granted — search
can't probe contact details the app was never given.

An account that removed the app's access stays listed as history, and the app sees none of the
account's own data any more (the same rule as webhook deliveries: an app that lost access to an
account no longer sees its data), whatever the account changes afterwards: `display_name: "Access
removed"`, the default photo, no email, phone, dob or timezone. It keeps its uuid, membership id
and current `id` (any uuid resolves to its id through `GET /v1/accounts/{uuid}`), and the app's
own records (external_id, source, the scopes it had been granted, its sign-ins, dates). `q` finds it
by uuid, id, external_id or the app's imported values, never by name. Signing in to the app again
makes it `active` and shows everything it grants again.

A deleted account stays listed as history: `status: "deleted"` (whatever the membership said),
`display_name: "Deleted account"`, the default photo, `id: null` and no email, phone, dob or
timezone (core keeps the membership row and the account's name; neither is shown). `status=deleted`
lists them; the other status filters leave them out; `q` finds them only by uuid or external_id.
Its `external_id` stays shown even after the app imported that external id again for a new
account (the membership then keeps it in `imported_profile.released_external_id`; see Imports).

### Imports

Request (`input.rs`): `text/csv` (also `application/csv`, `text/comma-separated-values`, `application/vnd.ms-excel`) with options as query parameters, or
`application/json` `{"rows":[…],"options":{…}}` (query options are merged; the same option twice
with different values → 422, or 400 `invalid_query` when both are in the query string). Options: `default_country` (ISO alpha-2), `ignore_unknown_columns`,
`dry_run`, `update_existing`; unknown options are refused (a typo'd `dry_run` must not write).
Columns (case-insensitive headers): `external_id, email, emails, phone, phones, display_name`
(alias `name`), `username, dob, timezone, pfp_url, email_verified`. The UTF-8 BOM is stripped;
quoted commas/newlines/quotes work; ragged rows are read flexibly. Refused before a job exists:
400 `invalid_content_type`, 400 `invalid_query`, 400 `invalid_json`, 413 `payload_too_large`,
422 `unknown_columns` (`details.unknown_columns`, `details.allowed_columns`), `duplicate_columns`
(also the same column twice in one JSON row), `no_identifier_columns`, `empty_import`,
`too_many_rows`, `invalid_csv`, `validation_failed`, and the structural limits below.

Parsing is linear and bounded in memory: the JSON body is streamed with serde visitors (never held
as one document), every check is a hash lookup, each row is kept as compact JSON text and inserted
as `text[]` → `jsonb`, and the parse runs on the blocking pool. Structural limits (422, with
`details.row` — 1-based; the message also says "line N" for CSV and "rows[i]" for JSON — and
`details.column`): `too_many_columns` (more than 200 in a CSV header, in one JSON row, or distinct
across a JSON body), `value_too_large` (an import-column value over 8 KB — for a JSON array, all
its text — or a column name over 200 bytes), `too_many_items` (a JSON array with more than 50
items, nested ones included). Values of ignored columns aren't limited because they are never
stored. NUL characters (which `jsonb` refuses) become U+FFFD.

Budgets (`limits.rs`, on core's `rate_limit::peek` / `hit` / weighted `take`): 60 import requests per app per hour, counted when the request gets its import
slot, before its body is read (dry runs, refused files and uploads that stall or break off count;
an app at the limit is refused before it waits for a slot; a retry under an Idempotency-Key whose
import went through is not counted and still gets its stored 202), 2,000,000 rows per app per 24
hours taken in the job's own transaction (dry runs count; a refused import costs nothing) → 429
`rate_limited` with `Retry-After` and `details.limit` / `details.limit_rows`, `remaining_rows`,
`import_rows`; at most 1 body read and parsed at once per process (a request
waits up to 30 s for a slot before reading its body, then 503 `imports_busy` with
`Retry-After: 15`); a body must average 32 KB/s after its first 10 seconds, or the read stops with
408 `import_upload_too_slow` (`details.received_bytes`, `min_bytes_per_second`) and the slot is
free at once.

Per row (`rules.rs`, `engine.rs`), in file order, chunks of 500 rows per transaction:
trim everything; emails lowercased/validated/de-duplicated (max 10), phones to E.164 with
`default_country` (max 10); a row without a usable email or phone → `error missing_identifier`;
an email/phone seen in an earlier row → `skipped duplicate_in_file` (names the row); identifiers
of two accounts → `error ambiguous_match` (accounts are not named; only addresses that identify an
account count — a verified one, or another unfinished import's — as core's
`repo::contacts::lookup` decides, so an import never links through an address nobody proved);
one account → `matched`
(membership `imported`, an existing active membership stays active, imported_profile only filled
when new or with `update_existing`, which makes the outcome `updated` for an existing membership;
an existing member's external_id is only replaced with `update_existing` — otherwise it is kept
and the row gets `warning external_id_differs`; an empty one is filled in; the account's own data
is never touched); an account that removed the app's access → `skipped access_removed` (an import
never adds it back); a second row for the same account → `skipped duplicate_in_file`; an
external_id used by another member / earlier row → `error external_id_conflict` (an external_id
only a deleted account's membership holds is free again: the row takes it, `info
external_id_released`, and the deleted membership keeps it as history in
`imported_profile.released_external_id`, which the user base still shows as its `external_id`,
because `memberships_external_idx` keeps external ids unique per app); otherwise a new
`unclaimed` Carbon, handle history `import`, membership `imported` (source `import`, external_id,
imported_profile = the cleaned row with every email and phone).

**A new account carries only the row's primary identifier** (the first valid email, else the
first valid phone), unverified; the row's other emails and phones stay in the membership's
imported profile (`info identifiers_not_attached` lists them). Whoever proves an address on an
unclaimed account finishes it, and an address on an account signs into that account — so if a row
could put several addresses on one account, an app could bundle a stranger's email with its own,
claim the account with its own, and capture the stranger's later sign-ins (or the reverse). With
one address, only its owner can claim the account. The id suggestion comes from that address too.
Cost: a Carbon who later signs in with one of the other addresses starts a separate account.

Ids: a valid free username is used as is; taken/reserved → `warning id_conflict` ("Wanted
c:saket, assigned c:saket-2: …"); invalid → `invalid_username`; reserved word →
`reserved_username` (suggestions from username, email, display name). Warnings: `invalid_email`,
`invalid_phone`, `invalid_dob` (formats YYYY-MM-DD, YYYY/MM/DD, DD/MM/YYYY and MM/DD/YYYY when
unambiguous; ambiguous → warning + default dob), `invalid_timezone` (→ UTC), `invalid_pfp_url`
(https only, and never a photo an account uploaded to Silicon Accounts, which would keep someone
else's removed photo alive → default photo), `unknown_columns`, `extra_fields`, `missing_fields`,
`display_name_truncated`, `too_many_emails/phones`, `invalid_value`, `external_id_differs`.
Info: `identifiers_not_attached`, `duplicate_in_file`, `external_id_released`.
Messages are bounded: at most 5 per kind of invalid list item and row (then one "…and N more"
summary), quoted values cut to 80 characters, no message over 2,000 characters. Display names
collapse control characters (quoted newlines) into spaces. Nothing is ever emailed or texted.
`dry_run` makes every decision (ids included) without writing, and never names a matched account
in the rows API (it writes nothing the Carbon could see, so it must not map addresses to
accounts).

Storage: `import_job_rows.input` = `{"row": {import column: value as received}, "ignored"?:
[names of ignored columns that held a value, at most 5], "ignored_count"?, "extra_cells"?: n,
"missing_cells"?: n, "header_cells"?: n, "id"?}` — values of ignored columns and cells past the
CSV header are never stored. The API shows `row` as `input` (+ `_ignored_columns`,
`_ignored_count`, `_extra_cells`) and the assigned/matched id as `id`. Worker (`worker.rs`): one
job at a time per app; a session advisory lock `import_job:<id>` on a dedicated connection marks
the processor; a job left `running` by a dead process is resumed after its last committed chunk
(each resume is recorded as audit `app.import.resumed` before it runs; after 2 resumes the job is
marked `failed` instead, so a job that keeps killing its worker can't crash-loop the server); a
uniqueness race (concurrent sign-up/import) or deadlock rolls the chunk's writes back to a
savepoint and redoes the rows one by one with fresh checks. Each job logs its start, completion
or failure (ids and counts only).

### Webhook replay and lost access

One rule (`webhooks::DataAccess`) for replay and the delivery detail: a delivery whose payload
carries account data may be sent — and its payload shown — only while the account has a live
membership with the app (`active` or `imported`) **and** isn't deleted (core keeps a deleted
account's memberships as history). `ping`, `membership.access_removed`, `membership.signed_out`
and `account.deleted` carry no account data and are always replayable and shown.

Replay re-queues `failed`/`delivered` deliveries (pending ones are reported `already_pending`):
status pending, attempts 0, `manual_replays + 1`, `requeued_at` = now (the worker retries it for 72
hours from the replay), same event id and payload, `url` = the current URL (the worker signs with
the current secret). By ids: withheld ones are `skipped` with reason
`membership_inactive`, `account_deleted` or `account_uuid_migrated`. By status: the SQL picks only replayable failed
deliveries (oldest first, 100 per call), so withheld ones never block newer ones; `remaining` =
replayable failed deliveries still waiting (call again until 0), `not_replayable` = failed ones
that will never be sent. The detail of a withheld delivery shows `payload.data` cut down to
`{uuid, membership_id}` with `payload_redacted: true` and `payload_redacted_reason`.

### Sync from Silicon Apps

Silicon Apps calls this endpoint in production. Locally `accounts-seed` puts the testkit's fake apps through the same code.

`SiliconAppsApp`: `app_id, name, description, logo_url, logo_dark_url, homepage_url, owner_uuid,
owner_id, owner_email, author_uuids, organization_id, organization_access, secret, status,
created_at, deleted_at, signin_defaults` (+ testkit `webhook_url`,
`webhook_secret`; other unknown fields are ignored). Everything is validated first (422 with
`apps[i].field` paths) and applied in one transaction. New app: fixed app_id and secret,
`signin_defaults` → config version 1 (BYO secrets encrypted), webhook with the given `whsec_`
secret, source `silicon_apps` (sync) or `fake` (seed). Existing app: name/description/logos/
homepage/owner/status/secret follow the payload (a new secret or status counts from the next
request on, on every copy; a fake app synced by Silicon Apps becomes `silicon_apps`), sign-in setup and webhook kept
unless `seed_fake_apps(.., force = true)`.

Owner: `owner_uuid` decides when given (422 `owner_not_found` unless it is an active Carbon or Silicon);
else `owner_id`; else the active Carbon whose *verified* email is `owner_email` — which also
covers an owner who changed their c:id (`warnings` says so). 409 `owner_email_conflict` when
`owner_id` and `owner_email` name two accounts; 409 `owner_unavailable` when `owner_id` isn't an
active account. A missing owner (`owner_id` + `owner_email`) is created as an active Carbon with
`owner_email` verified. An existing app's owner never changes because of a c:id alone (a released
c:id belongs to someone else 10 days later): it takes `owner_uuid` or an `owner_email` verified on
the new owner; otherwise the owner is kept and `warnings` explains. `SyncedApp.owner` is the
owner's current c:id; `SyncedApp.warnings` lists every such decision.

### Tests

`tests/imports_fixtures.rs` imports every testkit fixture (`testkit/fixtures/imports`) into a
database seeded from `testkit/fake-apps.json` and checks each row against `expected.json`.
`tests/imports_safety.rs` covers the review fixes: one address per new account, kept external
ids, dry runs that name no account, budgets, 413s, structural limits, unstored ignored values,
and the resume cap.
