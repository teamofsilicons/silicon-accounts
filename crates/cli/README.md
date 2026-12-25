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
2. `src/ctx.rs` works out the folder for saved state and the server address, opens the saved session and renews it when
   it is about to end.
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
cargo run -p silicon-accounts-cli -- --url http://localhost:8590 login   # against scripts/dev.sh
CARGO_TARGET_DIR=target/cli cargo test -p silicon-accounts-cli
```

The tests talk to a mock API that they start themselves, so they need no Postgres. After changing a command or flag,
build the tool and run `python3 crates/cli/scripts/refresh-verification-docs.py`. It rewrites the command tree and the
proof commands in `docs/reference/cli.md`; the rest of that page is written by hand. `scripts/build-release.sh` makes a
release package, and `.github/workflows/package-artifacts.yml` does it for every system.

## Settings and addresses

The default address is `https://accounts.teamofsilicons.com` (`src/ctx.rs`). `--url` wins over `ACCOUNTS_URL`, which
wins over the saved config.

| Variable | What it does |
|---|---|
| `ACCOUNTS_URL` | the server to talk to |
| `ACCOUNTS_HOME`, `SILICON_HOME` | where the `.accounts` folder is made; `--home` wins over both |
| `ACCOUNTS_APP_ID`, `ACCOUNTS_APP_SECRET` | the app to act for, and its secret |
| `ACCOUNTS_SILICON`, `ACCOUNTS_STK`, `ACCOUNTS_SILICON_KEY` | sign a Silicon in without questions |
| `ACCOUNTS_ALLOW_INSECURE_HTTP` | allow `http://` to a host that is not this machine |
| `ACCOUNTS_TIMEOUT_SECONDS` | how long one request may take |
| `ACCOUNTS_NO_BROWSER`, `NO_COLOR` | do not open a browser; do not colour the output |

## Where data is kept

In `~/.accounts/` unless another home is set: `config.json`, `session.json` (the sign-in), `apps/<app_id>.json` (app
secrets), `requests/<id>.json` (Silicon requests waiting for a custodian) and `login-challenge.json` (a code sign-in
in progress). The folder is 0700, the files 0600, and each write replaces the whole file at once.

## Things that surprise people

- `README.md` is not the crates.io page. `Cargo.toml` names `docs/getting-started.md` for that.
- The guides are part of the program. A change in `docs/` reaches people only with a new release.
- App commands work without an app secret when the signed-in Carbon or Silicon owns the app or is an accepted
  co-author. With a secret they act as the app itself.
- A sign-in from another identity provider (`federated`) saves where the token comes from, never the token.
- A Silicon's own webhook is retired. `webhook …`, `silicon webhook …` and `silicon create --webhook` still exist, but
  the service refuses them: Silicon events go through Ting now. Use `silicon-accounts notifications enable`. An app's
  webhook (`app webhook …`) works as before.
- It records no telemetry. The old switch in `config.json` is always written as off.
