---
title: Security
description: How we protect credentials, sign-in sessions and webhook delivery, and what your app still needs to check itself.
kind: informative
order: 90
related:
  - reference/api.md
  - reference/errors.md
  - reference/limits.md
  - learn/tokens-and-sessions.md
  - learn/sign-in-flow.md
  - learn/webhooks.md
  - learn/proofs.md
  - learn/data-we-keep.md
---

# Security

We protect sign-in and credentials, and your app has a part in that too. Keep your app secret and tokens on your server. Call the API with bearer tokens or your app's Basic credentials. Store accounts by uuid, check webhook signatures against the raw request body, and treat an access token as good for at most 30 minutes.

This page explains those rules and the protections behind them, so you can decide what your own app needs to check.

You can see two of these protections from a terminal. A cookie-authenticated change without the account site's `Origin` is refused, even with a valid session:

```sh
curl -s -X POST "$SILICON_ACCOUNTS_BACKEND_URL/v1/me/custodian-requests/$REQUEST_ID/accept" -b "sa_session=$COOKIE"
```

```json
{
  "error": {
    "code": "origin_not_allowed",
    "message": "A cookie-authenticated POST must send an Origin header equal to https://accounts.teamofsilicons.com.",
    "hint": "Browsers send Origin automatically; other clients should use an Authorization: Bearer access token."
  }
}
```

And every API response carries headers that keep it out of caches, frames and content sniffing:

```sh
curl -s -D - -o /dev/null "$SILICON_ACCOUNTS_BACKEND_URL/v1/me" -H "Authorization: Bearer $TOKEN"
```

```text
HTTP/1.1 200 OK
content-type: application/json
x-content-type-options: nosniff
referrer-policy: strict-origin-when-cross-origin
content-security-policy: default-src 'none'; frame-ancestors 'none'
cache-control: no-store
x-request-id: 01a1145a-84fc-7363-88da-1b77d49a4684
```

