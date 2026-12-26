# Accounts in pods

Last updated: 2026-12-26

## What this is

The Accounts backend as one small ARM image. A **pod** is one running copy of it. Copies keep nothing for
themselves: accounts, sessions, sign-ins that are under way, limits, events and photos are all in Postgres,
so any copy can answer any request and can stop at any moment. The account site and the developer site are
not in here; they run on Vercel.

The image has one program, `/server`, with two commands:

| command | what it does |
|---|---|
| `migrate` | prepares the database, once before a new version starts. It only adds things, so the old version keeps working. Running it again changes nothing |
| `serve` | answers requests on port 8080 and does the timed work (email, webhooks, clean-ups, imports) |

`deploy/pod.yaml` lists what it needs. The server without containers (`deploy/install.py`) still works as before.

## Build and run it

```sh
docker build -t silicon-accounts .                    # on ARM: an ARM image
docker network create accounts
docker run -d --name accounts-db --network accounts -e POSTGRES_PASSWORD -e POSTGRES_DB=accounts postgres:16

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
| `ACCOUNTS_ENVIRONMENT` | `test` | no real mail, no production checks |
| `ACCOUNTS_DATABASE_URL` | `postgres://postgres:…@accounts-db:5432/accounts` | an empty Postgres 16 |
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
Every other setting has a default (`.env.example`). With `ACCOUNTS_ENVIRONMENT=production` the server refuses to start
with `local` delivery, the outbox, private webhooks, plain http addresses or one of the public development secrets.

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
  switched off. Open event streams of the app close within 30 seconds.
- **`ACCOUNTS_INTERNAL_TOKEN`, `ACCOUNTS_INTERFACES_INTERNAL_TOKEN`, `ACCOUNTS_SITE_KEY`:** change the secret and restart
  the copies. An old copy accepts the old value until it stops, so stop all of them if it was stolen.
- **`ACCOUNTS_JWT_PRIVATE_KEY`:** access tokens signed with it live for 30 minutes at most.

## What it needs from the load balancer

- **One proxy, and only it.** The server takes the visitor's address from the last entry of `X-Forwarded-For`. The load
  balancer must add the address it sees at the end of that header, there may be no second proxy behind it, and nothing
  else may reach the pods. Otherwise anybody could write an address there and get around the limits. Visitors of the
  account site arrive through Vercel; their address counts only together with `ACCOUNTS_SITE_KEY`.
- It ends HTTPS and sends plain HTTP to port 8080.
- It asks `/readyz` at least every 5 seconds and stops sending requests to a copy that says 503.
- It lets an event stream stay open for an hour and doesn't hold its data back. The server sends something every 15 seconds.
- It lets requests of up to 50 MB through (user imports).

## Things that surprise people

- **Stopping takes a few seconds.** After `SIGTERM`, `/readyz` says 503 and event streams close at once. For 5 more
  seconds the copy still answers new requests, because the load balancer needs a moment to notice. Then it finishes what
  it has. All together it takes at most 25 seconds.
- **Saved links never change.** The database keeps a photo as `{ACCOUNTS_PUBLIC_URL}/v1/photos/{id}`, everybody else sees
  `{SILICON_ACCOUNTS_BACKEND_URL}/v1/photos/{id}`. The clean-up of old photos knows both, and an older version of the
  server finds the form it knows, so neither deletes a photo that somebody shows.
- **5 database connections per copy.** A request uses one at a time and never waits for a second while it holds one.
  An import keeps one until it is done.
- **One import file per copy is read at a time,** up to 50 MB. The next one waits up to 30 seconds and is then asked to
  come back. The rows are worked on afterwards, by any copy.
- `/healthz` says that the program runs. `/readyz` also asks the database, and nobody else.

## What two-copies.sh checks

1. A sign-in whose every step lands on the other copy, the session, codes, refresh tokens and a Silicon on both copies;
   the same refresh sent to both at once; a replaced app secret refused by the other copy at once.
2. An event stream on copy 1 hears what copy 2 does.
3. An import and 30 webhooks, done once.
4. 120 new Carbons at the same time with 5 connections per copy. Then copy 1 gets `SIGTERM` during requests and an upload:
   none fails, the stream is told to reconnect and goes on at copy 2.
5. Both copies start again from nothing, and everybody is still signed in.

Not in it: Google, Apple, Postmark and Twilio (the Rust tests have stand-ins for them), and the calls between Accounts and
Organizations or Ting.
