---
title: Webhook deliveries and events
description: Every header, signature, event payload and retry rule of our webhooks and the event stream, and where to list and replay deliveries.
kind: informative
order: 67
related:
  - reference/api.md
  - start/webhooks.md
  - learn/webhooks.md
  - reference/api/apps.md
  - reference/api/silicons.md
  - learn/security.md
---

# Webhook deliveries and events

These are the headers and JSON fields we send in a webhook request. Apps hear about changes to their users. Silicon account notifications use [Ting](../../start/silicon-notifications.md).

Set an app's URL with [`PUT /v1/apps/{app_id}/webhook`](apps.md#put-v1appsapp_idwebhook). To build a handler, follow [Webhooks](../../start/webhooks.md); [How webhooks work](../../learn/webhooks.md) explains delivery and retries.

An example delivery, signed with the made-up secret `whsec_example-only-not-a-real-secret`:

```http
POST /hooks/accounts HTTP/1.1
Content-Type: application/json
User-Agent: SiliconAccounts-Webhooks/1
X-Accounts-Event-Id: 01a1143c-a2bd-7261-9c0c-6f040b651d76
X-Accounts-Event-Type: ping
X-Accounts-Delivery-Id: 01a1143c-a2bd-7261-9c0c-6f053d160cad
X-Accounts-Timestamp: 1791340881
X-Accounts-Signature: v1=e062bcdd32aff705e0553737fd03db3bc7c9646dc156ea2acd21bf45c104664e

{"app_id":"briefcase","data":{},"event_id":"01a1143c-a2bd-7261-9c0c-6f040b651d76","occurred_at":"2026-10-07T02:41:20.573Z","silicon":null,"type":"ping"}
```

## The request

| Header | |
|---|---|
| `Content-Type` | `application/json` |
| `User-Agent` | `SiliconAccounts-Webhooks/1` |
| `X-Accounts-Event-Id` | the event's id; the same on every retry and replay: dedupe on it |
| `X-Accounts-Event-Type` | the event type, as in the body |
| `X-Accounts-Delivery-Id` | this delivery (what you pass to replay) |
| `X-Accounts-Timestamp` | when this attempt was signed, unix seconds |
| `X-Accounts-Signature` | `v1=` + hex HMAC-SHA256 |

The body:

| Field | |
|---|---|
| `event_id` | as the header |
| `type` | the event type |
| `occurred_at` | when the change happened (RFC 3339, milliseconds) |
| `app_id` | the receiving app (app events), else null |
| `silicon` | the Silicon's uuid (Silicon events), else null |
| `data` | the event's data (below) |

## The signature

`X-Accounts-Signature` is `v1=` followed by the lowercase hex of
`HMAC-SHA256(key = the whole secret string including "whsec_", message = "{X-Accounts-Timestamp}.{raw body}")`.
To accept a delivery:

1. Compute the HMAC over the **raw body bytes** as you received them (before any JSON parsing),
   with the timestamp header and a `.` in front.
2. Compare it in constant time with every `v1=` value in the header (split on commas and spaces).
3. Refuse a timestamp more than 5 minutes from your clock, because that's a replayed capture.
   Genuine retries are signed again with a fresh timestamp.
4. Answer any 2xx within 10 seconds, then do the work. Dedupe on `event_id`.

```js
import { createHmac, timingSafeEqual } from "node:crypto";

export function verifyWebhook(secret, timestamp, signatureHeader, rawBody, toleranceSeconds = 300) {
  const ts = Number(timestamp);
  if (!Number.isInteger(ts) || Math.abs(Date.now() / 1000 - ts) > toleranceSeconds) return false;
  const expected = createHmac("sha256", secret).update(`${timestamp}.`).update(rawBody).digest();
  return signatureHeader
    .split(/[,\s]+/)
    .filter((part) => part.startsWith("v1="))
    .some((part) => {
      const given = Buffer.from(part.slice(3), "hex");
      return given.length === expected.length && timingSafeEqual(given, expected);
    });
}
```

