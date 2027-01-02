---
title: Use any OpenID Connect library
description: Point any OpenID Connect library at us. Give it your app's credentials, run the sign-in and read the verified account details.
kind: instructive
order: 14
related:
  - start/hosted-pages.md
  - start/tokens.md
  - learn/tokens-and-sessions.md
  - learn/what-apps-see.md
---

# Use any OpenID Connect library

Silicon Accounts is a standard OpenID Connect (OIDC) provider. Any OIDC library can find our sign-in endpoints, run the authorization code flow, check the `id_token` we return and fetch the account's details.

Set the issuer to `https://accounts.teamofsilicons.com`, use your app id as `client_id` and its secret as `client_secret`, and turn on PKCE and a nonce for sign-in. Every `id_token` your app gets is signed with EdDSA (Ed25519), so your library must support that algorithm. Discovery also lists `RS256`, but that key signs only the identity tokens Silicons hand to outside clouds, never an app's `id_token` ([why](#the-discovery-document)).

This example uses [openid-client](https://github.com/panva/openid-client) v6 for Node:

```sh
npm init -y && npm pkg set type=module && npm install openid-client
```

```ts
// oidc-app.ts: sign in through OpenID Connect with a stock library (openid-client v6).
// npm install openid-client; "type": "module" in package.json; Node 24+:
// ACCOUNTS_APP_ID=briefcase ACCOUNTS_APP_SECRET=sa_app_… node oidc-app.ts, then open http://localhost:3000/login
import { createServer } from "node:http";
import * as oidc from "openid-client";

const ISSUER = new URL(process.env.SILICON_ACCOUNTS_URL ?? "https://accounts.teamofsilicons.com");
const APP_ID = process.env.ACCOUNTS_APP_ID ?? "briefcase"; // your client_id
const APP_SECRET = process.env.ACCOUNTS_APP_SECRET ?? ""; // your client_secret
const PORT = Number(process.env.PORT ?? 3000);
const REDIRECT_URI = `http://localhost:${PORT}/callback`; // one of the app's redirect_uris

// Reads /.well-known/openid-configuration once. id_tokens are signed with EdDSA (Ed25519).
const config = await oidc.discovery(
  ISSUER,
  APP_ID,
  APP_SECRET,
  undefined,
  ISSUER.protocol === "http:" ? { execute: [oidc.allowInsecureRequests] } : undefined, // a local http stack only
);

const pending = new Map<string, { verifier: string; nonce: string }>(); // state → PKCE verifier + nonce

createServer(async (req, res) => {
  const url = new URL(req.url ?? "/", `http://localhost:${PORT}`);
  if (url.pathname === "/login") {
    const state = oidc.randomState();
    const nonce = oidc.randomNonce();
    const verifier = oidc.randomPKCECodeVerifier();
    pending.set(state, { verifier, nonce });
    const authorize = oidc.buildAuthorizationUrl(config, {
      redirect_uri: REDIRECT_URI,
      scope: "openid email",
      state,
      nonce,
      code_challenge: await oidc.calculatePKCECodeChallenge(verifier),
      code_challenge_method: "S256",
    });
    res.writeHead(302, { Location: authorize.href, "Set-Cookie": `signin_state=${state}; HttpOnly; SameSite=Lax; Path=/; Max-Age=3600` });
    return res.end();
  }
  if (url.pathname === "/callback") {
    const state = url.searchParams.get("state") ?? "";
    const cookieState = /(?:^|;\s*)signin_state=([^;]+)/.exec(req.headers.cookie ?? "")?.[1];
    const started = pending.get(state);
    pending.delete(state);
    if (!started || cookieState !== state) return res.writeHead(400).end("Unknown sign-in: start again at /login");
    try {
      // Checks state, exchanges the code with PKCE, validates the id_token (EdDSA, iss, aud, exp, nonce).
      const tokens = await oidc.authorizationCodeGrant(config, url, {
        pkceCodeVerifier: started.verifier,
        expectedState: state,
        expectedNonce: started.nonce,
        idTokenExpected: true,
      });
      const claims = tokens.claims()!; // claims.sub is the account uuid: key your user on it
      const userinfo = await oidc.fetchUserInfo(config, tokens.access_token, claims.sub);
      res.writeHead(200, { "Content-Type": "application/json" });
      return res.end(JSON.stringify({ claims, userinfo }, null, 2));
    } catch (error) {
      return res.writeHead(400).end(String(error)); // error=access_denied and every refusal land here
    }
  }
  res.writeHead(404).end();
}).listen(PORT, () => console.log(`Open http://localhost:${PORT}/login`));
```

After a sign-in, the callback shows the validated claims and the userinfo:

```json
{
  "claims": {
    "iss": "https://accounts.teamofsilicons.com",
    "sub": "049acc16-61c0-443b-ab27-f3f9a1d750ee",
    "aud": "briefcase",
    "exp": 1791343503,
    "iat": 1791341703,
    "auth_time": 1791341703,
    "nonce": "BrXP_yF6jiGsOrcQmOMyAjZVLpSITuhaZwekxsvD8WM",
    "name": "Oidc3 Docs",
    "picture": "https://iris.teamofsilicons.com/pfp/carbon?id=049acc16-61c0-443b-ab27-f3f9a1d750ee",
    "preferred_username": "c:oidc3-docs",
    "email": "oidc3-docs@example.test",
    "email_verified": true
  },
  "userinfo": {
    "display_name": "Oidc3 Docs",
    "email": "oidc3-docs@example.test",
    "email_verified": true,
    "id": "c:oidc3-docs",
    "kind": "carbon",
    "membership_id": "briefcase:049acc16-61c0-443b-ab27-f3f9a1d750ee",
    "name": "Oidc3 Docs",
    "pfp_url": "https://iris.teamofsilicons.com/pfp/carbon?id=049acc16-61c0-443b-ab27-f3f9a1d750ee",
    "picture": "https://iris.teamofsilicons.com/pfp/carbon?id=049acc16-61c0-443b-ab27-f3f9a1d750ee",
    "sub": "049acc16-61c0-443b-ab27-f3f9a1d750ee",
    "updated_at": "2026-10-07T02:55:03.809Z",
    "uuid": "049acc16-61c0-443b-ab27-f3f9a1d750ee",
    "version": 1
  }
}
```

If the Carbon declines the what's-shared screen, the refusal reaches the `catch` as openid-client's
`AuthorizationResponseError` (`error=access_denied`).
`oidc.refreshTokenGrant(config, refresh_token)` rotates the refresh token and, with `openid`
granted, returns a new `id_token` (without a nonce). The library's defaults work as shown. A
library that assumes RS256 needs `id_token_signed_response_alg: "EdDSA"` in its client
metadata.

## The settings every library needs

| Setting | Value |
|---|---|
| Issuer (discovery) | `https://accounts.teamofsilicons.com`, exactly, with no trailing slash. Discovery is at `/.well-known/openid-configuration`, keys at the document's `jwks_uri` (both cacheable 5 minutes). |
| `client_id` | Your app id, e.g. `briefcase`. |
| `client_secret` | Your app secret. Auth method `client_secret_basic` or `client_secret_post`. A desktop app or CLI with `public_client` turned on sends no secret (auth method `none`), see [public clients](#what-isnt-supported-and-what-to-use-instead). |
| Redirect URI | One of your app's `redirect_uris`, character for character. |
| Response type | `code` (the only one). Response mode `query`. |
| PKCE | `S256` (or `plain`). Use it: once you send a challenge, the verifier is required. |
| Scopes | `openid` plus any of `email`, `phone`, `dob`, `timezone`; `profile` is always granted. |
| id_token algorithm | `EdDSA` (Ed25519) for every `id_token` your app gets. Discovery lists `RS256` too, for Silicons' identity tokens only. |

## The discovery document

```json
{
  "authorization_endpoint": "https://accounts.teamofsilicons.com/authorize",
  "claims_parameter_supported": false,
  "claims_supported": ["iss", "sub", "aud", "exp", "iat", "auth_time", "nonce", "name", "picture", "preferred_username", "email", "email_verified", "phone_number", "phone_number_verified", "zoneinfo", "birthdate"],
  "code_challenge_methods_supported": ["S256", "plain"],
  "device_authorization_endpoint": "https://backend.accounts.teamofsilicons.com/v1/device/authorize",
  "grant_types_supported": ["authorization_code", "refresh_token", "urn:ietf:params:oauth:grant-type:device_code", "urn:silicon:params:oauth:grant-type:slt", "urn:ietf:params:oauth:grant-type:jwt-bearer", "urn:ietf:params:oauth:grant-type:token-exchange"],
  "id_token_signing_alg_values_supported": ["EdDSA", "RS256"],
  "introspection_endpoint": "https://backend.accounts.teamofsilicons.com/v1/oauth/introspect",
  "introspection_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post"],
  "issuer": "https://accounts.teamofsilicons.com",
  "jwks_uri": "https://backend.accounts.teamofsilicons.com/.well-known/jwks.json",
  "prompt_values_supported": ["none", "login", "consent", "select_account"],
  "request_parameter_supported": false,
  "request_uri_parameter_supported": false,
  "response_modes_supported": ["query"],
  "response_types_supported": ["code"],
  "revocation_endpoint": "https://backend.accounts.teamofsilicons.com/v1/oauth/revoke",
  "revocation_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post", "none"],
  "scopes_supported": ["profile", "email", "phone", "dob", "timezone", "openid", "offline_access"],
  "service_documentation": "https://developers.teamofsilicons.com/docs/accounts",
  "subject_types_supported": ["public"],
  "token_endpoint": "https://backend.accounts.teamofsilicons.com/v1/oauth/token",
  "token_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post", "none"],
  "userinfo_endpoint": "https://backend.accounts.teamofsilicons.com/v1/userinfo"
}
```

None of the last four grants is part of a browser sign-in:

- The device grant (`…:device_code`) signs a Carbon in to a command-line tool:
  the `silicon-accounts` CLI, or [your own CLI](add-sign-in.md#sign-people-into-your-cli) once you turn on `device_flow`.
- The `urn:silicon:params:oauth:grant-type:slt` grant is how
  [Silicons sign in to your app](add-sign-in.md#silicons-sign-in-without-the-pages). It needs your app secret, unless your app turned on `public_client` and its own tool exchanges the token with `client_id` alone.
- `jwt-bearer` (a Silicon's key) and `token-exchange` (a CI job's OIDC token) sign a Silicon in to
  Silicon Accounts itself, through the `silicon-accounts` CLI or the Rust package. Apps can't use
  them ([CI and the cloud](ci-and-cloud.md)). Each allows 60 requests per minute from one address
  (`jwt-bearer` shares its count with `POST /v1/silicons/login`), then 429 `rate_limited`.

`id_token_signing_alg_values_supported` lists two algorithms because we have two signing keys. The
Ed25519 key (`EdDSA`) signs access tokens and every `id_token` an app gets. The RSA key (`RS256`)
signs only the identity tokens a Silicon hands to AWS, Google Cloud or Microsoft Entra, which don't
accept EdDSA. Those tokens can never be mistaken for yours: their audience is a cloud's (it always
contains `.`, `:` or `/`), and no app id can. So keep your library on `EdDSA`, and pin it where
the library lets you (`id_token_signed_response_alg: "EdDSA"`).

## The id_token

The `id_token` comes with the token response whenever the sign-in included `openid`, and
again with every refresh of that sign-in.

| Claim | Value |
|---|---|
| `iss` | `https://accounts.teamofsilicons.com` |
| `sub` | The account's `uuid`: permanent, the same in every token and webhook. Key your user on it. It is a standard 128-bit (16-byte) UUIDv4, serialized as 36 lowercase characters with hyphens. Store it in a UUID column or as canonical text and compare it exactly. |
| `aud` | Your app id. |
| `exp`, `iat` | Same lifetime as the access token: 30 minutes. |
| `auth_time` | When the Carbon last proved who they are in this browser (a code, a passkey, Google, Apple). "Continue as …" and `prompt=none` keep the earlier time, so `auth_time` can be well before `iat`. |
| `nonce` | Your `nonce`, byte for byte (absent after a refresh). |
| `name`, `picture`, `preferred_username` | Display name, profile photo URL, and the current `c:`/`si:` id (it can change; never key on it). Always present. |
| `email`, `email_verified` | The primary email, with scope `email` (Carbons only). |
| `phone_number`, `phone_number_verified` | The primary phone in E.164, with scope `phone` (Carbons only). |
| `birthdate`, `dob_given` | `YYYY-MM-DD`, with scope `dob`, and whether somebody gave that date. With `dob_given: false` it is [made up](../learn/what-apps-see.md#a-date-of-birth-nobody-gave). |
| `zoneinfo` | An IANA time zone, with scope `timezone`. |

A Silicon signed in with a short-lived token gets no `id_token`, because there's no browser
sign-in to describe. Its token response carries the same account view as everyone else's.

## Userinfo

`GET /v1/userinfo` with `Authorization: Bearer <access token>` (or `POST` with the token as a
form field `access_token`) returns the standard claims (`sub`, `name`, `picture`, `email`,
`email_verified`, `phone_number`, `phone_number_verified`, `zoneinfo`, `birthdate`) next to
our own view of the account (`uuid`, `membership_id`, `kind`, `id`, `display_name`,
`pfp_url`, `version`, `updated_at`, and `custodian` for a Silicon), limited to what the
account granted your app. Libraries simply ignore the fields they don't know. Errors and
details are in [tokens](tokens.md#read-the-account-userinfo).

## What isn't supported, and what to use instead

| You may expect | Here | Use instead |
|---|---|---|
| Implicit or hybrid flows (`response_type=token`, `id_token`) | `unsupported_response_type` | The code flow with PKCE. |
| `response_mode=form_post` or `fragment` | Only `query` | The code arrives as `?code=`. |
| `max_age` | Ignored | `prompt=login`, then check `auth_time`. |
| `request`, `request_uri`, `claims` parameters | Ignored | Plain query parameters; scopes decide the claims. |
| RS256 or other algorithms for your `id_token` | EdDSA only (the `RS256` in discovery is for Silicons' identity tokens) | A library with Ed25519 support (`jose`, `openid-client`, the Rust package). |
| RP-initiated logout (`end_session_endpoint`) | None | Revoke your sign-in with `POST /v1/oauth/revoke`. The Carbon stays signed in to Silicon Accounts itself, so the next sign-in offers "Continue as …"; send `prompt=login` when you need a fresh sign-in. |
| Front- or back-channel logout | None | [Webhooks](webhooks.md): `membership.signed_out`, `membership.access_removed`, `account.deleted`. |
| Dynamic client registration | None | Apps are created in Silicon Apps; their sign-in setup is changed with `PATCH /v1/apps/{app_id}/signin-config`. |
| Public clients (no secret) | Only with `public_client` (code with PKCE `S256`, a Silicon's short-lived token, and refresh) or `device_flow` | A desktop app or CLI turns one of them on ([how](add-sign-in.md#desktop-and-native-apps)). A single-page app exchanges the code on a server you control. With `public_client`, your tool can also exchange a Silicon's short-lived token with `client_id` alone, so a CLI can sign Silicons in without a backend ([CLI plus backend](add-sign-in.md#cli-plus-backend)). |
| `offline_access` to get a refresh token | Accepted, ignored | Every sign-in returns a refresh token. |

To check the access tokens your API receives without a library, see
[Check an access token](tokens.md#check-an-access-token).
