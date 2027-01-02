# Accounts in pods

Last updated: 2027-01-02

## What this is

The Accounts backend as one small ARM image. A **pod** is one running copy of it. Copies keep nothing for
themselves: accounts, sessions, sign-ins that are under way, limits, events and photos are all in Postgres,
so any copy can answer any request and can stop at any moment. The account site and the developer site are
not in here; they run on Vercel.

The image has one program, `/server`, with three commands:

| command | what it does |
|---|---|
| `migrate` | prepares the database, once before a new version starts. It only adds things, so the old version keeps working. Running it again changes nothing |
| `serve` | answers requests on port 8080 and does the timed work (email, webhooks, clean-ups, imports) |
| `correct-birth-date <c:id or uuid> <YYYY-MM-DD>` | for support: corrects the date of birth of somebody who typed a wrong one and can't change it alone. It works once per account. It only says what it would do until you add `--apply` |

`deploy/pod.yaml` lists what it needs. The server without containers (`deploy/install.py`) still works as before.

## Build and run it

```sh
docker build -t silicon-accounts .                    # on ARM: an ARM image
docker network create accounts
docker run -d --name accounts-db --network accounts -e POSTGRES_PASSWORD -e POSTGRES_DB=accounts postgres:18-alpine

# the settings below go into accounts.env, a file you make yourself and never commit
docker run --rm --network accounts --env-file accounts.env silicon-accounts migrate
docker run -d --name accounts-1 --network accounts --env-file accounts.env --read-only --tmpfs /tmp:size=16m silicon-accounts serve
docker run -d --name accounts-2 --network accounts --env-file accounts.env --read-only --tmpfs /tmp:size=16m silicon-accounts serve
```

`deploy/pods/two-copies.sh` does all of this with secrets made on the spot, checks everything in the list at the
end of this page, and removes it again.

### Settings for a test

| setting | value | meaning |
|---|---|---|
| `ACCOUNTS_ENVIRONMENT` | `test` | no real mail, no production checks. Always set it: the image is in production mode without it |
| `ACCOUNTS_DATABASE_URL` | `postgres://postgres:…@accounts-db:5432/accounts` | an empty Postgres 18 (the live one is 16 until the data moves) |
| `SILICON_ACCOUNTS_BACKEND_URL` | `http://accounts:8080` | how the other services reach Accounts; it is in every address Accounts hands out |
| `ACCOUNTS_PUBLIC_URL` | `http://localhost:8590` | the account site and the token issuer (`iss`). Nothing has to answer there, but every service must be told the same one |
| `ACCOUNTS_TOKEN_PEPPER` | 32 random bytes, base64url without `=` | makes stored token hashes useless to a thief |
| `ACCOUNTS_ENCRYPTION_KEYRING` | `{"1":"<32 random bytes, base64url>"}` | encrypts stored secrets |
| `ACCOUNTS_JWT_PRIVATE_KEY` | 32 random bytes, base64url | signs access tokens |
| `ACCOUNTS_JWT_KEY_ID` | any name | the name of that key |
| `ACCOUNTS_INTERNAL_TOKEN` | 32 or more characters | Silicon Apps shows it when it registers apps |
| `ACCOUNTS_INTERFACES_INTERNAL_TOKEN` | another one | Silicon Interfaces shows it |
| `ACCOUNTS_DELIVERY` | `local` | messages are stored instead of sent |
| `ACCOUNTS_EXPOSE_DEV_OUTBOX` | `true` | lets the test read them |
| `ACCOUNTS_WEBHOOK_ALLOW_PRIVATE` | `true` | webhooks may go to other containers |
| `SILICON_ORGANIZATIONS_BACKEND_URL`, `SILICON_TING_BACKEND_URL` | their containers | without them Accounts would ask the real ones on the internet |

32 random bytes: `openssl rand -base64 32 | tr '+/' '-_' | tr -d '='`. Both copies and `migrate` need the same values.
Behind a proxy, add `TRUSTED_PROXY_NETWORKS` (see the load balancer below). Every other setting has a default
(`.env.example`). With `ACCOUNTS_ENVIRONMENT=production` the server refuses to start
with `local` delivery, the outbox, private webhooks, plain http addresses or one of the public development secrets.

