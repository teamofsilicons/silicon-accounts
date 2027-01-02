# Changelog

## 0.12.0

Nothing you use today changes.

- New: `dob_given` beside `dob`, in `AccountForApp`, `Me`, `AppUser` and `InterfaceAccount`. Until now
  nobody was asked for a date of birth, and many dates are made up: 18 years before the account was made. Count an age
  only from a `dob` with `dob_given: Some(true)`.
- New: `SigninConfig::min_age`, how old a Carbon has to be to sign in to your app (1 to 21). It needs `dob` in
  `required_fields`. Who signed in before you set it stays signed in, so check those yourself.

Coming from an older version? See [UPGRADING.md](UPGRADING.md).

## 0.11.0

Nothing you use today changes.

- New: `TokenChecker`, for apps that call `introspect` on every request. It remembers an answer for 3 minutes and
  hears of sign-outs from Silicon Accounts, normally within a second and at most 3 minutes later. `check_live` always
  asks: use it before something that can't be undone.
- New: `EventReceiver`, which receives the events Silicon Accounts pushes and acknowledges each one after your code
  handled it. What isn't acknowledged comes again.
- New: `Error::Unavailable`, when it is unknown whether a token is live. Answer 503 to it, not 401.
- New: `Introspection::fid`, the sign-in a token belongs to, and a `Default` for `Introspection`.
- `introspect` tries again by itself after a broken connection or a 502, 503 or 504, because it changes nothing.
- Only if you read `GET /v1/events/stream` yourself: it needs `?receiver=<a name>` now, and you acknowledge with
  `POST /v1/events/ack` instead of sending `Last-Event-ID`.

Coming from an older version? See [UPGRADING.md](UPGRADING.md).

## 0.10.0

Do not release an app with this version before `https://backend.accounts.teamofsilicons.com` answers.

- The client calls the Silicon Accounts backend: `DEFAULT_BASE_URL` is `https://backend.accounts.teamofsilicons.com`.
  The issuer in tokens stays `https://accounts.teamofsilicons.com`.
- One address is enough. The issuer and the sign-in pages are read from the backend's
  `/.well-known/openid-configuration`, checked (https only) and kept. New: `AccountsClient::issuer`.
- Changed: `AccountsClient::authorize_url` and `InterfaceClient::authorize_url` are async and return `Result<Url>`.
- Changed: checking an access token always checks its issuer. `AccountsClient::jwks` brings it along
  (`Jwks::issuer`); `Jwks::new` takes it as its first argument.
- Changed: `Config::from_env` reads `SILICON_ACCOUNTS_BACKEND_URL`. `ACCOUNTS_URL` is no longer used.
- `Meta` has `backend_url`. `silicon_login_with_key` makes one request less.

Coming from an older version? See [UPGRADING.md](UPGRADING.md).

## 0.9.1

- Clears RUSTSEC-2026-0620 and RUSTSEC-2026-0387: `ed25519-dalek` 3 and `jsonwebtoken` 12. Tokens, sessions and saved
  Silicon keys work as before.
- Needs `serde_json` 1.0.157, `url` 2.5.9 and `tokio` 1.53.3 or newer, for their own security fixes.
- New: `AccountsClient::device_authorize_with_info`, and `device_os` and `device_timezone` on `DeviceRequest`, so the
  person approving a terminal sign-in sees what is asking.

## 0.7.0

Adds the official Silicon Cells delegation APIs: current author and app checks,
link/unlink, sign-in exchange, session introspection and revocation, and the
generation-fenced custom-domain callback update. The callback API preserves the
permanent callback and webhook addresses and uses a stable idempotency key.

These methods require the matching Accounts server Cells bridge. Ordinary apps
cannot call the internal bridge. Existing public sign-in, verification, webhook
verification and anonymous bug-report APIs remain available.

Release preparation must run the client route tests, verify the packaged crate,
and test Cells against the exact archive checksum. Publishing this package and
deploying the matching Accounts server are separate operator actions.
