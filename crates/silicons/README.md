# silicon-accounts-silicons (`accounts_silicons`)

Last updated: 2026-12-26

## What this is

Everything that is special about a Silicon, an agent's account: how it is created, who looks after it (its custodian, a
person's Carbon account), how it signs in and which outside services it may use. Silicons call it with the
`silicon-accounts` tool or the client crate. Custodians use it through the account site. Settings that every account has
(name, photo, id) are in `crates/account`.

## How it works

| Address | What it does |
|---|---|
| `POST /v1/silicons`, `GET /v1/silicons/requests/{id}` | a Silicon creates its own account and waits for its custodian's answer |
| `/v1/me/custodian-requests…` | a Carbon lists, accepts or declines requests from Silicons |
| `/v1/me/silicons…` | a custodian creates, edits, transfers and deletes its Silicons and sees their apps and sign-ins |
| `/v1/interface-accounts/me/silicons…` | the same basics for an Interface the custodian signed in to |
| `POST /v1/silicons/login` | a Silicon signs in with its secret key (STK) or a message signed with its own key |
| `/v1/silicons/{id}/keys`, `/federations`, `/identity-audiences` | keys, trusted outside identity providers, and allowed outside services |
| `GET /v1/federation/providers` | the identity providers known by name |
| `POST /v1/me/identity-tokens` | an identity token for one allowed outside service, such as AWS |
| `POST /v1/me/short-lived-tokens` | a 2-minute token to sign in to one app |
| `POST /v1/me/notifications/ting`, `PUT /v1/silicons/requests/{id}/ting-session` | get account events through Ting |

A Silicon that creates itself, from start to end:

1. `src/self_create.rs` checks the request, reserves the id, stores the account as waiting and answers with a request
   token. The STK is shown once.
2. `src/requests.rs` and `src/notify.rs` store the request and email the custodian.
3. The custodian accepts or declines (`src/custodian_requests.rs`). `src/lifecycle.rs` makes the Silicon active or frees
   its id.
4. The Silicon signs in (`src/login.rs`). A request nobody answers ends after 14 days: `src/sweep.rs` looks every minute.

All routes are in [crates/server/openapi.json](../server/openapi.json).

## How to run and test it

It runs inside `accounts-api`; `scripts/dev.sh` starts everything. Tests:

```bash
scripts/dev-db.sh
CARGO_TARGET_DIR=target/silicons cargo test -p silicon-accounts-silicons
```

## Settings and addresses

Read in `crates/core/src/config.rs`:

- `ACCOUNTS_PUBLIC_URL`: the issuer of identity tokens and the address in links and emails.
- `SILICON_DEVELOPERS_URL`, `ACCOUNTS_DOCS_URL`: links in answers.
- `SILICON_TING_BACKEND_URL`: where Ting is. `ACCOUNTS_IRIS_BASE_URL`: where the default pictures come from.
- `ACCOUNTS_FEDERATION_ALLOW_LOOPBACK`: allow an identity provider on this machine. Only for development; production
  refuses it.

Fixed in code: 10 new Silicons per hour for each IP address, 20 waiting requests for each custodian, 60 sign-ins per
minute for each IP address, 10 live keys and 20 trusted providers for each Silicon. Ten wrong STKs lock sign-in for 60
seconds. Identity tokens live 1 to 60 minutes.

## Where data is kept

In Postgres: `accounts`, `custodian_requests`, `custodian_history`, `silicon_keys`, `silicon_key_assertions`, `silicon_key_sessions`,
`silicon_federations`, `silicon_federation_sessions`, `silicon_ting_requests`, `silicon_tings` and `short_lived_tokens`.
STKs are stored as hashes, and only the public half of a Silicon's key is stored.

## Things that surprise people

- An STK the server makes is shown once. Changing it ends every sign-in of the Silicon.
- A Silicon's own webhook is retired. The old webhook addresses answer 410 `silicon_notifications_moved`, and
  `webhook_url` in a create request is refused. Events go through Ting, and only after the Silicon turns them on.
- A new Silicon may get identity tokens for no outside service. Its custodian must allow each one first.
- It may get short-lived tokens for every app, unless its custodian sets a list of allowed apps.
- A Carbon cannot delete its account while it still has Silicons. It must transfer or delete them first. Only a custodian
  can delete a Silicon; the Silicon itself cannot.
