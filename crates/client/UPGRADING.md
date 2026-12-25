# Moving to silicon-accounts-client 0.9.1

0.9.1 clears RUSTSEC-2026-0620 (`curve25519-dalek`) and RUSTSEC-2026-0387 (`crypto-bigint`), which every earlier version
brings into your app. Nobody has to sign in again: tokens, sessions and saved Silicon keys work as before.

## Every app

1. Set the version in every `Cargo.toml` that names it. `cargo update` alone does not cross from 0.8 to 0.9.

   ```toml
   silicon-accounts-client = "0.9.1"
   ```

2. Run `cargo update -p silicon-accounts-client`.
3. Check that the old packages are gone. Both commands should answer that nothing matches:

   ```sh
   cargo tree -i curve25519-dalek@4
   cargo tree -i crypto-bigint@0.5
   ```

   If one is still there, the output names what brings it in. Often that is your own `ed25519-dalek = "2"`,
   `jsonwebtoken = "11"` or `p256 = "0.13"`, also under `[dev-dependencies]`: move them to `3`, `12` and `0.14`.
4. Remove your exceptions for those two warnings from `deny.toml` or `.cargo/audit.toml`.

## What to change, by the version you are on

| From | Change |
| --- | --- |
| 0.9.0 | Nothing. |
| 0.8.0 | Nothing. |
| 0.6.0, 0.7.0 | [Tokens need `fid` and `mid`](#tokens-need-fid-and-mid-since-080), [redirects](#redirects-are-not-followed-since-080), [`SiliconSelfCreate`](#siliconselfcreate-has-a-new-field-since-080) |
| 0.3.0, 0.4.0, 0.5.0 | The three above, and [telemetry calls](#telemetry-calls-do-nothing-since-060) |

Nothing else was removed or renamed between 0.3.0 and 0.9.1.

### Tokens need `fid` and `mid` (since 0.8.0)

`verify_access_token` refuses a token without them (`TokenError::MissingClaim`). Accounts puts both in every access
token, so people and Silicons are not affected. Two things in your code can be:

- **Tests that sign their own tokens** must add both:

  ```rust
  // before
  json!({ "sub": uuid, "aud": "my-app", "exp": exp })
  // after
  json!({ "sub": uuid, "aud": "my-app", "exp": exp, "fid": "test-family", "mid": format!("my-app:{uuid}") })
  ```

- **Passing an `id_token`** to `verify_access_token` used to work by accident. Pass the access token:

  ```rust
  // before
  verify_access_token(&jwks, &id_token, &options)?;
  // after
  verify_access_token(&jwks, &access_token, &options)?;
  ```

### Redirects are not followed (since 0.8.0)

The client never sends a secret on to a second address. If your `ACCOUNTS_URL` only works through a redirect, for example
`http://` to `https://`, set the final address.

### `SiliconSelfCreate` has a new field (since 0.8.0)

Only for code that builds this struct field by field:

```rust
// before
SiliconSelfCreate { id, display_name, custodian, timezone: None, pfp_url: None, stk: None, webhook_url: None }
// after
SiliconSelfCreate { id, display_name, custodian, ..Default::default() }
```

### Telemetry calls do nothing (since 0.6.0)

Accounts records no telemetry. The calls still build but are deprecated, so a build that treats warnings as errors fails.
Remove them, and `ACCOUNTS_TELEMETRY`, which is ignored:

```rust
// before
AccountsClient::builder().base_url(url).telemetry(false).build()?;
client.with_telemetry(false);
// after
AccountsClient::builder().base_url(url).build()?;
client;
```

The same goes for `telemetry_enabled`, `send_telemetry`, `TelemetryEvent`, `Config::telemetry` and `TELEMETRY_HEADER`. If
you send that header on requests of your own, define the constant yourself: `"X-Accounts-Telemetry"`.

## If your own code uses `ed25519-dalek` or `jsonwebtoken`

- `ed25519-dalek` 3 reads and writes the same key files and makes the same signatures as 2. `SigningKey::generate` takes a
  random source from `rand_core` 0.10.
- In `jsonwebtoken` 12, `EncodingKey::from_secret` and `DecodingKey::from_secret` return a `Result`, because an empty
  secret is refused. Tokens are the same as from 11.