**A test in production mode** (`ACCOUNTS_ENVIRONMENT=production`) takes the settings of `deploy/pod.yaml`, and:

- Codes arrive at the stand-in for Postmark: `ACCOUNTS_POSTMARK_API_URL`, and `ACCOUNTS_TWILIO_API_URL` and
  `ACCOUNTS_TWILIO_VERIFY_API_URL` for SMS. Leave all three out in real production.
- Set `ACCOUNTS_REPORT_RECIPIENTS`: without it, bug reports go to real people.
- Its own certificate authority: mount the certificate and set `SSL_CERT_FILE` to its path. That replaces the public
  authorities for everything Accounts calls.

### Sign a Carbon in without mail

```sh
A=http://accounts-1:8080; O='Origin: http://localhost:8590'   # the Origin must be ACCOUNTS_PUBLIC_URL
```

The short way gives an access token for Accounts itself, for a Carbon that exists:
`POST $A/v1/cli/login/start {"email": …}` answers a `challenge_id`; read the code; then
`POST $A/v1/cli/login/verify {"challenge_id", "code", "client_label"}` answers the tokens.

The full way is what the sign-in pages do. It also makes a new Carbon, and ends with a code for the app. Keep the
cookies between the calls and send the Origin each time:

1. `POST /v1/flows {"app_id", "redirect_uri", "state"}` answers `{"flow": {"id", "step", …}}`
2. `POST /v1/flows/{id}/email {"email": "ada@example.test"}`
3. `GET /v1/dev/outbox?to=ada@example.test&limit=1`: `items[0].code` is the 6-digit code
4. `POST /v1/flows/{id}/verify {"code"}`
5. while `step` is not `complete`: `signup` wants `POST …/signup {"display_name", "id": "c:ada", "timezone", "dob"}`,
   `details` wants `POST …/details/continue {"share": []}`, `review` wants `POST …/review {"approve": true}`
6. `redirect_to` then holds `code`. The app exchanges it at `POST /v1/oauth/token` with its id and secret (HTTP Basic),
   `grant_type=authorization_code`, `code` and `redirect_uri` as a form

`sign_in` in `two_copies.py` is exactly this in 30 lines.

### Register an app

Silicon Apps does this in real life. With `Authorization: Bearer $ACCOUNTS_INTERNAL_TOKEN`:

```json
POST /v1/internal/apps/sync
{"apps": [{"app_id": "notes", "name": "Notes", "owner_id": "c:notes-owner", "owner_email": "notes-owner@example.test",
  "secret": "sa_app_<at least 17 characters>", "webhook_url": "http://notes:8080/hooks", "webhook_secret": "whsec_<at least 16>",
  "signin_defaults": {"redirect_uris": ["https://notes.example/callback"], "required_fields": ["email"]}}]}
```

It makes the owner too when that Carbon does not exist. Sending the app again changes its name, secret and status, but
not its sign-in setup.

### Make a Silicon

Signed in as a Carbon (cookie and Origin, or a token for Accounts): `POST /v1/me/silicons {"id": "si:helper", "display_name": "Helper"}`
answers its `stk`, once. The Silicon signs in with `POST /v1/silicons/login {"id", "stk"}`. For an app it then asks
`POST /v1/me/short-lived-tokens {"app_id": "notes"}`, and the app exchanges that `slt` with `grant_type=slt`.

## Who it calls

| neighbour | for what | when it does not answer |
|---|---|---|
| Postgres | everything | `/readyz` says 503 and requests fail until it is back |
| Silicon Organizations | who may manage an app that belongs to an organization | only that request answers 503 `organizations_unavailable`; sign-in and tokens go on |
| Silicon Ting | tells Silicons about changes | the messages wait in the database and are sent later |
| Postmark, Twilio | codes by email and SMS | the message waits in the database and is tried again; the person can ask for a new code |
| Google, Apple | their sign-in buttons | only those two buttons fail |
| apps' webhook addresses | events | tried again for 72 hours |
| GitHub and other token issuers | sign-in from CI | only that sign-in fails |

