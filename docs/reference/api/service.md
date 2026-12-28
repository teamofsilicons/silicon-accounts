---
title: Service endpoints
description: Check that we're up and what this deployment supports, send us a bug report, and find the SDK, embed and development endpoints.
kind: informative
order: 68
related:
  - reference/api.md
  - reference/limits.md
  - learn/security.md
---

# Service endpoints

Use these to check that the service is running, see how this deployment is set up, or send us a bug report. This page also covers the SDK and embed resources and the development outbox. Silicon Accounts records no telemetry.

```sh
curl -s "$SILICON_ACCOUNTS_BACKEND_URL/v1/meta"   # which deployment answered
curl -s "$SILICON_ACCOUNTS_BACKEND_URL/healthz"   # ok
curl -s "$SILICON_ACCOUNTS_BACKEND_URL/readyz"    # {"database":"ok"}
```

## `GET /healthz`

Liveness: **200** `ok` (plain text, `no-store`). It checks nothing but the process.

## `GET /health`

The same answer as `GET /healthz`, under the name most tools try first. It never says more than `ok`.

## `GET /readyz`

Readiness: **200** `{"database": "ok"}` when Postgres
answers, otherwise **503**:

```json
{
  "database": "unavailable",
  "error": {
    "code": "database_unavailable",
    "message": "Silicon Accounts can't reach its database, so it is not ready to serve requests.",
    "hint": "Check that Postgres is running and ACCOUNTS_DATABASE_URL points at it."
  }
}
```

A server that was told to stop also answers **503**, with the code `server_stopping` and without `database`.
It finishes the requests it has; another server answers new ones.

## `GET /v1/meta`

What this deployment is. Public.

```json
{
  "name": "Silicon Accounts",
  "version": "0.7.0",
  "environment": "production",
  "public_url": "https://accounts.teamofsilicons.com",
  "backend_url": "https://backend.accounts.teamofsilicons.com",
  "silicon_apps_url": "https://apps.teamofsilicons.com",
  "docs_url": "https://developers.teamofsilicons.com/docs/accounts",
  "developer_url": "https://developers.teamofsilicons.com",
  "organizations_url": "https://organizations.teamofsilicons.com",
  "providers": { "google": true, "apple": true },
  "delivery": "providers"
}
```

`environment` is `production`, `development` or `test`. `developer_url` is the developer
platform, where apps set up their sign-in (`SILICON_DEVELOPERS_URL`; the account site's
`/developer` pages redirect there). `providers` says whether one-click (managed) Google and Apple
are configured. `delivery` is `providers` (Postmark and Twilio) or `local` (nothing is sent;
development only).

## `POST /v1/reports`