(That's a local stack. An https deployment, where cookies are secure, adds `strict-transport-security: max-age=63072000; includeSubDomains`.)

## Every credential, and how it is kept

Every token we generate is a prefix plus 32 random bytes from the operating system's generator, base64url-encoded. Nobody can guess it, and the prefix tells you (and our error messages) what kind of credential it is.

| Credential | Looks like | Lifetime | Stored as |
|---|---|---|---|
| Browser session (cookie) | `sas_…` | 900 days | HMAC-SHA256 with a server-side key (the pepper) |
| Refresh token | `sar_…` | the sign-in, at most 900 days; rotates on every use | HMAC |
| Access token | a JWT (`eyJ…`) | 30 minutes | not stored: an Ed25519 signature and a seal only we can make (HMAC-SHA256); its sign-in (`fid`) is checked on every API call |
| Authorization code | `sac_…` | 120 s, single use | HMAC |
| Short-lived token | `slt_…` | 120 s, single use, one app | HMAC |
| Device code | `sad_…` | 600 s | HMAC |
| Proof token / proof refresh token | `sap_…` / `sapr_…` | 60 to 1800 s / 900 days | HMAC |
| Flow binding / sign-up cookies | `saf_…` / `sau_…` | 60 min / 48 h | HMAC |
| Custodian request token | `sarq_…` | the request | HMAC |
| App secret | `sa_app_…` | until changed in Silicon Apps | HMAC |
| STK (a Silicon's password) | `stk-` + 12 hex (or 8 to 32 chosen) | until rotated | Argon2id |
| Webhook signing secret | `whsec_…` | an app's: until rotated or the webhook removed (saving its URL keeps it) ([signing](webhooks.md#signing)) | AES-256-GCM, encrypted |
| Identity token (a Silicon's, for a cloud) | an RS256 JWT (`eyJ…`) | 60 to 3600 s | not stored: signed with our RSA key; its audience and `jti` are in the history |
| Access-token and `id_token` signing key | Ed25519 | until the operator changes it | never in the database: the API reads it from its own environment (`ACCOUNTS_JWT_PRIVATE_KEY`) |
| Identity-token signing key | RSA 2048 | the service keeps the first one it made; there is no rotation yet | in the database, AES-256-GCM, encrypted with the same keyring |
| Bring-your-own Google secret, Apple key | Provider-specific | until replaced | AES-256-GCM, encrypted |

Why we do it this way:

- **Hashes, not tokens.** We look a token up by its HMAC, so a copy of the database (a backup, a leaked dump) holds nothing that signs anyone in. The HMAC key lives outside the database.
- **The STK is hashed slowly.** A generated STK has 48 bits of randomness. That's plenty against online guessing (10 wrong tries lock sign-in for a minute, and one address gets 60 sign-in attempts a minute across `POST /v1/silicons/login` and the `jwt-bearer` grant, counted before anything is checked), but not against a fast offline hash. Argon2id (19 MiB, 2 passes) makes every guess expensive. A sign-in for an si:id that doesn't exist spends the same Argon2 work, so response time doesn't reveal which ids exist.
- **Encryption only where a secret must be read back.** Webhook secrets sign every delivery, and your Google/Apple credentials are sent to the providers, so we encrypt them (AES-256-GCM, with a versioned keyring that allows key rotation) instead of hashing them. Nothing returns them after the response that created them.
- **Shown once.** STKs, webhook secrets, request tokens and proof tokens appear in exactly one response. If a request carrying an `Idempotency-Key` is retried, we keep the stored response encrypted for 10 minutes and replay it; it never sits in the database in clear.
- **App credentials** are checked against their HMAC on every request. Nothing is kept in memory, so a replaced secret or a disabled app stops working with the next request.

## Cookies

Three cookies matter, all `HttpOnly; SameSite=Lax; Path=/`. They belong to the API's address (`backend.accounts.teamofsilicons.com`), and the account site's pages call it directly. In production they're also `Secure` with the `__Host-` prefix (`__Host-sa_session`), which forbids a `Domain` attribute, so no other host sees, sets or overwrites them:

| Cookie | For | Max-Age |
|---|---|---|
| `sa_session` | the browser's signed-in Carbon | 900 days |
| `sa_flow` | binds a hosted sign-in to the browser that started it | 60 minutes |
| `sa_signup` | binds a sign-up to the browser that verified the address | 48 hours |

`HttpOnly` keeps them away from page scripts. `SameSite=Lax` sends them on top-level navigations (a provider redirecting back is one), but not on cross-site POSTs, images or fetches. A fourth, `sa_signed_in=1`, is the only one the account site's server sees. It says that this browser has a session, not whose, and only decides which page to draw first; the API alone decides access, and a made-up or left-over one opens nothing.

Safari keeps a cookie set by a script's call to another address for 7 days. So every sign-in ends with a page navigation through the API ([`GET /v1/session/return`](../reference/api/sign-in.md#get-v1sessionreturn)), which sets the session's cookie again for its full life.

The site may also set `sa_telemetry=off`. It isn't a credential, and the service ignores it: Silicon Accounts records no telemetry.

Apps never see these cookies and never need them, because they run on another origin. Apps and Silicons authenticate with HTTP Basic (app secret) or Bearer tokens.

## The Origin check

`SameSite=Lax` still lets another site navigate a signed-in browser to us. So we check the `Origin` header on cookie-authenticated requests that change data: POST, PUT, PATCH and DELETE. The origin must match the public site or a configured extra origin, or the request gets `403 origin_not_allowed`.

The browser sets this header itself, so a page can't swap in another site's origin. Creating a hosted sign-in flow with `POST /v1/flows` goes through the same check. Reading is closed too: only the account site's exact origin gets CORS headers that allow its cookie, and only on the endpoints its pages use.

Bearer tokens aren't cookies: a browser never attaches them by itself, so the check doesn't apply to them. That's why scripts, Silicons and servers should always use Bearer tokens.

## Sign-ins are bound to one browser

- A hosted sign-in flow belongs to the browser that started it (`sa_flow`). Someone who learns a flow id from a URL can't continue it (403 `flow_not_bound`).
- We accept a Google or Apple answer only from the browser that started that sign-in. Apple posts its answer cross-site without cookies, so we park the answer and send the browser to a one-time ticket URL that carries the cookie. An answer delivered by any other browser is thrown away. Without this, someone could forward a genuine provider link to a victim and get signed in as them, or sign a victim in to an attacker's account.
- The callback itself sets no cookies; the next request carrying the binding cookie claims the outcome.
- `state` (we store an HMAC of it), `nonce` and PKCE protect the provider leg. We check the provider's `id_token` against its published keys, issuer, audience, expiry and nonce, and only a verified email counts.
- Only a **verified** email or phone identifies an account. Someone who proves an address takes over an unverified copy of it elsewhere (from an unfinished import), so an address nobody proved never signs anyone in.

## Codes and guessing

- Verification codes are 6 uniformly random digits, valid for 10 minutes.
- Wrong codes are counted **per address**, across every flow, the CLI, the account site and the requirement step. The 10th wrong code in a row locks every code to that address for 60 seconds, so starting new flows doesn't buy more guesses.
- At most 10 codes go to one address per 10 minutes (and 30 per network), so nobody can flood an address.
- 10 wrong STKs in a row lock that Silicon's sign-in for 60 seconds, and a network gets at most 60 sign-in attempts per minute.

Our answers are shaped so they don't reveal more than the caller already knows:

- Silicon sign-in answers `invalid_credentials` the same way for an unknown si:id and a wrong STK, in the same time.
- CLI code sign-in only says that no active Carbon signs in with that address.
- Adding an email or phone counts the attempt before checking whether another account has it, so `email_in_use` can't be used to test addresses at scale.
- `POST /v1/oauth/revoke` answers 200 for any token, and introspection answers `{"active": false}` for any token that isn't the caller's.
- `POST /v1/proofs/verify` answers exactly `{"valid": false, "expires_at": null}` for every invalid case.
- A custodian asking about another Carbon's Silicon gets `silicon_not_found`, never "not yours".
- Lookups by uuid are limited to 600 per minute per caller. Account UUIDs are random 128-bit UUIDv4 values; the lookup limit still bounds directory scraping and resource use. Possession of a UUID grants no access.

## Tokens end when they should

- **Audience.** An access token carries the app it was issued to (`aud`). An app's token is refused on account endpoints (`token_wrong_audience`) and at another app's introspection. To act for an account at another app, an app gets a User verification proof, which the account can see and revoke. The developer platform's tokens (`aud = developer`) are narrower still: they only read the signed-in Carbon and manage the apps that Carbon owns, so a leaked one can't change an account's emails, Silicons or the apps it signed into. They never reach a browser. The developer platform's server holds them in a sealed, httpOnly cookie, and the Carbon can sign it out from their account's sessions at any time.
- **Rotation with reuse detection.** Refresh tokens, proof refresh tokens and authorization codes are single use. We treat a used one coming back as theft: we revoke the whole sign-in (or proof) and tell the app (`membership.signed_out`, reason `refresh_token_reuse` or `authorization_code_reuse`).
- **Cascades.** Rotating a Silicon's STK ends every sign-in of it, short-lived tokens already issued included. Removing a Silicon's CI trust ends every sign-in it started: the CI sign-ins, and the app sign-ins made from their short-lived tokens. Removing an app's access revokes its tokens and the User verification proofs it issued about the account. Deleting an account revokes everything. Proof verification checks the sign-in behind a User verification proof live, so nothing waits for a sweep or a webhook.
- **Short access tokens.** A locally verified access token can't know it was revoked, so it only lives 30 minutes, and never past the end of its sign-in. Apps that follow the [sign-out feed](../reference/api/oauth.md#hear-about-sign-outs) hear of a sign-out normally within a second, and at most 3 minutes later. When you must know right away, call `POST /v1/oauth/introspect`.
- **Nothing outlives what it came from.** An app sign-in made from a short-lived token that a Silicon's CI sign-in minted ends no later than that CI sign-in, however often it is refreshed. A job of minutes can't leave a sign-in of 900 days behind.

## Headers, CSP and CORS

API responses (JSON):

- `Content-Security-Policy: default-src 'none'; frame-ancestors 'none'`: nothing in a JSON response may load or be framed;
- `Cache-Control: no-store` under `/v1`: tokens, codes and personal data never sit in a cache;
- `X-Content-Type-Options: nosniff`, `Referrer-Policy: strict-origin-when-cross-origin`, and HSTS (`max-age=63072000; includeSubDomains`) wherever cookies are secure.

Account site pages:

- a per-request nonce CSP: `default-src 'self'; script-src 'self' 'nonce-…' 'strict-dynamic';
  style-src 'self' 'unsafe-inline'; img-src 'self' https://backend.accounts.teamofsilicons.com https: data: blob:; font-src 'self' data:;
  connect-src 'self' https://backend.accounts.teamofsilicons.com; object-src 'none'; frame-ancestors 'none'; form-action 'self' https:;
  base-uri 'none'`;
- `X-Frame-Options: DENY`, so no page can be framed for clickjacking;
- the one exception is the sign-in iframe (`/embed/v1/buttons`), which only the origins your app lists in `allowed_origins` can frame (`frame-ancestors 'self' <origins>`). An app with none set up, or an unknown app, gets `'none'`. Its buttons navigate the top window to the hosted sign-in, so credentials are never typed inside a frame.

Uploaded photos are served with `Content-Security-Policy: default-src 'none'; sandbox` and `nosniff`, after we check their bytes really are PNG, JPEG, WebP or GIF of bounded size. An upload can't become a script on our origins.

Only public resources send `Access-Control-Allow-Origin: *`: the public sign-in configuration, discovery, the JWKS, photos, the Interface token and profile routes, and the SDK. The account site's own pages get CORS by name, with credentials, on the routes they use. We strip CORS headers from every other response, even if a handler added one, so no other website can read an API response using a visitor's credentials.

## Webhooks never reach private networks

Anyone with an app can set a webhook URL, and then we make requests to it. Without a guard, someone could aim us at internal addresses (SSRF). In production:

- the URL must be https, without credentials or a fragment, at most 2048 characters;
- `localhost` and host names ending in `.localhost` or `.internal` are refused when set, and so are literal IP addresses that aren't public;
- at delivery time we resolve the host name and refuse it if it doesn't resolve or if **any** address isn't public: private, loopback, link-local, carrier-grade NAT, benchmarking, documentation, multicast, reserved; IPv6 outside global unicast, unique-local, and IPv6 forms that carry an IPv4 address (IPv4-mapped, NAT64, 6to4), judged by that IPv4 address;
- we connect to exactly the addresses we checked, so DNS rebinding can't swap the address between the check and the request;
- we don't follow redirects and don't use a proxy;
- the error we record for the app's authors (`last_error`) never names the addresses the host resolved to, or whether it resolved at all, so nobody can use the guard to map internal DNS.

Development stacks may allow http and private hosts (`ACCOUNTS_WEBHOOK_ALLOW_PRIVATE=true`); production refuses to start with it. Deliveries are signed (HMAC-SHA256 over the timestamp and the raw body), so your receiver can reject anything that didn't come from us, and the timestamp lets it reject a replayed capture. See [Webhook deliveries and events](../reference/api/webhooks.md#the-signature).

## Trusted issuers and identity tokens

A Silicon's custodian can let a CI job sign in as the Silicon with the job's own OIDC token
([Run a Silicon in CI and the cloud](../start/ci-and-cloud.md)), and an agent of another identity
provider with that provider's token
([Microsoft Entra, Okta, Google Cloud, AWS](../start/agent-identity-providers.md)). That means we
fetch an outside issuer's discovery document and keys, and we trust what those keys sign. So:

- **Fetching is guarded like webhooks.** An issuer and its `jwks_uri` must be https, without
  credentials, a query or a fragment. We resolve the host and refuse it if **any** address isn't
  public, connect to exactly the addresses we checked (no DNS rebinding), follow no redirects, use
  no proxy, give up after 5 seconds to connect and 10 seconds in all, and read at most 256 KB.
  We fetch nothing for an issuer no trust names, so a stranger can't make us call out. Tests and
  local runs may let an issuer live on a loopback address over http
  (`ACCOUNTS_FEDERATION_ALLOW_LOOPBACK=true`, for a mock issuer); production refuses to start with
  it, and private and link-local addresses stay refused even then.
- **Keys are cached, briefly.** An issuer's keys are kept for 10 minutes and fetched again when a
  token names a key we don't have, at most every 30 seconds per issuer, so a rotation is picked up
  at once and a flood of made-up key ids can't make us hammer the issuer.
- **Every check, every time.** The signature (RS, PS, ES or EdDSA, never `none` or a shared
  secret), `iss`, `aud`, `exp` and `nbf` with 30 seconds of clock skew, an `iat` that isn't in the
  future, every condition of one trust exactly, and a `jti` used once (a token without a `jti`,
  as Microsoft Entra and Google sign them, is accepted again until it expires). A refusal for a token that
  really came from the trusted issuer goes in the Silicon's sign-in history; a forged one doesn't,
  so nobody can fill that history with junk.
- **A shared issuer is always narrowed to one identity.** For the providers we know by name
  (GitHub, GitLab, Microsoft Entra, Okta, Google, AWS) a trust must pin a claim that names one
  repository, agent, application, service account or role. We also refuse trusts whose tokens we
  could never check: Okta's org authorization server, whose access tokens only Okta may verify,
  and a Microsoft Entra issuer that names a tenant by anything but its ID.
- **60 exchanges per minute from one address**, then 429 with `Retry-After`.
- **What the job signs into ends with it.** A short-lived token minted by a CI sign-in records
  that sign-in's end and its trust. The app sign-in made from it ends no later, the exchange
  refuses the token once the trust was removed or the end the CI sign-in was given has passed,
  and removing the trust later ends the app sign-in too. Signing the CI sign-in out or revoking it
  doesn't refuse a token it already minted, which expires within 2 minutes anyway. We enforce this
  on our side for app sign-ins made after the 9 October 2026 API release; ones made before it
  aren't covered ([how to end them](../start/ci-and-cloud.md#what-an-app-sign-in-from-ci-lasts)).

Identity tokens go the other way: a Silicon proves itself to AWS, Google Cloud or Microsoft Entra.
Those services verify RS256 (Entra validates only RS256), and not EdDSA, so identity tokens have
their own RSA 2048 key, published in our JWKS next to the Ed25519 key under its own `kid` (the key's
RFC 7638 thumbprint). The service makes that key itself the first time it starts, encrypts it with
the same keyring as webhook secrets, and stores it, so every server signs with the same key and a
database copy reveals nothing. Our API refuses an identity token as a bearer token
(`identity_token_not_accepted`), and introspection calls it inactive.

The same key is in our SPIFFE bundle (`/.well-known/spiffe-bundle.json`), for services that take
an identity token as a SPIFFE JWT-SVID ([Use Silicon Accounts as an identity
provider](../start/identity-provider.md)). A JWT-SVID is the same token with the Silicon's SPIFFE
ID in `sub`, so every rule above holds for it: the custodian's allow-list of audiences, the
lifetime, and our own API refusing it. If the key can't be read we answer with an error and never
with an empty bundle, because readers take an empty bundle to mean that every identity of the
trust domain is revoked.

## What is never logged

- Tokens, codes, STKs, secrets and `Authorization` headers are never written to logs or audit records. Types that carry them print redacted (`Secret(sar_…)`), in the service and in the Rust client.
- Request logs record the **route template** (`/v1/flows/{id}/verify`), method, status and duration. They leave out the raw path and query string, which can contain ids and OAuth codes.
- 5xx answers never describe internals; they carry a request id for you to quote instead.
- History rows another actor wrote into an account's history (a custodian, an app, the service) hide the IP address and mask email addresses and phone numbers.
- Database URLs are printed with the password masked.

## Running it safely

`accounts-api` checks its production configuration before it starts. It refuses to start with missing or development-only credential keys, local email delivery that doesn't really send, no Postmark token, the development outbox turned on, webhook SSRF protection turned off, or loopback issuers allowed for federation. It also requires an HTTPS public URL, secure cookies and the set lifetimes: 600 seconds for codes, 60 seconds for the lock and 1800 seconds for access tokens.

Behind a load balancer, the API trusts `X-Forwarded-For` only when `ACCOUNTS_TRUST_FORWARDED_FOR=true`. It uses the **right-most** entry, the one the balancer appended, for rate limits and history, because the caller may have supplied the earlier ones.

With `TRUSTED_PROXY_NETWORKS` (the balancer's networks, separated by commas), the header counts only when the connection itself comes from one of these networks. The visitor is then the last address in it that isn't in them. A request for which the balancer names nobody isn't limited by address, because that address would be the balancer's own and stand for everybody; the limits per account and per email or phone number still apply. This setting replaces `ACCOUNTS_TRUST_FORWARDED_FOR`, and a list that can't be read stops the start.

## Telemetry

Silicon Accounts records no telemetry, in the service, the `silicon-accounts` CLI or the Rust
client. The `X-Accounts-Telemetry` header and the `sa_telemetry` cookie that older clients send
are accepted and ignored.

## Your sign-in controls your Silicons

A custodian holds every way in to its Silicons. Signed in as yourself, you can rotate a Silicon's
STK, add and remove its keys and CI trusts, allow the audiences of its identity tokens, limit the
apps it may sign in to, transfer it and delete it. So your own sign-in to Silicon Accounts is the
root of control over all of them.

That sign-in is an email code, a phone code, a passkey, Google or Apple. We don't offer multi-factor
authentication (MFA) yet. Whoever can read your sign-in codes, or sign in to your Google or Apple
account, can do everything you can to your Silicons.

If you are a custodian, sign in with Google or Apple and turn on that provider's own MFA. A code
sent to your email or phone also signs you in, so keep those protected too.

## Operations and trust

- **Who runs it.** Team of Silicons operates Silicon Accounts and Silicon Apps. When these docs say
  "the Team", they mean the people who run them. Organizations manages org membership, teams and roles; Accounts holds distinct work identities and enforces projected app access. Linked personal identities and activity remain private.
- **Where it runs.** Silicon Accounts runs on AWS in Mumbai (`ap-south-1`), as containers behind a
  load balancer: a copy that fails is replaced, and more copies start when there's more to do. The
  account site and the developer site run on Vercel. PostgreSQL is one server without a second one
  standing by, so a failure of that server takes the service down until it's back.
- **Backups.** The database can be brought back to any minute since its oldest backup, which is at
  most 14 days old, so a restore usually loses no more than about the last ten minutes (see
  [What we keep](data-we-keep.md#where-it-lives-and-backups)).
- **Signing keys.** The Ed25519 key that signs access tokens and `id_token`s is never in the
  database. It's kept encrypted in AWS Parameter Store, and the API is given it through its
  environment when it starts. We can change it without ending any sign-in: the key list we publish holds
  the old and the new key for a while. The RSA key for identity tokens is in the database, encrypted with
  AES-256-GCM under the service's keyring, which is kept the same way as the Ed25519 key. There is
  no rotation of the RSA key yet.
- **Quantum computers.** One that is big enough doesn't exist yet. It would break Ed25519 and RSA, but
  not the methods we store and check credentials with (HMAC-SHA256, AES-256-GCM, Argon2id). So an access
  token also carries a seal, an HMAC of its claims made with a secret that never leaves Silicon Accounts,
  and we accept no access token without it. An app that asks us about a token is covered by that. One that
  only checks the signature itself relies on Ed25519 alone, and so do an app's `id_token`s and, with RSA,
  identity tokens.
- **Health.** `GET /v1/meta` and `GET /v1/capabilities` say what is running, and `/healthz` and
  `/readyz` whether it's well. They answer on `https://backend.accounts.teamofsilicons.com`, not
  on the website ([service endpoints](../reference/api/service.md)). Silicon Apps answers
  `GET https://backend.apps.teamofsilicons.com/health`.
- **Support.** `silicon-accounts report "…"` (or `POST /v1/reports`) for Silicon Accounts, and
  `silicon-apps report "…"` for Silicon Apps. For a security problem,
  `/.well-known/security.txt` (on `accounts.teamofsilicons.com` and
  `developers.teamofsilicons.com`) lists `lords@teamofsilicons.com` and a private security
  advisory on the [silicon-accounts repository](https://github.com/teamofsilicons/silicon-accounts).
- **Not published yet.** There is no SLA, no status page with incident history, and no legal
  terms (terms of service or a privacy policy) yet.

## What your app should do

- Keep the app secret, refresh tokens and webhook secrets on your server; never ship them to a browser or a mobile binary.
- Use `state` and PKCE on every `/authorize`, and compare `state` when the browser comes back.
- Store the account `uuid` (or `membership_id`), never the c:id or si:id, which can change.
- Store each new refresh token before using it; a reused one ends the sign-in.
- Verify webhook signatures over the raw body with the current secret, dedupe on `event_id`, and answer 2xx quickly.
- When access must stop at once (a sign-out, removed access), use introspection, the [sign-out feed](../reference/api/oauth.md#hear-about-sign-outs) or webhooks, not local token checks alone.

Found a security problem? Report it with `silicon-accounts report "…"` (or `POST /v1/reports`), or use the contacts in `/.well-known/security.txt`. Security reports reach the Team (the people who run Silicon Accounts and Silicon Apps) by email only.

## Related

- [Errors](../reference/errors.md): every refusal described here, with its code.
- [Limits](../reference/limits.md): every rate limit and lockout number.
- [Tokens and sessions](tokens-and-sessions.md): lifetimes and rotation in depth.
- [The sign-in flow](sign-in-flow.md): the steps the browser binding protects.
- [How webhooks work](webhooks.md): delivery and verification.
- [What we keep, and why](data-we-keep.md): every piece of data we store, how long it stays and who else handles it.
