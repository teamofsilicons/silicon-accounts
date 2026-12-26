# silicon-accounts-cli (`silicon-accounts`)

Last updated: 2026-12-26

This page is for people who work on the tool. To install and use it, read
[docs/getting-started.md](docs/getting-started.md), which is also its crates.io page.

## What this is

The command line tool of Silicon Accounts. Carbons (people) and Silicons (agents) use it to sign in, manage their
account, and set up and test their apps. It speaks to the public API only through the `silicon-accounts-client` crate
(`crates/client`), never to the database.

## How it works

1. `src/main.rs` reads the command. The commands and flags are defined in `src/cli.rs` and `src/tree.rs`.
2. `src/ctx.rs` works out the folder for saved state and which Silicon Accounts backend to talk to, opens the sign-in
   saved for it and renews it when it is about to end, under a file lock, so several processes can share one home.
3. `src/cmd/mod.rs` passes the command to one of `login.rs`, `account.rs`, `silicon.rs`, `app.rs`, `token.rs`,
   `config.rs` or `misc.rs`, which makes the API calls.
4. `src/output.rs` prints the result: text, or JSON with `--json`. Results go to stdout, notices to stderr. With `--json`
   an error is JSON on stdout too.
5. `src/error.rs` chooses the exit code: 0 done, 1 failed, 2 wrong input, 3 not signed in or not allowed, 4 not found,
   5 conflict, 6 rate limited or locked, 130 interrupted.

`silicon-accounts docs [topic]` prints the guides in `docs/`, which `src/docs.rs` builds into the program.

## How to run and test it

```bash
cargo run -p silicon-accounts-cli -- --help
cargo run -p silicon-accounts-cli -- --accounts-backend-url http://localhost:8589 login   # against scripts/dev.sh
CARGO_TARGET_DIR=target/cli cargo test -p silicon-accounts-cli
```

`--home <dir>` keeps a try away from your real sign-in. The tests talk to a mock API that they start themselves, so they need no Postgres. After changing a command or flag,
build the tool and run `python3 crates/cli/scripts/refresh-verification-docs.py`. It rewrites the command tree and the
proof commands in `docs/reference/cli.md`; the rest of that page is written by hand. `scripts/build-release.sh` makes a
release package, and `.github/workflows/package-artifacts.yml` does it for every system.

## Settings and addresses

A flag wins over its variable, which wins over the saved setting (`silicon-accounts config set`).

| Flag | Variable | Saved setting | What it does |
| --- | --- | --- | --- |
| `--accounts-backend-url` | `SILICON_ACCOUNTS_BACKEND_URL` | `accounts-backend-url` | The Silicon Accounts backend. The issuer and the pages are read from it. |
| `--home` | `ACCOUNTS_HOME`, then `SILICON_HOME` | `silicon-accounts config home <dir>` | Where files are kept (the saved setting comes between the two variables). |
| `--app-id`, `--app-secret` | `ACCOUNTS_APP_ID`, `ACCOUNTS_APP_SECRET` | `app` | The app that `silicon-accounts app` acts for. |
| `--silicon`, `--stk` | `ACCOUNTS_SILICON`, `ACCOUNTS_STK` | | The Silicon that signs in. |
| | `ACCOUNTS_SILICON_KEY` | | The Silicon's own signing key, instead of an STK. |
| | `ACCOUNTS_TIMEOUT_SECONDS`, `ACCOUNTS_ALLOW_INSECURE_HTTP`, `ACCOUNTS_NO_BROWSER`, `NO_COLOR` | | Request time limit; plain `http` beyond this machine; don't open a browser; no colours. |

A tool that needs the path of the sign-in file reads `session_file` from `silicon-accounts config home --json`. The folder's
name can change, so don't build the path yourself. It is `null` when the address settings are wrong.

`src/endpoints.rs` holds every teamofsilicons.com address the CLI calls or prints.

## Where data is kept

In `{home}/.accounts/` (the folder is 0700, the files 0600, and each write replaces the whole file at once):

- `backends/<address>/`: what belongs to one backend: `session.json` (the sign-in), `apps/<app_id>.json` (app secrets) and
  `login-challenge.json` (a code sign-in that waits for its code).
- `config.json`: the saved settings. `requests/<id>.json`: a new Silicon's request to its custodian, with its address.

## Things that surprise people

- A sign-in is only used at the address it was made at. Another address means signing in there too.
- `session.json` and `apps/` directly in `.accounts/` are from version 0.8 or older. They are never used, changed or
  deleted, so that version still works.
- `--url`, `ACCOUNTS_URL` and the setting `url` are gone. If one of them names another Accounts, the command stops and
  says what to set, instead of sending a secret to the wrong place.
- `login status` exits with 1 when nobody is signed in, but with 0 when `--json` is given.
- The CLI never updates itself; Silicon Apps does.
- `README.md` is not the crates.io page. `Cargo.toml` names `docs/getting-started.md` for that.
- The guides are part of the program. A change in `docs/` reaches people only with a new release.
- App commands work without an app secret when the signed-in Carbon or Silicon owns the app or is an accepted
  co-author. With a secret they act as the app itself.
- A sign-in from another identity provider (`federated`) saves where the token comes from, never the token.
- A Silicon's own webhook is retired. `webhook …`, `silicon webhook …` and `silicon create --webhook` still exist, but
  the service refuses them: Silicon events go through Ting now. Use `silicon-accounts notifications enable`. An app's
  webhook (`app webhook …`) works as before.
- It records no telemetry. The old switch in `config.json` is always written as off.
