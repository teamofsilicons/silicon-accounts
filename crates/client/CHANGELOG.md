# Changelog

## 0.9.1

- Clears RUSTSEC-2026-0620 and RUSTSEC-2026-0387: `ed25519-dalek` 3 and `jsonwebtoken` 12. Tokens, sessions and saved
  Silicon keys work as before.
- Needs `serde_json` 1.0.157, `url` 2.5.9 and `tokio` 1.53.3 or newer, for their own security fixes.
- New: `AccountsClient::device_authorize_with_info`, and `device_os` and `device_timezone` on `DeviceRequest`, so the
  person approving a terminal sign-in sees what is asking.

Coming from an older version? See [UPGRADING.md](UPGRADING.md).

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
