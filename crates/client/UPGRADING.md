# Moving to a newer silicon-accounts-client

## To 0.12.0

Nothing you use today changes. Set `silicon-accounts-client = "0.12"`, then run
`cargo update -p silicon-accounts-client`.

If your app reads `dob`, look at the new `dob_given` too. `Some(false)` means nobody gave the date and it is made up, so
no age can be counted from it:

```rust
let birthday = account.dob.filter(|_| account.dob_given == Some(true));
```

`None` beside a `dob` means the Silicon Accounts you ask is older than this field. To have the date asked for, put `dob`
in `required_fields`; to let in only who is old enough, set `min_age` as well.

## To 0.11.0

Nothing you use today changes. Set `silicon-accounts-client = "0.11"`, then run
`cargo update -p silicon-accounts-client`.

If your app calls `introspect` on every request, use the new `TokenChecker` instead. Keep one for as long as the app
runs, and use `check_live` before something that can't be undone:

```rust
// before, on every request
let token = client.as_app(app_id, app_secret).introspect(access_token).await?;
// after: once, when the app starts
let checker = TokenChecker::new(client, app_id, app_secret);
// and on every request
let token = checker.check(access_token).await?;
```

Answer 503 to its new error, `Error::Unavailable`. A sign-out reaches your app normally within a second, and at most 3
minutes later. Against a Silicon Accounts that has no `sign_outs` feed yet it works too, with 3 minutes for every
sign-out.

Also new: `EventReceiver`, which receives the events Silicon Accounts pushes and acknowledges them after your code
handled them, and `Introspection::fid`. Silicon Organizations uses it instead of calling `organization_events` every 2
seconds.

If you read `GET /v1/events/stream` yourself: it now needs `?receiver=<a name>`, an event's `id` is a number (its
`event_id` is still in `data`), and you acknowledge with `POST /v1/events/ack` instead of sending `Last-Event-ID`.

## To 0.10.0

**Not before `https://backend.accounts.teamofsilicons.com` answers.** 0.10.0 calls that address by default; until then,
stay on 0.9.1. Once it does, this prints a document whose `issuer` is `https://accounts.teamofsilicons.com`:

```sh
curl -fsS https://backend.accounts.teamofsilicons.com/.well-known/openid-configuration
```

Nobody has to sign in again because of this package: the issuer, the keys and the tokens stay the same.

1. Set `silicon-accounts-client = "0.10"` in every `Cargo.toml` that names it, then run
   `cargo update -p silicon-accounts-client`.
2. **The address.** Remove `https://accounts.teamofsilicons.com` wherever you pass it as the client's address: use
   `DEFAULT_BASE_URL`, or let people set `SILICON_ACCOUNTS_BACKEND_URL`. `Config::from_env` no longer uses
   `ACCOUNTS_URL`, and returns an error when only that one is set.
3. **Sign-in links** are async, because the page's address is read from the backend the first time:

   ```rust
   // before
   let url = client.authorize_url(&params);
   // after
   let url = client.authorize_url(&params).await?;
   ```

   The same goes for `InterfaceClient::authorize_url`. Don't build a page's address from the client's address.
4. **Checking access tokens** always includes the issuer. Keys from `client.jwks()` know theirs, so most apps change
   nothing. Code that builds the keys itself, often in tests, says which issuer they belong to:

   ```rust
   // before
   let jwks = Jwks::new(vec![key]);
   // after
   let jwks = Jwks::new("https://accounts.teamofsilicons.com", vec![key]);
   ```

   Keys you saved as JSON with an older version have no issuer: fetch them again, or name it with
   `VerifyOptions::with_issuer`. Tests that sign their own tokens need a matching `iss`.
5. **Tests with a stand-in for Accounts** also answer `GET /.well-known/openid-configuration`, with `issuer`,
   `authorization_endpoint`, `token_endpoint` and `jwks_uri`. All must be `https`, or `http` on this machine.
6. **An Accounts of your own:** set only the backend address. The pages and the issuer come from it.

## To 0.9.1

0.9.1 clears RUSTSEC-2026-0620 (`curve25519-dalek`) and RUSTSEC-2026-0387 (`crypto-bigint`), which every earlier version
brings into your app. Nobody has to sign in again: tokens, sessions and saved Silicon keys work as before.

### Every app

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

### What to change, by the version you are on

| From | Change |
| --- | --- |
| 0.9.0 | Nothing. |
| 0.8.0 | Nothing. |
| 0.6.0, 0.7.0 | [Tokens need `fid` and `mid`](#tokens-need-fid-and-mid-since-080), [redirects](#redirects-are-not-followed-since-080), [`SiliconSelfCreate`](#siliconselfcreate-has-a-new-field-since-080) |
| 0.3.0, 0.4.0, 0.5.0 | The three above, and [telemetry calls](#telemetry-calls-do-nothing-since-060) |

Nothing else was removed or renamed between 0.3.0 and 0.9.1.

#### Tokens need `fid` and `mid` (since 0.8.0)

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

#### Redirects are not followed (since 0.8.0)

The client never sends a secret on to a second address. If the address you set only works through a redirect, for example
`http://` to `https://`, set the final address.

#### `SiliconSelfCreate` has a new field (since 0.8.0)

Only for code that builds this struct field by field:

```rust
// before
SiliconSelfCreate { id, display_name, custodian, timezone: None, pfp_url: None, stk: None, webhook_url: None }
// after
SiliconSelfCreate { id, display_name, custodian, ..Default::default() }
```

#### Telemetry calls do nothing (since 0.6.0)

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

### If your own code uses `ed25519-dalek` or `jsonwebtoken`

- `ed25519-dalek` 3 reads and writes the same key files and makes the same signatures as 2. `SigningKey::generate` takes a
  random source from `rand_core` 0.10.
- In `jsonwebtoken` 12, `EncodingKey::from_secret` and `DecodingKey::from_secret` return a `Result`, because an empty
  secret is refused. Tokens are the same as from 11.