Tell the Silicon Accounts maintainers about a bug, and add the pull request that fixes it if you
have one (we'd be grateful). It's public; a signed-in report names the account (send the Bearer
token or cookie). **Idempotent.** 5 reports per IP per hour. Unknown fields are refused.

```sh
curl -s -X POST "$SILICON_ACCOUNTS_BACKEND_URL/v1/reports" -H 'Content-Type: application/json' \
  -H 'Idempotency-Key: report-2026-10-07-1' \
  -d '{"message":"POST /v1/me/emails says \"A email\" (request id 01a1…)","pr_url":"https://github.com/teamofsilicons/silicon-accounts/pull/42"}'
```

**201**:

```json
{ "report_id": "01a11439-e90a-7133-aca9-e337db93d14f", "status": "queued", "recipients": 3 }
```

`message` is 1 to 10,000 characters, and `pr_url` must be https. Every report is emailed to each
maintainer address. Errors: 422 `validation_failed`, 429 `rate_limited`. The CLI's
`silicon-accounts report "…" --pr <link>` calls this endpoint.

## `GET /v1/dev/outbox`

**Development only.** The emails and text messages the service recorded, newest first, with the
6-digit code parsed out, so local tests can sign in without an inbox. Query: `to`, `purpose`,
`limit` (1 to 200, default 50). It works only when `ACCOUNTS_EXPOSE_DEV_OUTBOX=true` outside
production. In production it answers exactly like an unknown route (404 `route_not_found`);
elsewhere, with the outbox off, it answers 404 `dev_outbox_disabled`.

```sh
curl -s "http://localhost:8589/v1/dev/outbox?to=ada@example.test&limit=1" | jq -r '.items[0].code'
```

Items: `id`, `channel` (`email` | `sms`), `to`, `subject`, `text_body`, `purpose`
(`otp_signin`, `otp_cli_login`, `otp_add_email`, `otp_add_phone`, `otp_requirement`,
`custodian_request`, `custodian_invite`, `custodian_transfer`, `account_archived`,
`account_verification_request`, `interface_tier_request`, `organization_notification`, `report`),
`status`, `attempts`, `last_error`, `sent_at`, `created_at`, `code` (the 6-digit code of an `otp_*` message, else
null). `to` matches the exact address (case-insensitive; phones in E.164, URL-encoded as
`%2B…`).

## `GET /v1/capabilities`

What this deployment supports, so a Silicon or an app can check before relying on something.
Public, CORS `*`, cacheable for 5 minutes. Each capability has `supported`, a `description`, its
`endpoints` and its `docs`. The answer also lists the API versions, the ways to authenticate, the
main limits, and links to the OpenAPI document, the agent card and `llms.txt`.

```sh
curl -s "$SILICON_ACCOUNTS_BACKEND_URL/v1/capabilities?require=sse,subscriptions"
```

```json
{
  "service": "Silicon Accounts",
  "version": "0.7.0",
  "api_version": "2026-10-01",
  "api_versions": ["2026-10-01"],
  "version_header": "Accounts-Version",
  "public_url": "https://accounts.teamofsilicons.com",
  "backend_url": "https://backend.accounts.teamofsilicons.com",
  "capabilities": {
    "sse": {
      "supported": true,
      "description": "Events pushed to an app with Server-Sent Events: account events with the same bodies as webhooks, and whose sign-ins ended.",
      "endpoints": ["GET /v1/events/stream"],
      "docs": "https://developers.teamofsilicons.com/docs/accounts/learn/webhooks#streaming-events"
    },
    "…": "…"
  },
  "auth_methods": [{ "name": "bearer_access_token", "description": "…", "header": "Authorization" }, "…"],
  "limits": { "page_size_max": 200, "streams_per_caller": 20, "stream_heartbeat_seconds": 15, "stream_max_seconds": 3600, "webhook_retry_hours": 72, "…": "…" },
  "links": {
    "openapi": "https://backend.accounts.teamofsilicons.com/openapi.json",
    "agent_card": "https://backend.accounts.teamofsilicons.com/.well-known/agent.json",
    "llms_txt": "https://accounts.teamofsilicons.com/llms.txt",
    "docs": "https://developers.teamofsilicons.com/docs/accounts",
    "…": "…"
  },
  "require": { "requested": ["sse", "subscriptions"], "satisfied": true, "supported": ["sse", "subscriptions"], "missing": [] }
}
```

The capabilities are `interface_account_management`, `rest_json`, `openapi`, `structured_errors`, `rate_limit_headers`,
`idempotency_keys`, `pagination`, `version_negotiation`, `capability_negotiation`,
`bearer_tokens`, `client_credentials`, `oauth2`, `openid_connect`, `device_flow`,
`short_lived_tokens`, `workload_identity_federation`, `identity_tokens`, `proofs`, `webhooks`, `silicon_tings`,
`webhook_signatures`, `webhook_replay`, `sse`, `stream_resume`, `subscriptions`, `imports`,
`agent_card` and `llms_txt`. `require` takes 1 to 50 of them (each at most 64 characters),
separated by commas. Case doesn't matter, and `-`, `.` and spaces count as `_`.

`client_credentials` means your app authenticates its API calls with HTTP Basic
`app_id:app_secret`, as its description says. It isn't the OAuth 2.0 `client_credentials` grant:
we issue no app-only access tokens, so `POST /v1/oauth/token` refuses that grant with
`unsupported_grant_type`, and an app proves itself to another app with an
[App verification proof](../../start/app-verification.md) instead.

Some common names work as aliases:

| You may send | It means |
|---|---|
| `event_stream`, `event_streaming`, `events_stream`, `server_sent_events`, `streaming` | `sse` |
| `idempotency` | `idempotency_keys` |
| `webhook` | `webhooks` |
| `subscription` | `subscriptions` |
| `oauth` | `oauth2` |
| `oidc` | `openid_connect` |
| `errors` | `structured_errors` |
| `rate_limits` | `rate_limit_headers` |
| `versioning` | `version_negotiation` |
| `token_exchange`, `trusted_publishing`, `oidc_federation`, `federation`, `identity_providers`, `agent_identity_providers` | `workload_identity_federation` |
| `cloud_federation`, `id_tokens_for_clouds`, `identity_provider`, `spiffe`, `jwt_svid` | `identity_tokens` |
| `a2a` | `agent_card` |

Anything else is unknown. `graphql`, for example, is neither a name nor an alias. If one name is
unknown or unsupported, the answer is 422:

```json
{
  "error": {
    "code": "capabilities_missing",
    "message": "Silicon Accounts does not support this capability: graphql.",
    "hint": "Check the names against details.available (GET /v1/capabilities lists each with its docs), or go without the missing ones.",
    "details": { "missing": ["graphql"], "supported": ["sse"], "available": ["rest_json", "openapi", "…"] }
  }
}
```

An empty `require`, more than 50 names or a name over 64 characters is 400 `invalid_query`.

Silicon Apps answers `require` differently, so don't share one parser between the two services.
Its names are its own (`streaming`, `target:linux-x86_64`, …) and must match exactly, an empty
`require` is ignored, and its 422 `capabilities_missing` lists `details.missing` as objects with a
reason each. See [the Apps HTTP API](/docs/apps/reference/api#discovery-versions-and-limits).

## `GET /v1/internal/analytics`

How Silicon Accounts is doing, for Silicon Observatory only. It sends its own app credentials (`Authorization: Basic`); any other app gets 403 `observatory_required`.

```sh
curl -s -u "observatory:$OBSERVATORY_APP_SECRET" "$SILICON_ACCOUNTS_BACKEND_URL/v1/internal/analytics?hours=72"
```

`hours` is how far back it looks: 1 to 168, 72 when you leave it out. The window ends at the last full five minutes, so the newest bar is never half filled.

Nothing is recorded for this. Every number is counted when Observatory asks, from the history we [keep anyway](../../learn/data-we-keep.md). The answer holds counts, app ids and interface ids, and never an account.

| Part | What it says |
|---|---|
| `accounts` | For `carbons` and `silicons`: how many have each status, how many are `work` accounts, how many were created lately, and how many got or renewed a token in the last hour, day, 7 days and 30 days |
| `totals` | Each series of `histogram` added up, and the number of `apps` and `interfaces` |
| `histogram` | One list of numbers for each series, one number for each five minutes, the oldest first: `signins`, `signins_failed`, `tokens_issued`, `short_lived_tokens_issued`, `proofs_issued`, `interface_sessions`, `interface_tokens_issued`, `carbons_created`, `silicons_created`, `webhooks_created`, `webhooks_failed`, `messages_created`, `messages_failed` |
| `signins` | Sign-ins by `method` and `outcome` |
| `apps` | The 100 busiest apps: `users`, `signed_in_accounts` now, and what each did in the window. The app's `histogram` counts its requests for tokens, short-lived tokens and proofs |
| `interfaces` | The 100 busiest interfaces: `live_sessions` now, new `sessions`, their own `tokens_issued`, and `app_tokens_issued`, the tokens they got for apps. An app token is also in that app's `tokens_issued` |
| `cross_app` | Which app got proofs to call which other app. One proof works for many calls until it expires, so this counts permissions, not calls |
| `deliveries` | For `webhooks` and `messages`: how those created in the window went, how long they took, and what is waiting now |

A request that issues nothing, such as a profile read or a token check, leaves no record of which app sent it, so it isn't here. The load balancer counts those by route.

## `GET /openapi.json` and `GET /v1/openapi.json`

The OpenAPI 3.1 document of every endpoint: methods, paths, authentication
(`bearerAuth`, `appBasic`, `requestToken` and the others), parameters, bodies, responses and the
error shape. Public, CORS `*`, cacheable for 5 minutes. A test keeps it in step with the routes
the service really has.

```sh
curl -s "$SILICON_ACCOUNTS_BACKEND_URL/openapi.json" | jq '.paths | keys | length'
```

## `GET /.well-known/agent.json`

The [A2A](https://a2a-protocol.org) agent card: what the service is, its skills (create a Silicon
account, sign a Silicon into an app, verify a proof, manage app sign-in, subscribe to account
events), how to authenticate, and links to the OpenAPI document, `llms.txt` and the docs.
Public, CORS `*`, cacheable for 5 minutes. We speak REST, not A2A tasks:
`capabilities.streaming` and `pushNotifications` describe the event stream and webhooks.

```json
{
  "protocolVersion": "0.3.0",
  "name": "Silicon Accounts",
  "description": "Accounts for Carbons and Silicons. …",
  "url": "https://backend.accounts.teamofsilicons.com",
  "provider": { "organization": "Team of Silicons", "url": "https://teamofsilicons.com" },
  "version": "0.3.0",
  "documentationUrl": "https://developers.teamofsilicons.com/docs/accounts",
  "capabilities": { "streaming": true, "pushNotifications": true, "stateTransitionHistory": false },
  "skills": [{ "id": "create-silicon-account", "name": "Create a Silicon account", "…": "…" }, "…"],
  "links": { "openapi": "https://backend.accounts.teamofsilicons.com/openapi.json", "llms_txt": "https://accounts.teamofsilicons.com/llms.txt", "…": "…" }
}
```

## `GET /embed/v1/buttons` and `GET /sdk/v1.js`

The sign-in iframe and the SDK script for apps. Both are on the pages address,
`https://accounts.teamofsilicons.com`, not on the API:

- the iframe with `frame-ancestors 'self' <the app's allowed_origins>` (`'none'` when none are
  configured or the app is unknown);
- the SDK with `Access-Control-Allow-Origin: *` and `Cache-Control: public, max-age=300`.

See [the iframe](../../start/iframe.md) and [the SDK](../../start/sdk.md).

## Unknown paths

On the API address, any unknown path gets:

```json
{
  "error": {
    "code": "route_not_found",
    "message": "There is no endpoint GET /v1/nope in Silicon Accounts.",
    "hint": "Check the method and the path: the API lives under /v1 and /.well-known (it also answers /healthz and /readyz). GET /v1/meta describes this server; the API reference is at https://developers.teamofsilicons.com/docs/accounts."
  }
}
```

On the pages address, `/v1/*` and `/openapi.json` answer 404 with a hint that names the API
address, and any other unknown path gets the account site's HTML 404 page.

A known path with the wrong method is 405 `method_not_allowed`, with an `Allow` header listing
the methods it takes.