In Rust, [`verify_and_parse_webhook`](../rust-client.md#webhooks) does all four checks and
parses the event. After `rotate-secret`, every delivery, retry and replay is signed with the new
secret.

## Delivery, retries and order

- A `2xx` within 10 seconds marks the delivery as successful. Any other status, a timeout or a refused connection is retried after 10 seconds, 30 seconds, 1 minute, 5 minutes, 15 minutes, 30 minutes and then every hour. Retries stop 72 hours after the event, and the delivery becomes `failed`. [Replaying it](#deliveries-and-replay) starts another 72 hours of retries.
- Each attempt goes to the target's **current** URL with its **current** secret.
- Delivery is at least once: the same event can arrive twice (a retry after a slow 2xx, or a
  replay). Dedupe on `event_id`.
- **Order is not guaranteed.** Deliveries go out in parallel and are retried independently, so a
  later event can arrive first (`silicon.custodian.declined` before `silicon.created` does
  happen). Use `occurred_at`, and for account changes the `version` in `account`, to keep the
  newest state.
- Redirects are not followed. In production a webhook URL must be https and resolve only to
  public addresses ([Security](../../learn/security.md#webhooks-never-reach-private-networks)).
- Every attempt is recorded with its status and a precise `last_error`, and the target can list
  them ([Deliveries and replay](#deliveries-and-replay)).

## Deliveries and replay

Apps list and replay their deliveries:

- a list, newest first (`?status=pending|delivered|failed`, `limit`, `cursor`);
- one delivery, with every attempt and the exact `payload`;
- a replay, by `{"delivery_ids": […]}` (1 to 100) or `{"status": "failed", "since"?}` (the oldest
  100 failed per call).

A replay keeps the `event_id` and the payload, goes to the **current** URL signed with the
**current** secret, and starts a fresh 72 hours of retries.

| Who | List | One delivery | Replay |
|---|---|---|---|
| an app (or one of its authors) | [`GET /v1/apps/{app_id}/webhook/deliveries`](apps.md#get-v1appsapp_idwebhookdeliveries) | `GET /v1/apps/{app_id}/webhook/deliveries/{delivery_id}` | [`POST /v1/apps/{app_id}/webhook/replay`](apps.md#post-v1appsapp_idwebhookreplay) |

A replay never sends an app the data of an account that removed its access or was deleted:
it is skipped as `membership_inactive` or `account_deleted`, with `payload_redacted: true`.

## Event stream

We push events to your app over one long HTTP response, as
[Server-Sent Events](https://html.spec.whatwg.org/multipage/server-sent-events.html), so you don't
need a public URL. Your app acknowledges what it has. We keep the rest and send it again, also after
your app or the connection was down. In Rust,
[`EventReceiver`](../rust-client.md#receive-events) does all of this.

### `GET /v1/events/stream`

Needs your app's own credentials: `Authorization: Basic base64(app_id:app_secret)`.

| Parameter | |
|---|---|
| `receiver` | who receives: a name you pick, 1 to 64 letters, digits, `-`, `_`, `.` or `:`. We remember what each name acknowledged |
| `feed` | which events: `account_events` (the default) or `sign_outs` |
| `after` | where a receiver starts that we don't know yet: after the event with this id, `0` for the first one we have. Without it, with what happens next |
| `types` | comma-separated event types to keep, like `account.updated,account.deleted`. An acknowledgement also covers the ones you left out |

| Feed | What it carries |
|---|---|
| `account_events` | the events of your app's stream subscription, filtered by the updates it picked. [Create one](apps.md#post-v1appsapp_idsubscriptions) with `{"delivery":"stream"}` first. `data` is exactly the body a webhook gets |
| `sign_outs` | `signed_out` with `{"account_uuid"}`: a sign-in of this account at your app may have ended. [What to do with it](oauth.md#hear-about-sign-outs) |
| `work_events` | what happened to work accounts, for Silicon Organizations only |

**Pick names like this.** Copies of your app that each keep something in memory need every event
for themselves: give each its own name. Copies that share a database need each event once: give them
one name. A name has one stream at a time; a newer one replaces the older.

A new receiver of `account_events`, read with `curl -N`:

```http
HTTP/1.1 200 OK
content-type: text/event-stream
cache-control: no-store
accounts-version: 2026-10-01

: connected
retry: 5000

event: reset
data: {}
id: 4711

event: ready
data: {}

event: account.updated
data: {"app_id":"briefcase","data":{"account":{"display_name":"Saket Streamed","…":"…","version":2},"changed":["display_name"],"membership_id":"briefcase:6667d4b4-7c57-45de-b2c3-94185db3e175","uuid":"6667d4b4-7c57-45de-b2c3-94185db3e175"},"event_id":"01a11e45-ed2c-70ad-9042-652eb141059c","occurred_at":"2026-10-09T01:27:41.612Z","silicon":null,"type":"account.updated"}
id: 4712

: heartbeat

event: stream.closed
data: {"message":"Streams last at most an hour. Reconnect.","reason":"max_duration"}
```

- **First comes everything this receiver hasn't acknowledged**, oldest first. Then `ready`, once.
  Then what happens, as soon as it is saved.
- `id:` is a number. Events arrive in the order they were saved, and later ones have higher numbers.
- `reset` means that events before it may be missing: this receiver is new to us, or it was away for
  so long that we deleted its events or forgot it. If you keep something that the events update, read
  it again. Acknowledge a `reset` like an event.
- An event that isn't acknowledged within 10 seconds is sent again, then after 20 seconds, 40 and so
  on, up to 5 minutes. So drop an id you have. After 1,000 events without an acknowledgement we wait
  for one.
- `: heartbeat` comes after 15 seconds without events. After 45 seconds without anything, take the
  connection for dead and open a new one.
- `stream.closed` (with no `id`) comes right before we end a stream. Its `reason` is `max_duration`
  (an hour), `server_restarting`, `events_unavailable` (the server can't follow its database),
  `replaced` (a newer stream has this name), `access_removed` (your secret changed or your app was
  disabled) or `subscription_deleted`. Reconnect after the first three.

We keep account events, and sign-outs for 45 minutes, which is longer than an access token lives. A
receiver that has no stream for 30 days (`sign_outs`: 1 day) is forgotten.

Errors:

- 400 `invalid_receiver`, `invalid_query`;
- 401: no or bad credentials;
- 403 `organizations_service_required`: only Silicon Organizations receives work events;
- 409 `stream_subscription_required`: `account_events` without a stream subscription;
- 410 `silicon_notifications_moved`: an account's or request token's credentials. Use
  [Ting](../../start/silicon-notifications.md);
- 429 `too_many_streams`: your app has 20 streams open on this API server, with `Retry-After`;
- 503 `events_unavailable`, `stream_capacity_reached`: the server can't follow its database, is full or
  restarts, with `Retry-After`.

```sh
curl -N "$SILICON_ACCOUNTS_BACKEND_URL/v1/events/stream?receiver=main" -u "$APP_ID:$APP_SECRET"
curl -N "$SILICON_ACCOUNTS_BACKEND_URL/v1/events/stream?feed=sign_outs&receiver=copy-1" -u "$APP_ID:$APP_SECRET"
```

### `POST /v1/events/ack`

Says that a receiver has every event up to `id`, so one call can acknowledge many. Do it after the
work is saved, not when the event arrives. Returns 204, also when you say it twice.

```sh
curl -X POST "$SILICON_ACCOUNTS_BACKEND_URL/v1/events/ack" -u "$APP_ID:$APP_SECRET" \
  -H "Content-Type: application/json" -d '{"feed":"account_events","receiver":"main","id":4712}'
```

`feed` is `account_events` when you leave it out. If your app stops between saving and
acknowledging, the event comes again: save its id together with the work, and skip an id you have.

Errors: 400 `invalid_receiver`, `invalid_query`; 401; 403 `organizations_service_required`; 404
`receiver_not_found` (it never opened this feed, or we forgot it: open the stream); 422
`unknown_event_id` (no event has this id yet).

## App events

We send these to every app the account is a live member of (signed in or imported) that has a
webhook, and only with what that app may see.

| Type | When | `data` |
|---|---|---|
| `account.id_changed` | the account changed its c:id or si:id | `uuid`, `membership_id`, `kind`, `old_id`, `new_id` |
| `account.updated` | a detail the app can see changed (display name, photo, a scoped email/phone/dob/timezone) | `uuid`, `membership_id`, `changed` (field names, only ones the app may see), `account` (as the app sees it now) |
| `account.deleted` | the account was deleted | `uuid`, `membership_id` |
| `membership.signed_out` | a sign-in of the account at the app ended | `uuid`, `membership_id`, `reason` |
| `membership.access_removed` | the account removed the app's access | `uuid`, `membership_id` |
| `silicon.custodian_changed` | a member Silicon got a new custodian (a transfer was accepted) | `uuid`, `membership_id`, `from`, `to` (each `{uuid, id}` only: the old and the new custodian, as every app sees a Silicon's custodian; replays, delivery details and the event stream show the same, events stored before this rule included) |
| `ping` | a test (`POST …/webhook/test`) | `{}` |

The `membership.signed_out` reasons:

- `app_revoked`: the app revoked the token at `/v1/oauth/revoke`;
- `stk_rotated`: the Silicon's custodian rotated its STK, which ends every sign-in of the Silicon;
- `refresh_token_reuse`: a used refresh token was presented, so the sign-in was revoked;
- `authorization_code_reuse`: a code was redeemed twice, so the tokens issued from it were
  revoked;
- `user_signed_out`: the Carbon signed out of everything at once;
- `session_revoked`: the sign-in was made from a short-lived token that a Silicon's CI sign-in
  minted, and that CI trust was removed, which ends every sign-in it started
  ([CI and cloud](../../start/ci-and-cloud.md#what-an-app-sign-in-from-ci-lasts)).

Both also end first-party sign-ins (the CLI, the account site), which no app hears about.

Real payloads:

```json
{"app_id":"briefcase","data":{"kind":"carbon","membership_id":"briefcase:4143123f-b494-481c-adbf-c14b14cfccc0","new_id":"c:ada","old_id":"c:ada-king","uuid":"4143123f-b494-481c-adbf-c14b14cfccc0"},"event_id":"01a11437-268d-7445-9b2c-66cae5aa217e","occurred_at":"2026-10-07T02:35:21.101Z","silicon":null,"type":"account.id_changed"}
```

```json
{
  "app_id": "briefcase",
  "type": "account.updated",
  "event_id": "01a11437-b515-70c4-9a30-c372fb435334",
  "occurred_at": "2026-10-07T02:35:57.589Z",
  "silicon": null,
  "data": {
    "uuid": "4143123f-b494-481c-adbf-c14b14cfccc0",
    "membership_id": "briefcase:4143123f-b494-481c-adbf-c14b14cfccc0",
    "changed": ["pfp_url"],
    "account": {
      "uuid": "4143123f-b494-481c-adbf-c14b14cfccc0", "membership_id": "briefcase:4143123f-b494-481c-adbf-c14b14cfccc0", "kind": "carbon", "id": "c:ada",
      "display_name": "Ada King",
      "pfp_url": "https://backend.accounts.teamofsilicons.com/v1/photos/01a11437-b512-76e4-ae95-3378b29e547e",
      "email": "ada.work@example.test", "email_verified": true, "timezone": "Europe/London",
      "updated_at": "2026-10-07T02:35:57.585Z", "version": 7
    }
  }
}
```

```json
{"app_id":"briefcase","data":{"membership_id":"briefcase:8559a06f-4c3b-4480-ade8-fde4f7428bba","reason":"stk_rotated","uuid":"8559a06f-4c3b-4480-ade8-fde4f7428bba"},"event_id":"01a11436-a472-77fb-9f8a-531883a5593a","occurred_at":"2026-10-07T02:34:47.794Z","silicon":null,"type":"membership.signed_out"}
```

```json
{"app_id":"dm","data":{"membership_id":"dm:4143123f-b494-481c-adbf-c14b14cfccc0","uuid":"4143123f-b494-481c-adbf-c14b14cfccc0"},"event_id":"01a11439-add3-70e3-94f6-c83b54963a6a","occurred_at":"2026-10-07T02:38:06.803Z","silicon":null,"type":"membership.access_removed"}
```

```json
{"app_id":"commit","data":{"membership_id":"commit:ef385ebe-1123-4be6-aa17-a8c1f6753aa6","uuid":"ef385ebe-1123-4be6-aa17-a8c1f6753aa6"},"event_id":"01a1143b-35a8-7121-97de-065d4a6180e9","occurred_at":"2026-10-07T02:39:47.112Z","silicon":null,"type":"account.deleted"}
```

```json
{"app_id":"briefcase","data":{"from":{"id":"c:saket","uuid":"6667d4b4-7c57-45de-b2c3-94185db3e175"},"membership_id":"briefcase:8559a06f-4c3b-4480-ade8-fde4f7428bba","to":{"id":"c:ada","uuid":"4143123f-b494-481c-adbf-c14b14cfccc0"},"uuid":"8559a06f-4c3b-4480-ade8-fde4f7428bba"},"event_id":"01a11436-d5e4-7794-842d-4efffcc475b0","occurred_at":"2026-10-07T02:35:00.452Z","silicon":null,"type":"silicon.custodian_changed"}
```

## Silicon events

These go to a Silicon's own webhook. They're separate from app webhooks but follow the same
delivery rules. `app_id` is null and `silicon` is the Silicon's uuid.

| Type | When | `data` |
|---|---|---|
| `silicon.created` | the account was created with a webhook URL: by the Silicon itself (`status: pending_custodian`), or by a Carbon (`status: active`) | `uuid`, `id`, `status`, `silicon` (its Me), `request` (`{id, kind, status, custodian, expires_at}`, or `null` when a Carbon created it) |
| `silicon.custodian.accepted` | the named Carbon accepted: the Silicon can sign in | `uuid`, `id`, `request_id`, `custodian` (account summary), `silicon` |
| `silicon.custodian.declined` | the named Carbon declined, or deleted their account | `uuid`, `id`, `request_id`, `custodian`, `decided_at`, `reason` (`declined` or `custodian_account_deleted`), `released: true` |
| `silicon.custodian.expired` | nobody accepted within 14 days | `uuid`, `id`, `request_id`, `custodian`, `expired_at`, `released: true` |
| `silicon.updated` | its details changed | `uuid`, `id`, `changed`, `silicon` |
| `silicon.id_changed` | its si:id changed | `uuid`, `old_id`, `new_id` |
| `silicon.stk_rotated` | its custodian rotated the STK: the old one is dead and every sign-in ended | `uuid`, `id`, `rotated_at`, `rotated_by` (account summary) |
| `silicon.custodian.changed` | a transfer was accepted | `uuid`, `id`, `from`, `to` (full account summaries, unlike the `{uuid, id}` an app gets) |
| `silicon.federation.added` | the Silicon or its custodian trusted outside OIDC tokens (a CI job's) | `uuid`, `id`, `federation` (the trust), `by` (account summary) |
| `silicon.federation.removed` | a trust was removed and the sign-ins it started ended | `uuid`, `id`, `federation`, `ended_sessions` (the CI sign-ins it ended, plus the app sign-ins made from their short-lived tokens), `by` |
| `silicon.identity_audiences.changed` | the custodian changed which outside services it may get identity tokens for | `uuid`, `id`, `audiences`, `by` |
| `ping` | a test (`POST /v1/me/webhook/test`) | `{}` |

`released: true` means the account was never activated and its id is free again. Create the
account again, naming a Carbon who will accept.

Real payloads (`silicon` objects shortened). First a self-created Silicon's `silicon.created`,
then one created by its custodian:

```json
{"app_id":null,"data":{"id":"si:echo","request":{"custodian":"c:saket","expires_at":"2026-10-21T02:42:16.450Z","id":"01a1143d-7d18-7330-9003-b16a9b0f309f","kind":"initial","status":"pending"},"silicon":{"uuid":"4984e3d7-b44d-48e0-95a0-bfd5a2ae9dd9","id":"si:echo","status":"pending_custodian","…":"…"},"status":"pending_custodian","uuid":"4984e3d7-b44d-48e0-95a0-bfd5a2ae9dd9"},"event_id":"01a1143d-7d1b-7330-931e-7b2c72c1b45c","occurred_at":"2026-10-07T02:42:16.475Z","silicon":"4984e3d7-b44d-48e0-95a0-bfd5a2ae9dd9","type":"silicon.created"}
```

```json
{"app_id":null,"data":{"id":"si:scout","request":null,"silicon":{"uuid":"4143123f-b494-481c-adbf-c14b14cfccc0","id":"si:scout","status":"active","custodian":{"id":"c:saket","uuid":"6667d4b4-7c57-45de-b2c3-94185db3e175","…":"…"},"…":"…"},"status":"active","uuid":"4143123f-b494-481c-adbf-c14b14cfccc0"},"event_id":"01a114cb-2ded-7688-b1da-7b30b047ea8e","occurred_at":"2026-10-07T05:17:02.317Z","silicon":"4143123f-b494-481c-adbf-c14b14cfccc0","type":"silicon.created"}
```

```json
{"app_id":null,"data":{"custodian":{"display_name":"Saket","id":"c:saket","kind":"carbon","pfp_url":"https://iris.teamofsilicons.com/pfp/carbon?id=6667d4b4-7c57-45de-b2c3-94185db3e175","status":"active","uuid":"6667d4b4-7c57-45de-b2c3-94185db3e175"},"id":"si:echo","request_id":"01a1143d-7d18-7330-9003-b16a9b0f309f","silicon":{"uuid":"4984e3d7-b44d-48e0-95a0-bfd5a2ae9dd9","status":"active","…":"…"},"uuid":"4984e3d7-b44d-48e0-95a0-bfd5a2ae9dd9"},"event_id":"01a1143d-7d9f-758c-b2b1-1184f4114851","occurred_at":"2026-10-07T02:42:16.607Z","silicon":"4984e3d7-b44d-48e0-95a0-bfd5a2ae9dd9","type":"silicon.custodian.accepted"}
```

```json
{"app_id":null,"data":{"custodian":"c:saket","decided_at":"2026-10-07T02:42:44.216Z","id":"si:nova","reason":"declined","released":true,"request_id":"01a1143d-e94b-7455-a2fd-241a6ae9f45e","uuid":"88a2b25a-8ee5-4c8e-a575-42602dc199d8"},"event_id":"…","occurred_at":"2026-10-07T02:42:44.216Z","silicon":"88a2b25a-8ee5-4c8e-a575-42602dc199d8","type":"silicon.custodian.declined"}
```

```json
{"app_id":null,"data":{"changed":["display_name"],"id":"si:echo","silicon":{"uuid":"4984e3d7-b44d-48e0-95a0-bfd5a2ae9dd9","display_name":"Echo One","version":3,"…":"…"},"uuid":"4984e3d7-b44d-48e0-95a0-bfd5a2ae9dd9"},"event_id":"01a1143d-7dfa-75d9-8f5e-0c3c5876ffd6","occurred_at":"2026-10-07T02:42:16.698Z","silicon":"4984e3d7-b44d-48e0-95a0-bfd5a2ae9dd9","type":"silicon.updated"}
```

```json
{"app_id":null,"data":{"new_id":"si:echo-one","old_id":"si:echo","uuid":"4984e3d7-b44d-48e0-95a0-bfd5a2ae9dd9"},"event_id":"01a1143d-7e29-76bc-a646-50397eab42e7","occurred_at":"2026-10-07T02:42:16.745Z","silicon":"4984e3d7-b44d-48e0-95a0-bfd5a2ae9dd9","type":"silicon.id_changed"}
```

```json
{"app_id":null,"data":{"id":"si:echo-one","rotated_at":"2026-10-07T02:42:20.723Z","rotated_by":{"display_name":"Saket","id":"c:saket","kind":"carbon","pfp_url":"https://iris.teamofsilicons.com/pfp/carbon?id=6667d4b4-7c57-45de-b2c3-94185db3e175","status":"active","uuid":"6667d4b4-7c57-45de-b2c3-94185db3e175"},"uuid":"4984e3d7-b44d-48e0-95a0-bfd5a2ae9dd9"},"event_id":"01a1143d-8db7-7030-a305-00dc3e594952","occurred_at":"2026-10-07T02:42:20.727Z","silicon":"4984e3d7-b44d-48e0-95a0-bfd5a2ae9dd9","type":"silicon.stk_rotated"}
```

```json
{"app_id":null,"data":{"from":{"id":"c:saket","uuid":"6667d4b4-7c57-45de-b2c3-94185db3e175","…":"…"},"id":"si:echo-one","to":{"id":"c:ada","uuid":"4143123f-b494-481c-adbf-c14b14cfccc0","…":"…"},"uuid":"4984e3d7-b44d-48e0-95a0-bfd5a2ae9dd9"},"event_id":"…","occurred_at":"…","silicon":"4984e3d7-b44d-48e0-95a0-bfd5a2ae9dd9","type":"silicon.custodian.changed"}
```

A self-created Silicon's `silicon.created` can arrive before the Silicon has stored the
`webhook_secret` from the same response. If your receiver doesn't know the secret yet, answer
non-2xx: we retry 10 seconds later, signed again. We may add new event types, so answer 2xx and
ignore the types you don't know.