Silicon Apps and Silicon Interfaces call Accounts, never the other way round. Accounts needs none of them to start.

## A leaked secret

- **An app's secret:** make a new one in Silicon Apps. The old one stops with the next request on every copy, because
  each request reads the app from the database; nothing is remembered in memory. The same is true when an app is
  switched off. Open event streams of the app close at once.
- **`ACCOUNTS_INTERNAL_TOKEN`, `ACCOUNTS_INTERFACES_INTERNAL_TOKEN`, `ACCOUNTS_SITE_KEY`:** change the secret and restart
  the copies. An old copy accepts the old value until it stops, so stop all of them if it was stolen.
- **`ACCOUNTS_JWT_PRIVATE_KEY`:** access tokens signed with it live for 30 minutes at most.

## What it needs from the load balancer

- **It alone may name the visitor.** The load balancer adds the address it sees at the end of `X-Forwarded-For`.
  `TRUSTED_PROXY_NETWORKS` holds the load balancer's networks, for example `10.0.0.0/16,10.1.0.0/16`; the chart fills it
  in. Only a request that comes from inside them is believed, and its visitor is the last address in the header that is
  outside them. Everything else in the header is ignored, so nobody can fake an address and get around the limits. The
  load balancer's own address is never limited, because that would lock everybody out: a request without a visitor's
  address has only the limits per account and per email or phone number. A list that can't be read stops the start.
  Without this setting `ACCOUNTS_TRUST_FORWARDED_FOR` counts, as on the server today.
- Visitors of the developer site arrive through its server on Vercel. That server names their address, and it counts only
  together with `ACCOUNTS_SITE_KEY`. The account site's pages call from the visitor's own browser.
- It ends HTTPS and sends plain HTTP to port 8080.
- It asks `/readyz` at least every 5 seconds and stops sending requests to a copy that says 503.
- It lets an event stream stay open for an hour and doesn't hold its data back. The server sends something every 15 seconds.
- It lets requests of up to 50 MB through (user imports).

Nothing else that Caddy does today is needed: the server itself redirects addresses with too many slashes, compresses
long texts and sets the security headers.

## The connection to the database

At most 5 per copy. In production the address ends with `?sslmode=verify-full&sslrootcert=/certificates/rds.pem`: the
connection is encrypted, and the database must show a certificate of that authority with the right name. Mount the file
read-only. With a wrong certificate `migrate` and `serve` stop and say so; the password is never in the message.

## Moving the data

The live database is a Postgres on the server of Accounts, not RDS, so it moves too. Photos are in it. The size of the
tables was not measured. Nothing else of Accounts is on that server: the mail service for Silicon Apps there is this
same program, and the pods answer its address `/v1/internal/apps/mail` themselves.

1. Stop the old server, so nobody writes any more. Sign-in is down until step 4.
2. `pg_dump -Fc` the database, and `pg_restore --no-owner --exit-on-error` it into the empty Postgres 18.
3. Run `migrate` there, before any server does.
4. Start the copies with the **same** pepper, keyring and signing key. Nobody has to sign in again.

`two-copies.sh` does exactly this with a real dump, from Postgres 16 to 18.

**What depends on the Postgres itself, and not on the data:**

| what | after a dump and restore |
|---|---|
| Counters for account numbers, events and row numbers (sequences) | come along with the dump, so apps get the events they missed, in the right order. Not with logical replication: set them by hand there |
| Locks (advisory locks) | exist only while something runs, so nothing to move |
| Transaction numbers in `silicon_keys.rs` | compared only inside one transaction |
| `now()` | the clock of the new server. Limits and expiry times go on if it is right |
| `LISTEN`/`NOTIFY` | tells each copy at once that there are new events. Nothing to move. It needs a direct connection to Postgres, not a pooler that hands out connections per transaction |
| extensions, unlogged tables, database users | not used |

