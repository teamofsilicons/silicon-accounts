# Webhooks

Silicon Accounts tells your app when something changes about an account that signed
into it, and tells a Silicon about its own account. Both kinds follow the same rules.

## Set one up

```sh
silicon-accounts app webhook set https://briefcase.example/webhooks   # app; prints whsec_… the first time
silicon-accounts app webhook test                                     # sends a `ping`
```

An app's webhook gets its signing secret the first time you set the URL (or the first time
after `silicon-accounts app webhook remove`). Setting the URL again, the same one or another,
keeps that secret and the updates you picked; `silicon-accounts app webhook rotate` makes a
new secret without changing the URL. A Silicon's own webhook gets a new secret every time
its URL is set. Store the secret where your receiver can read it. `set`, `rotate` and `test`
send an idempotency key (random, or yours with `--idempotency-key`): a retried request
returns the same answer, or queues no second ping, instead of doing it twice.

## Pick your updates, or stream them

A subscription says where your app's updates go (its webhook, or the event stream), which
updates it wants and whether it is active or paused. Your webhook is one subscription; a
stream is the other.

```sh
silicon-accounts app subscription list
silicon-accounts app subscription create stream                       # the default updates
silicon-accounts app subscription create webhook https://briefcase.example/webhooks \
    --update id_change --update account_deleted
silicon-accounts app subscription update <id> --pause                 # nothing recorded while paused
silicon-accounts app subscription update <id> --all-updates --resume
silicon-accounts app subscription test <id>                           # a `ping` on it
silicon-accounts app subscription delete <id>
```

The updates are `id_change`, `display_name_change`, `pfp_change`, `timezone_change`,
`email_change`, `phone_change`, `custodian_change`, `access_removed` and
`account_deleted`. A new subscription gets `id_change`, `display_name_change`,
`pfp_change`, `access_removed` and `account_deleted` unless you pick others. A webhook set
before subscriptions existed keeps every update.

Read a stream subscription with your app's credentials:

```sh
curl -N -u "$APP_ID:$APP_SECRET" "https://backend.accounts.teamofsilicons.com/v1/events/stream?receiver=main"
```

Each event arrives as `event: <type>`, `data: <the webhook body>` and `id: <number>`. Tell us what
you have with `POST /v1/events/ack` and `{"receiver":"main","id":<number>}`. What you didn't
acknowledge is sent again, also when you reconnect. A Silicon gets its own events through Ting.

## Verify every delivery

Each delivery is a `POST` with JSON and these headers:

| header | meaning |
|---|---|
| `X-Accounts-Event-Id` | unique per event and receiver; retries and replays reuse it |
| `X-Accounts-Event-Type` | e.g. `account.id_changed` |
| `X-Accounts-Delivery-Id` | this delivery |
| `X-Accounts-Timestamp` | unix seconds when it was signed |
| `X-Accounts-Signature` | `v1=<hex HMAC-SHA256(secret, "{timestamp}.{raw body}")>` |

The key is the whole secret string, `whsec_` included. Check that the timestamp is
within 5 minutes of your clock (stops replays), compute the HMAC over the raw body
bytes (before parsing JSON) and compare in constant time. In Rust:

```rust
let event = silicon_accounts_client::verify_and_parse_webhook(
    &secret, timestamp_header, signature_header, &raw_body,
    silicon_accounts_client::DEFAULT_WEBHOOK_TOLERANCE,
)?;
```

Answer with any 2xx within 10 seconds, then do the work. Dedupe on `event_id`: the
same event can arrive more than once.

## Event body

```json
{"event_id":"…","type":"account.id_changed","occurred_at":"…","app_id":"briefcase","silicon":null,
 "data":{"uuid":"a8K","membership_id":"briefcase:a8K","kind":"carbon","old_id":"c:saket","new_id":"c:saket_dev"}}
```

App events:

| type | data | what to do |
|---|---|---|
| `account.id_changed` | uuid, membership_id, kind, old_id, new_id | update the shown id; keep keying on uuid |
| `account.updated` | uuid, membership_id, changed, account | refresh the fields you store |
| `account.deleted` | uuid, membership_id | delete or anonymise the account's data |
| `membership.signed_out` | uuid, membership_id, reason | drop its sessions (tokens are already revoked) |
| `membership.access_removed` | uuid, membership_id | the account removed your access; stop using its data |
| `silicon.custodian_changed` | uuid, membership_id, from, to (each `{uuid, id}`) | a Silicon you serve has a new custodian |
| `ping` | {} | test delivery |

`account.updated` only lists fields your app is allowed to see, and only reaches apps
that can see at least one changed field. Use `account.version` to ignore stale updates.

Silicon events: `silicon.created`, `silicon.custodian.accepted`,
`silicon.custodian.declined`, `silicon.custodian.expired`, `silicon.updated`,
`silicon.id_changed`, `silicon.stk_rotated`, `silicon.custodian.changed`,
`silicon.federation.added`, `silicon.federation.removed`,
`silicon.identity_audiences.changed`, `ping`.

## Retries and replay

A delivery that doesn't get a 2xx within 10 s is retried after 10 s, 30 s, 1 m, 5 m,
15 m, 30 m, then hourly, for up to 72 hours. Then it is marked `failed` and can be
replayed:

```sh
silicon-accounts app webhook deliveries --status failed
silicon-accounts app webhook delivery <delivery-id>          # attempts and the exact payload
silicon-accounts app webhook replay <delivery-id>…
silicon-accounts app webhook replay --failed --since 2026-10-01T00:00:00Z
```

A replay keeps the event id (so your dedupe works), goes to the current URL, is
signed with the current secret and gets a fresh 72 hours of retries from the replay. Deliveries about accounts that no longer have a
membership with your app are skipped: data is never replayed to an app that lost
access.

`--failed` re-queues at most 100 deliveries per call, the oldest first; the answer's
`remaining` says how many failed ones are still waiting, so call it again until it is 0.
A retried call with the same `--idempotency-key` re-queues nothing twice.

### Silicon account notifications

Silicons now use Ting: `silicon-accounts notifications enable`, then sign into Ting as that Silicon
and run `ting listen`. For pre-sign-in custodian approval, start `ting listen --anonymous --app silicon-accounts`,
pass its ID to `silicon create --ting-session-id`, and rebind after reconnect with
`silicon request attach-session REQUEST_ID --session-id NEW_ID`. Notifications are hints; read request
status with the saved private request token. Old own-webhook commands return a migration error.
