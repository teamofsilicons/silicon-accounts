# silicon-accounts-oauth (`accounts_oauth`)

Last updated: 2026-12-29

## What this is

The OAuth 2.0 and OpenID Connect side of Silicon Accounts. A person or a Silicon signs in through the `auth` or
`silicons` crate. This crate turns the result into tokens, renews them, checks them and ends them. Apps call it, and so
do the `silicon-accounts` command line tool, the developer site and any standard OAuth library.

## How it works

| Address | What it does |
|---|---|
| `POST /v1/oauth/token` | gives tokens for a code, a refresh token, a short-lived token (SLT), a device code, a Silicon's key-signed assertion or a trusted outside token |
| `POST /v1/oauth/revoke` | ends the sign-in behind a token |
| `POST /v1/oauth/introspect` | tells an app if one of its tokens is live right now. Apps remember the answer and follow the `sign_outs` feed of `GET /v1/events/stream`, which is in [crates/server](../server/README.md) |
| `GET` or `POST /v1/userinfo` | the account, as the token's app may see it |
| `POST /v1/device/authorize` | starts a sign-in on another device, for the command line tool and for apps that turned this on |
| `/.well-known/openid-configuration`, `/.well-known/oauth-authorization-server` | what the server supports |
| `/.well-known/jwks.json`, `/.well-known/spiffe-bundle.json` | the public keys for checking tokens |
| `/v1/internal/cells/*` | only for the `silicon-cells` service: linking a Cell to an app |

A token request, from start to end:

1. `src/token.rs` reads the form (`src/params.rs`) and picks the grant.
2. `src/credentials.rs` checks who the app is: its secret, or a public client that needs none.
3. The file in `src/grants/` for that grant locks the row of the code or token, checks it and issues the new tokens in
   the same transaction. When two requests use one code, only one wins.
4. `src/respond.rs` answers. Errors have the standard OAuth form, not the API's own form.

Tokens are created and stored by `crates/core/src/repo/tokens.rs`. All routes are in
[crates/server/openapi.json](../server/openapi.json).

## How to run and test it

It runs inside `accounts-api`; `scripts/dev.sh` starts everything. Tests:

```bash
scripts/dev-db.sh
CARGO_TARGET_DIR=target/oauth cargo test -p silicon-accounts-oauth
```

## Settings and addresses

Read in `crates/core/src/config.rs`:

- `ACCOUNTS_PUBLIC_URL`: the issuer written in every token, and the base of the authorize page's address in the discovery documents.
- `SILICON_ACCOUNTS_BACKEND_URL`: the base of every other address in the discovery documents.
- `ACCOUNTS_ACCESS_TOKEN_TTL_SECONDS`: how long an access token lives. Production allows only 1800.
- `ACCOUNTS_JWT_PRIVATE_KEY`, `ACCOUNTS_JWT_KEY_ID`: the key that signs access and ID tokens.

Fixed in code: a sign-in lasts at most 900 days, codes and SLTs 2 minutes, device codes 10 minutes. Device sign-ins are
limited to 60 per 10 minutes for each IP address and 600 for each app.

## Where data is kept

In Postgres: `authorization_codes`, `short_lived_tokens`, `device_authorizations`, `token_families` (one per sign-in),
`refresh_tokens`, `grant_exchange_recoveries`, `refresh_recoveries`, `cells_app_links` and `cells_token_families`. Codes
and tokens are stored as hashes. `src/sweep.rs` deletes used-up codes and tokens 7 days after they end; sign-ins stay as
history.

## Things that surprise people

- A refresh token works once. Using an old one again ends the whole sign-in and the app hears `membership.signed_out`.
  An app that may lose the answer should send an `Idempotency-Key`: the same request then gets the same answer for 24
  hours, as long as the new token is unused.
- Using a code twice also ends the sign-in that the first use started.
- Three kinds of client need no secret: the command line tool (`silicon-accounts`), the developer site (`developer`,
  with PKCE) and apps that turned on `device_flow` or `public_client`.
- `/v1/userinfo` and introspection stop accepting an access token the second it ends. There is no grace time.
- Removing an app's access, changing a Silicon's STK or deleting an account ends its sign-ins at once. The grants lock
  the same rows, so no token slips through in between.