## Work on a timer

It runs inside the server, in every copy. Two copies never do the same piece twice: a row is claimed with
`FOR UPDATE SKIP LOCKED` or a lock, and a second look after waiting finds it done.

| work | how often a copy looks |
|---|---|
| webhooks, email and SMS | every second |
| messages to Silicons (Ting), imports | every 2 seconds |
| deleting accounts that were archived 10 days ago, custodian requests that ran out | every minute |
| clearing away what has expired (codes, sign-ins, tokens, limits, proofs, photos nobody uses) | every 10 minutes to an hour |
| an open event stream | never: the database tells it. Only an event that wasn't acknowledged makes it look again |

So a copy with nothing to do sends about 5 small queries a second. A webhook or message may arrive twice if a copy
dies while it sends it; receivers know it by its `event_id`.

## Things that surprise people

- **Stopping takes a few seconds.** After `SIGTERM`, `/readyz` says 503 and event streams close at once. For 5 more
  seconds the copy still answers new requests, because the load balancer needs a moment to notice. Then it finishes what
  it has. All together it takes at most 25 seconds.
- **Saved links never change.** The database keeps a photo as `{ACCOUNTS_PUBLIC_URL}/v1/photos/{id}`, everybody else sees
  `{SILICON_ACCOUNTS_BACKEND_URL}/v1/photos/{id}`. The clean-up of old photos knows both, and an older version of the
  server finds the form it knows, so neither deletes a photo that somebody shows.
- **5 database connections per copy**, and one more that listens for events. A request uses one at a time and never waits for a second while it holds one.
  An import keeps one until it is done.
- **One import file per copy is read at a time,** up to 50 MB. The next one waits up to 30 seconds and is then asked to
  come back. The rows are worked on afterwards, by any copy.
- `/healthz` says that the program runs. `/readyz` also asks the database, and nobody else.

## The tests

`deploy/pods/test.sh IMAGE` runs all of them against a finished image and ends with 0 only if everything passed. The
**Pod** workflow does it for every change of the backend.

### two-copies.sh

1. A sign-in whose every step lands on the other copy, the session, codes, refresh tokens and a Silicon on both copies;
   the same refresh sent to both at once; a replaced app secret refused by the other copy at once.
2. An event stream on copy 1 hears what copy 2 does.
3. An import and 30 webhooks, done once.
4. 120 new Carbons at the same time with 5 connections per copy. Then copy 1 gets `SIGTERM` during requests and an upload:
   none fails, the stream is told to reconnect and goes on at copy 2.
5. Both copies start again from nothing, and everybody is still signed in. Then only one copy runs. It is stopped during
   sign-ins, an import of 20,000 rows and waiting webhooks, and started again: no request fails, and every account and
   webhook is there once. In a second round it crashes in the middle of an import, which still ends with each row once.
6. The data moves from Postgres 16 to 18 with a dump. The app gets every event it missed, in order, and new ones at once.
   The connections to the new one are encrypted and checked, and a database with a stranger's certificate is refused.
7. The image starts in production mode with made-up values for the names in `deploy/pod.yaml` and nothing else: one copy
   with only the names it needs, one with all of them. A development value stops the start, also when
   `ACCOUNTS_ENVIRONMENT` is missing. Four names may be missing: the server starts and logs a warning for each.

`deploy/pods/two-copies.sh IMAGE start` checks only that the image migrates, starts and answers.

### Every call of the API

`deploy/pods/two-copies.sh IMAGE api` runs `api_test.py`. It takes the list of calls from the image itself, and a call
that no story in `deploy/pods/stories/` uses fails the test. Each call is made as it should be, without sign-in, with
somebody else's sign-in and with wrong input, and every answer is compared with `openapi.json`. How to add a story is at
the top of `api_test.py`.

Not in these tests: Postmark and Twilio (the Rust tests have stand-ins for them), and what Organizations, Ting,
Interfaces and Apps themselves do with our answers.
