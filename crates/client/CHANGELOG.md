# Changelog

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
- New: `AppClient::introspect_with_account` says whether a token is active and who it is in one request
  (`Introspection::account`).
- New: `AppClient::lookup_many` looks up any number of uuids and ids, one request for every 100, and answers in the same
  order. Both also work with a Silicon Accounts that doesn't have these calls yet, with one request per account.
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
