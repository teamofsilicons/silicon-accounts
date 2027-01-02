---
title: Errors
description: Every error code we return, what caused it and what to do next, across the HTTP API, OAuth, the Rust client, webhooks and the CLI.
kind: informative
order: 70
related:
  - reference/api.md
  - reference/limits.md
  - reference/rust-client.md
  - reference/cli.md
  - learn/security.md
---

# Errors

When a request fails, we tell you why in the error's `code` and `message`, plus a `hint` and `details` when there is something to add. The code says what kind of failure it is, the message explains what happened, and the hint suggests what to do next.

Branch on the code in your program, never on the message: we may reword a message, but the code stays. The tables below give the cause of every code and how to recover from it.

```sh
curl -s -X POST "$SILICON_ACCOUNTS_BACKEND_URL/v1/silicons/login" -H 'Content-Type: application/json' \
  -d '{"id":"si:scout","stk":"stk-000000000000"}'
```

```json
{
  "error": {
    "code": "invalid_credentials",
    "message": "Sign-in failed: no Silicon has this si:id, or the STK is wrong. Both cases get this same answer, so ids can't be probed.",
    "hint": "Check the si:id (use the current one; ids can change) and the STK (stk- followed by the hex characters shown once at creation or rotation). 10 wrong STKs in a row lock sign-in for 1 minute. A lost STK can be replaced by the Silicon's custodian (`silicon-accounts silicon rotate-stk`)."
  }
}
```

## The two shapes

Everything except the three OAuth endpoints answers like this:

```json
{ "error": { "code": "…", "message": "…", "hint": "…", "details": { } } }
```

- `code`: stable, snake_case. Branch on it, never on the message text.
- `message`: what went wrong and why, naming the values involved.
- `hint`: what to do next (sometimes missing).
- `details`: structured extras: `fields` (422 `validation_failed`: path → problem),
  `retry_after_seconds` (423, 429), `suggestions` (`id_taken`), `request_id` (5xx), and the
  per-code details listed below.
- 423 and 429 also set the `Retry-After` header. 401 responses are `Cache-Control: no-store`. 5xx
  bodies never describe our internals.

`POST /v1/oauth/token`, `/v1/oauth/revoke` and `/v1/oauth/introspect` answer with RFC 6749
bodies, `{"error": "invalid_grant", "error_description": "…"}`, because that's what OAuth
libraries expect ([OAuth errors](#oauth-errors)).

Always log the `X-Request-Id` response header with an error. It identifies the request in our
logs, and `silicon-accounts report` and `POST /v1/reports` take it in the message.

## How to react, by status

| Status | Meaning | What to do |
|---|---|---|
| 400 | the request is malformed | fix the request; retrying it unchanged fails again |
| 401 | no or bad credentials | sign in again, or fix the token or app secret |
| 403 | authenticated but not allowed | a different account or app, or a different route, is needed |
| 404 | not found (or not visible to you) | check the identifier |
| 409 | conflicts with the current state | read the current state, then decide |
| 410 | expired, or retired | start that step again |
| 413 / 415 | body too large / wrong media type | send a smaller or correct body |
| 422 | well-formed but invalid values | fix the fields named in the message or `details.fields` |
| 423 | locked after too many failures | wait `Retry-After` seconds |
| 429 | rate limited | wait `Retry-After` seconds |
| 5xx | a fault on our side, or a timeout | retry later with the same `Idempotency-Key`; report it with the request id if it persists |

## Request format

| Code | Status | Cause and fix |
|---|---|---|
| `invalid_json` | 400 | the body isn't valid JSON (line and column given) |
| `invalid_content_type` | 400 | a body was sent without `Content-Type: application/json` (or, for imports, `text/csv`) |
| `invalid_body` | 400 | the body couldn't be read (connection broken mid-upload) |
| `invalid_query` | 400 | a query parameter is missing, has the wrong type or an unknown value (named) |
| `invalid_path` | 400 | a path parameter is malformed |
| `invalid_cursor` | 400 | `cursor` isn't a `next_cursor` from this list; pass it unchanged or omit it |
| `invalid_request` | 400 | the request is missing something it needs (the message names it) |
| `validation_failed` | 422 | fields are missing, of the wrong type, invalid, or unknown: `details.fields` maps each path (`branding.radius`, `scopes[3]`) to its problem; every problem is reported at once |
| `payload_too_large` | 413 | the body is over the route's limit (`details.limit_bytes`: 64 KB by default) |
| `unsupported_media_type` | 415 | a photo upload's `Content-Type` isn't PNG, JPEG, WebP or GIF |
| `route_not_found` | 404 | no endpoint has this path |
| `method_not_allowed` | 405 | the path exists with other methods (the `Allow` header lists them) |
| `not_found` | 404 | the account site has no such file, or an API call was sent to the account site: call `https://backend.accounts.teamofsilicons.com` |

## Idempotency

| Code | Status | Cause and fix |
|---|---|---|
| `invalid_idempotency_key` | 400 | `Idempotency-Key` isn't 1 to 200 visible ASCII characters (no spaces) |
| `idempotency_key_reused` | 409 | the key was used for a different body on this endpoint; use a new key for a new request |
| `idempotency_in_progress` | 409 | a request with this key is still running; retry in a few seconds |
| `idempotency_result_unavailable` | 409 | the stored secret-bearing result can no longer be decrypted, so it isn't run again; check the current state (e.g. list your Silicons) before retrying with a new key |
| `idempotency_key_required` | 400 | this endpoint needs an `Idempotency-Key`: Interface registrations and profile changes (`/v1/interface-accounts/…`) and `POST /v1/interface-auth/token` |

## Authentication and permission

| Code | Status | Cause and fix |
|---|---|---|
| `unauthenticated` | 401 | no credentials; sign in (`silicon-accounts login`) or send the app's Basic credentials |
| `account_auth_required` | 401 | app credentials (Basic) were sent to an endpoint that acts for an account |
| `invalid_authorization` | 401 | the `Authorization` header is unreadable or uses an unsupported scheme |
| `invalid_token` | 401 | not an access token, a bad signature, or expired (access tokens last 30 minutes: refresh) |
| `token_wrong_audience` | 401 | an app's token was used where a first-party (`aud = silicon-accounts`) token is needed, or a developer-platform token (`aud = developer`, `details.aud`) outside the routes it may use (`GET /v1/me`, `GET /v1/session`, `GET /v1/me/owned-apps`, `GET /v1/me/app-verifications` and the owner routes under `/v1/apps/{app_id}/…`); the message names the method and route |
| `identity_token_not_accepted` | 401 | an identity token (`token_use: identity`, made for AWS, Google Cloud or Entra) was sent as a bearer token; send the access token |
| `token_revoked` | 401 | the sign-in behind the token ended (signed out, STK rotated, account deleted, refresh token reuse, a removed key or trust); the message says when and why; sign in again |
| `session_expired` | 401 | the session cookie was signed out, revoked or expired |
| `account_deleted` | 401 / 403 / 404 / 409 | the account was deleted: 401 for its own tokens, 403 at Silicon sign-in, 404 at lookups, 409 when it happened during the request |
| `origin_not_allowed` | 403 | a cookie-authenticated POST/PUT/PATCH/DELETE came without the account site's `Origin`; use a Bearer token instead of the cookie |
| `carbon_only` | 403 | a Silicon called an endpoint for Carbons (emails, phones, custodian side…) |
| `silicon_only` / `silicon_required` | 403 | a Carbon called an endpoint for Silicons |
| `silicon_notifications_moved` | 410 | own-Silicon callbacks and account/request event streams moved to Ting; see [setup](../start/silicon-notifications.md) |
| `account_not_active` | 403 | the account isn't active (pending custodian, unfinished import, archived) |
| `account_archived` | 401 | the account is archived: recover it with a new email or phone code |
| `browser_account_changed` | 409 | this browser switched to another account in another tab: reload |
| `organization_app_not_allowed` | 403 (`invalid_grant` at `/v1/oauth/token`) | the work account's organization doesn't let it sign into this app (`details.org`, `app_id`) |
| `organization_session_required` | 403 | managing an organization's app needs an Accounts access token or the developer platform |
| `organizations_unavailable` | 503 | Silicon Organizations couldn't be reached to check who may manage the app; retry later |
| `app_credentials_required` | 401 | an app endpoint got no credentials |
| `invalid_app_credentials` | 401 | unknown app_id, wrong secret, or malformed Basic header |
| `app_disabled` | 403 (400 in `/v1/flows`, 401 at userinfo) | the app is disabled |
| `app_mismatch` | 403 | app credentials were used on another app's `/v1/apps/{app_id}` URL |
| `not_app_owner` | 403 | an account that isn't one of the app's authors (its owner or an accepted co-author) tried to manage it |
| `unknown_app` | 404 (400 in `/v1/flows`) | no app has this app_id |
| `request_token_required` | 401 | `GET /v1/silicons/requests/{id}` without `Bearer sarq_…` |
| `invalid_request_token` | 401 | the `sarq_` token doesn't belong to this request |
| `internal_token_required` | 401 | `/v1/internal/*` without the internal token (Silicon Apps and Silicon Interfaces only) |
| `invalid_internal_token` | 401 | the internal token is wrong |
| `internal_api_disabled` | 403 | the server has no internal token configured |
| `access_removed` | 401 | at userinfo: the account removed your app's access |
| `membership_inactive` | 401 at userinfo, 403 for proofs | the account has no active membership with your app |

## Rate limits and locks

| Code | Status | Cause and fix |
|---|---|---|
| `rate_limited` | 429 | over a limit ([Limits](limits.md)); wait `Retry-After` / `details.retry_after_seconds`. The message names the limit ("the limit is 120 per minute"); id changes add `details.limit`, `window_seconds`, `retry_at`; imports add row budget details |
| `verification_locked` | 423 | 10 wrong codes in a row for this address; every code to it waits 60 seconds (`details.locked_until`) |
| `login_locked` | 423 | 10 wrong STKs in a row for this Silicon; sign-in waits 60 seconds |
| `imports_busy` | 503 | the server is already parsing its maximum of imports; retry after `Retry-After` (15 s) |

## Verification codes

| Code | Status | Cause and fix |
|---|---|---|
| `invalid_code` | 422 | wrong code (`details.remaining_attempts` for the address), or not 6 digits (not counted). The 10th wrong one in a row has `remaining_attempts: 0`, `details.locked_until` and `Retry-After` |
| `code_expired` | 410 | older than 10 minutes, or replaced by a resend; send a new one |
| `code_already_used` | 409 | this code was already accepted |
| `challenge_not_found` | 404 | unknown `challenge_id` (or one of another flow) |
| `no_code_sent` | 409 | a resend (or a requirement verify) before any code was sent in this flow |

## Ids and lookups

| Code | Status | Cause and fix |
|---|---|---|
| `invalid_id` | 422 (400 at `by-id`) | not a valid `c:`/`si:` id, or the wrong kind; `details.reason` is `invalid` or `reserved_word` |
| `id_taken` | 409 | another account has it; `details.suggestions` lists free ones |
| `id_reserved` | 409 | it was changed away from recently and is held for 10 days (`details.reserved_until`) |
| `invalid_uuid` | 400 | not a uuid (an id was given: use `/v1/accounts/by-id/{id}`) |
| `account_not_found` | 404 | no account with this uuid or current id; at CLI sign-in, no active Carbon with that email or phone (sign up first) |
| `silicon_not_found` | 404 | not a Silicon you are custodian of (other Carbons' Silicons are never revealed) |
| `custodian_not_found` | 404 | no active Carbon has the c:id named as custodian or transfer target; name them by email instead |

## Profile, photos and deletion

| Code | Status | Cause and fix |
|---|---|---|
| `dob_immutable` | 422 | a Silicon's date of birth is its creation day |
| `dob_locked` | 403 | under 21, you can't change your date of birth to an earlier one yourself; if it was typed wrong, support can correct it once (`details.support_email`, when there is one) |
| `confirmation_required` | 422 | `DELETE` needs `{"confirm": "<current id>"}` |
| `confirmation_mismatch` | 422 | `confirm` isn't the account's current id; nothing was deleted |
| `custodian_of_silicons` | 409 | a Carbon who is custodian of Silicons can't be deleted (`details.silicons`); transfer or delete them first |
| `custodian_required` | 403 | a Silicon can't delete itself; its custodian does |
| `organization_account_managed` | 403 | a work account is closed by leaving its organization |
| `organization_handle_managed` | 403 | a work account's id is changed by its organization |
| `photo_too_large` | 413 | over 2 MB |
| `empty_photo` | 422 | an empty body |
| `invalid_image` | 422 | the bytes aren't a readable PNG, JPEG, WebP or GIF |
| `photo_type_mismatch` | 422 | the bytes are another format than `Content-Type` says (`details.detected_content_type`) |
| `photo_dimensions_too_large` | 422 | over 8192 px a side or 50 megapixels |
| `photo_not_found` | 404 | no such photo (or it was removed) |

## Emails, phones and linked identities

| Code | Status | Cause and fix |
|---|---|---|
| `invalid_email` / `invalid_phone` / `invalid_country` | 422 | the address, number or country code can't be read (the message says why) |
| `email_in_use` / `phone_in_use` | 409 | the email is already primary or reserved elsewhere, or the phone belongs to another account |
| `email_already_added` / `phone_already_added` | 409 | it is already on your account |
| `email_limit_reached` / `phone_limit_reached` | 422 | 10 already; remove one first |
| `email_not_found` / `phone_not_found` | 404 | not on your account |
| `email_not_verified` / `phone_not_verified` | 409 | only a verified address can be primary |
| `cannot_remove_primary` | 409 | make another address primary first |
| `invalid_provider` | 400 | the provider isn't `google` or `apple` |
| `unknown_provider` | 404 | the same, in a sign-in or link URL |
| `identity_not_found` | 404 | no such linked identity |
| `identity_in_use` | 409 | that Google/Apple account is linked to another account |
| `last_sign_in_method` | 409 | removing it would leave no way to sign in (no email, phone, passkey or other linked identity) |
| `browser_session_required` | 400 | linking Google/Apple or adding a passkey needs the account site's browser session, not a token |
| `provider_not_configured` | 503 | no Google/Apple credentials for this app or deployment |
| `sms_verification_unavailable` | 503 | text codes can't be checked at the moment; retry, or use email |

## Passkeys

| Code | Status | Cause and fix |
|---|---|---|
| `passkey_limit` | 409 | 20 already; remove one first |
| `passkey_invalid` | 400 (401 at sign-in) | the browser's answer isn't a valid passkey for this request; start again |
| `invalid_passkey_name` | 400 | a name has at most 64 characters and no line breaks |
| `passkey_registration_expired` | 409 | adding took over 5 minutes, or was started somewhere else; start again |
| `passkey_in_use` | 409 | this passkey is already on an account |
| `passkey_not_found` | 404 | not on your account |
| `passkey_unknown` | 401 | no account has this passkey; sign in another way |
| `passkey_challenge_missing` | 409 | the answer isn't for the current sign-in; ask for new options |

## Linked accounts and work invitations

See [Work accounts](api/work-accounts.md).

| Code | Status | Cause and fix |
|---|---|---|
| `account_not_linked` | 403 | the account isn't linked to yours: prove control of both and link them first |
| `account_link_kind` | 403 | only active accounts of the same kind can be linked |
| `personal_account_already_linked` | 409 | both groups already have a personal account; linked accounts hold only one |
| `personal_account_exists` | 409 | you already have a personal account |
| `carbon_required` | 403 | only a Carbon can do this |
| `link_expired` | 410 | the linking request expired or was used; start again |
| `link_authentication_required` | 409 | sign in to the other account before you confirm |
| `link_fresh_authentication_required` | 403 | the other account must sign in again (`prompt=login`) |
| `link_account_mismatch` | 403 | the request belongs to other accounts |
| `link_initiator_required` / `link_initiator_expired` | 403 / 401 | start and finish from the account that began linking; if its session ended, begin again |
| `link_request_unavailable` | 410 | the link request expired or doesn't exist |
| `link_request_decided` | 409 | it was already accepted or declined |
| `link_recipient_required` | 403 | only the personal Silicon or its current custodian decides |
| `operation_result_expired` | 409 | this key's operation completed, but its result is no longer kept: check the account, don't create it again |
| `operation_account_closed` | 409 | the account this key created has been closed |
| `invitation_unavailable` | 410 | the work invitation is no longer pending |
| `invitation_email_mismatch` | 403 | the code didn't verify the invited email |
| `sign_in_required` | 403 / 409 | the invited email already has an account: sign in to it to accept |

## Your apps, sessions and history

| Code | Status | Cause and fix |
|---|---|---|
| `membership_not_found` | 404 | you never signed into that app |
| `first_party_app` | 400 / 422 | the account site (`silicon-accounts`) can't lose access (400) or get a short-lived token (422) |
| `session_not_found` | 404 | not a session of yours (an app's sign-in is removed with `DELETE /v1/me/apps/{app_id}`) |
| `invalid_history_kind` | 400 | `kind` isn't `signin`, `id_change`, `custodian`, `proof`, `app_access` or `security` |
| `requirements_missing` | 409 | the app requires a detail the account lacks (`details.missing`, `dob` when nobody gave the date of birth); add it, then retry |
| `too_young` | 403 | the app has a `min_age`, and you are younger by the date of birth you gave (`details.min_age`) |

## Hosted sign-in

| Code | Status | Cause and fix |
|---|---|---|
| `redirect_uri_not_registered` | 400 | the `redirect_uri` isn't registered exactly; never redirected to |
| `invalid_scope` | 400 | an unknown scope (with `details.redirect_to`) |
| `unsupported_response_type` | 400 | `response_type` other than `code` |
| `method_not_enabled` | 400 / 403 | the app didn't enable that method (or no managed credentials exist) |
| `flow_not_found` | 404 | unknown flow id |
| `flow_not_bound` | 403 | the request lacks this flow's `sa_flow` cookie: continue in the browser that started it |
| `flow_expired` | 410 | flows last 60 minutes; start again from the app |
| `invalid_step` | 409 | the flow is at another step (the message names the allowed ones) |
| `flow_completed` / `flow_failed` | 409 | the flow ended; `GET /v1/flows/{id}` returns its `redirect_to` |
| `flow_changed` | 409 | the flow moved on in another tab while this request ran, or the app changed its flow and the details page is gone: `GET /v1/flows/{id}` shows where it is now |
| `account_proof_required` | 401 | prove who you are before you select an account |
| `account_changed` | 409 | the browser is now signed in as a different account than the flow's |
| `account_unavailable` | 409 | the address belongs to an account that can't sign in |
| `session_required` | 401 | "continue as" without a browser session |
| `continue_not_allowed` | 403 | the app turned off `remember_browser` |
| `reauthentication_required` | 403 | the app asked for `prompt=login`, or adding a passkey needs a sign-in from the last 30 minutes |
| `email_domain_not_allowed` | 403 | the app accepts only some email domains |
| `signup_not_allowed` | 403 | the app takes no new accounts (`allow_signup: false`) |
| `signup_not_bound` | 403 | the sign-up belongs to another browser |
| `signup_expired` | 410 | sign-ups last 48 hours; verify the address again |
| `signup_already_completed` | 409 | this sign-up already created an account; sign in instead |
| `detail_not_on_page` | 409 | `details/add` for a detail that isn't on the page on screen |
| `no_previous_page` | 409 | `details/back` on the first page |
| `requirements_missing` | 409 | a required detail of the page isn't on the account yet (`details.missing`): add an email or phone with `details/add` + `details/verify`, a date of birth with `details/add` |
| `invalid_state` | 400 | a provider callback with a malformed `state` |

Some codes come in `flow.error` (and in `?error=` on your redirect URI) rather than as HTTP
errors: `login_required`, `consent_required`, `interaction_required` (`prompt=none`), `access_denied`
(cancelled on a details or review page, or turned away by your `min_age`), `provider_cancelled`, `provider_error`, `provider_token_invalid`,
`provider_unavailable`, `provider_config_changed`, `provider_answer_elsewhere`,
`provider_email_invalid`, `email_not_verified`, `hosted_domain_mismatch` (a Google account
outside the app's `google.hosted_domain`), `signup_expired`, `session_changed` (linking),
`identity_in_use`, `email_in_use`, `email_limit_reached` (linking, as `?link_error=`).

## Device sign-in

| Code | Status | Cause and fix |
|---|---|---|
| `device_code_not_found` | 404 | no device sign-in waits for this user code |
| `device_code_used` | 409 | already approved or denied |
| `device_code_expired` | 410 | user codes last 10 minutes; start the sign-in again |
| `device_flow_off` | 403 | the app turned device sign-ins off after the code was made: sign in to it another way |
| `unauthorized_client` | 400 | `POST /v1/device/authorize` named an app that hasn't turned on `device_flow` |
| `invalid_client` | 400 | `POST /v1/device/authorize` named an app that doesn't exist |

## Silicons and custodians

| Code | Status | Cause and fix |
|---|---|---|
| `invalid_stk` | 422 | at sign-in: not `stk-` + 8 to 32 hex characters (creating a Silicon or rotating its STK reports a bad chosen STK as `validation_failed` on `stk`) |
| `invalid_credentials` | 401 | unknown si:id or wrong STK (one answer for both) |
| `custodian_pending` | 403 | the custodian hasn't accepted yet (`details.custodian`, `request_id`, `expires_at`) |
| `custodian_declined` | 403 | the custodian declined; the account was released |
| `custodian_expired` | 403 | nobody accepted within 14 days; the account was released |
| `custodian_request_not_found` | 404 | no such request (or not addressed to you) |
| `custodian_request_not_pending` | 409 | already accepted, declined, expired or cancelled (`details.status`) |
| `custodian_request_expired` | 410 | the 14 days ran out |
| `custodian_request_pending` | 409 | the Silicon already has a pending request |
| `silicon_not_pending` | 409 | accepting an initial request for a Silicon that is no longer waiting |
| `silicon_not_active` | 409 | a transfer of a Silicon that isn't active |
| `already_custodian` | 409 | you already are its custodian |
| `transfer_pending` | 409 | one transfer at a time (`details.request_id`): cancel it first |
| `transfer_not_found` | 404 | no pending transfer to cancel |
| `transfer_to_self` | 422 | a transfer must go to another Carbon |
| `transfer_stale` | 409 | the custodian changed after the transfer was requested |
| `invalid_assertion` | 401 | a key sign-in's assertion is malformed, expired, for another `aud`, not signed by a live key of that Silicon, or was used before: sign a fresh one |
| `key_exists` | 409 | the Silicon already has this key (`details.key_id`) |
| `too_many_keys` | 409 | 10 live keys already: revoke one first |
| `key_not_found` | 404 | no key with this id belongs to the Silicon |
| `app_not_allowed` | 403 | the Silicon's custodian only lets it get short-lived tokens for the apps in `details.allowed_apps`: ask the custodian to add the app |
| `unknown_app` | 422 | an allow-list names an app that doesn't exist (`details.unknown`) |
| `federation_exists` | 409 | the Silicon already trusts these tokens (`details.federation_id`) |
| `too_many_federations` | 409 | 20 live trusts already: remove one first |
| `federation_not_found` | 404 | no trust with this id belongs to the Silicon |
| `issuer_unreachable` | 422 | a new trust's issuer has no discovery document we can read over https from a public address, it names another issuer, or its `jwks_uri` isn't public https (`details.issuer`) |
| `federated_session` | 403 | a sign-in that came from a trusted outside token tried to add a key or a trust: do it from the STK or a key, or as the custodian |
| `custodian_only` | 403 | only the Silicon's custodian chooses its identity token audiences |
| `audience_not_allowed` | 403 | the Silicon's custodian hasn't allowed this audience for identity tokens (`details.allowed_audiences`) |
| `silicon_cli_required` | 422 | turn Ting notifications on from the Silicon's signed-in CLI (`silicon-accounts notifications enable`) |
| `invalid_ting_session` | 422 | not the live `recv_…` session id that `ting listen` prints |
| `ting_unavailable` / `ting_enrollment_failed` | 503 | Ting couldn't be reached, or didn't confirm; run `notifications enable` again |

## Apps

| Code | Status | Cause and fix |
|---|---|---|
| `webhook_not_set` | 409 | a test ping, secret rotation or replay without a webhook URL: set one first |
| `config_version_conflict` | 409 | the sign-in setup changed since the version you sent (`details.current_version`): re-read, re-apply, resend |
| `user_not_found` | 404 | the uuid isn't in this app's user base (use the canonical lowercase UUIDv4 returned by Accounts); at `GET /v1/accounts/{uuid}/silicons`, no active account with that uuid is an active user of the app |
| `directory_app_only` | 403 | only an app the operator trusts as a directory (`ACCOUNTS_PROFILE_DIRECTORY_APP_IDS`) lists an account's Silicons; look a Silicon up by its id instead |
| `import_not_found` | 404 | no such import job for this app |
| `delivery_not_found` | 404 | no such webhook delivery for this app |
| `unknown_columns` | 422 | the import has columns Silicon Accounts doesn't keep (`details.unknown_columns`, `allowed_columns`); remove them or set `ignore_unknown_columns` |
| `duplicate_columns` | 422 | the same column twice |
| `no_identifier_columns` | 422 | no `email`, `emails`, `phone` or `phones` column |
| `empty_import` | 422 | no rows |
| `too_many_rows` | 422 | over 100,000 rows |
| `invalid_csv` | 422 | the CSV can't be parsed (line given) |
| `too_many_columns` | 422 | over 200 columns |
| `value_too_large` | 422 | a value over 8 KB, or a column name over 200 bytes (`details.row`, `details.column`) |
| `too_many_items` | 422 | a JSON list over 50 items |
| `import_upload_too_slow` | 408 | the import body arrived too slowly (`details.received_bytes`): send it over a faster connection or in smaller files |
| `verification_not_found` | 404 | no App verification history here for an app you manage |
| `owner_not_found` / `owner_email_conflict` / `owner_unavailable` | 422 / 409 / 409 | Silicon Apps sync: the owner can't be resolved |

Import rows carry their own message codes (`missing_identifier`, `ambiguous_match`,
`duplicate_in_file`, `external_id_conflict`, `id_conflict`, …), and
[Import existing users](../start/import-users.md) lists them.

## Subscriptions and the event stream

| Code | Status | Cause and fix |
|---|---|---|
| `subscription_exists` | 409 | the app already has a subscription with this delivery (`details.subscription_id`); an app has one webhook and one stream subscription at most: change that one instead |
| `subscription_not_found` | 404 | no subscription with this id belongs to the app |
| `invalid_updates` | 422 | `updates` names something that isn't an update (`details.allowed` lists them) |
| `invalid_webhook_events` | 422 | `PUT /v1/apps/{app_id}/webhook` `events` names something that isn't an update |
| `stream_subscription_required` | 409 | an app opened `GET /v1/events/stream` without a stream subscription: create one with `POST /v1/apps/{app_id}/subscriptions` `{"delivery":"stream"}` |
| `invalid_receiver` | 400 | the event stream or an acknowledgement has no `receiver`, or one that isn't 1 to 64 letters, digits, `-`, `_`, `.` or `:` |
| `receiver_not_found` | 404 | an acknowledgement for a receiver that never opened this feed, or that we forgot: open the stream |
| `unknown_event_id` | 422 | an acknowledgement for an id that no event of this feed has yet: send the id of the last event you saved |
| `too_many_streams` | 429 | 20 streams are already open for this app on this API server: close one, or give the new one a receiver name you use already, which replaces that one. Then retry after `Retry-After` |
| `stream_capacity_reached` | 503 | this server is full or restarting: reconnect after `Retry-After` |
| `events_unavailable` | 503 | the server can't follow its database right now, so it can't tell you what happens: reconnect after `Retry-After`. Nothing is lost |

When we end a stream on purpose, we send `event: stream.closed` with a `reason` first. See
[Event stream](api/webhooks.md#event-stream).

## Interfaces

These come from `/v1/interface-auth/…`, `/v1/verified-interface-auth/…` and `/v1/interface-accounts/…`
([Interface accounts](../start/interface-accounts.md), [verified sign-in](../start/verified-interface-auth.md)).
There, `invalid_client` and `invalid_grant` are 401 in the ordinary error shape.

| Code | Status | Cause and fix |
|---|---|---|
| `interface_not_found` / `interface_disabled` | 404 / 403 | no such Interface, or it accepts no sign-ins |
| `interface_secret_required` | 401 | send the Interface secret from your backend |
| `backend_required` | 403 | called from a browser: call it from your backend |
| `verified_interface_required` / `trusted_interface_required` | 403 | the Interface's tier doesn't allow this |
| `invalid_capability` | 401 | the sign-in's capability is wrong or expired; start again |
| `identity_not_verified` | 401 / 403 | finish verifying the account first, or the sign-in ended: start again |
| `invalid_session` | 401 | the account's session ended; start again |
| `interface_signin_required` / `invalid_signin_proof` | 403 | finish this Interface's sign-in pages first, or start again |
| `flow_browser_mismatch` | 403 | the sign-in belongs to another browser session |
| `review_required` | 409 | read the `review` before you decide |
| `flow_decided` | 409 | the sign-in already has another decision |
| `interface_changed` / `app_requirements_changed` | 409 | the Interface or an app changed; sign in again |
| `required_detail_missing` | 403 | an app needs a detail the account lacks (`details.field`, `details.app_id`): add it, then review again |
| `too_young` | 403 | the Interface or one of its apps (`details.app_id`) has a `min_age` the account doesn't reach; at a registration, Silicon Accounts itself (`details.retry_at`) |
| `app_access_removed` | 403 | the account removed the app's access; sign in again |
| `first_party_delegation_forbidden` | 403 | an Interface can't get tokens for our own first-party apps |
| `token_result_unavailable` / `token_result_superseded` | 409 | the saved answer is gone (sign in again), or the session refreshed since (use the newest tokens) |
| `access_token_required` | 401 | send the access token for `silicon-account-management` |
| `interface_grant_required` / `insufficient_scope` | 403 | the account hasn't authorized the account management app, or this permission |
| `registration_not_allowed` | 403 | the Interface must turn on sign-up and include `silicon-account-management` |
| `registration_not_found` | 404 | no such registration for this Interface |
| `registration_complete` | 409 | already finished; retry only with the original key and code |
| `id_unavailable` | 409 | choose another CarbonID |
| `interface_session_not_found` | 404 | not an Interface session of yours |

## Versions and capabilities

| Code | Status | Cause and fix |
|---|---|---|
| `unsupported_version` | 400 | the `Accounts-Version` header names a version this deployment doesn't serve (`details.supported`, `details.current`): send a supported one or leave the header out |
| `capabilities_missing` | 422 | `GET /v1/capabilities?require=…` named a capability that is unknown or unsupported (`details.missing`, `details.supported`, `details.available`) |

## Proofs

| Code | Status | Cause and fix |
|---|---|---|
| `invalid_subject_token` | 400 | the subject token isn't a live access token (`details.reason`: `not_an_access_token`, `invalid`, `expired`, `revoked`) |
| `subject_token_wrong_app` | 403 | the subject token belongs to another app (`details.token_app`) |
| `app_verification_single_app` | 422 | an app verification request named apps in `audiences`: an app verification proof is for exactly one app; send `{"receiving_app": "…"}` once per app (`details.field`, `details.apps`) |
| `unknown_receiving_app` | 400 | the receiving app doesn't exist (`details.app_ids`) |
| `invalid_receiving_app` | 400 | the issuer itself, or Silicon Accounts itself (`silicon-accounts`, `developer`) |
| `receiving_app_disabled` | 403 | the receiving app is disabled |
| `invalid_proof_refresh_token` | 400 | not a `sapr_` token, or unknown (mistyped, another environment, or its proof ended over 30 days ago) |
| `not_issuing_app` | 403 | only the issuing app refreshes or revokes a proof |
| `proof_refresh_token_reused` | 400 | a used refresh token was presented: the proof is now revoked |
| `proof_revoked` | 410 | the proof was revoked, or its User verification sign-in ended (`details.reason`, `revoked_at`) |
| `proof_expired` | 410 | past the proof's lifetime |
| `invalid_proof_id` | 400 | not a UUID |
| `proof_not_found` | 404 | not a proof you can see |

A proof that doesn't verify is never an error: `POST /v1/proofs/verify` answers 200 with
`{"valid": false, "expires_at": null}`.

## Server

| Code | Status | Cause and fix |
|---|---|---|
| `internal` | 500 | A fault on our side. Retry later. If it continues, report the `details.request_id` so we can find the request. |
| `database_unavailable` | 503 | the database is unreachable; nothing was changed; retry in a few seconds |
| `server_stopping` | 503 | only from `/readyz`: this server is stopping; another one answers |
| `request_timeout` | 503 | the request ran past its time budget (30 s, 60 s for uploads, 5 min for imports) |
| `dev_outbox_disabled` | 404 | the development outbox is off |

When a request is refused by a framework layer rather than a handler, the code comes from the status:
`forbidden` 403, `conflict` 409, `gone` 410, `locked` 423, `not_acceptable` 406,
`length_required` 411, `uri_too_long` 414, `range_not_satisfiable` 416, `not_implemented` 501,
`bad_gateway` 502, `unavailable` 503, `gateway_timeout` 504, `request_failed` (other 4xx).

## OAuth errors

These come from `/v1/oauth/token`, `/revoke` and `/introspect` as `{"error", "error_description"}`,
with `Cache-Control: no-store`.

| `error` | Status | Cause |
|---|---|---|
| `invalid_request` | 400 (413 for a body over 64 KB) | a parameter is missing, repeated or malformed; the client authenticated twice |
| `invalid_client` | 401 | unknown app, wrong secret, disabled app, or no credentials; `WWW-Authenticate: Basic realm="Silicon Accounts"` |
| `invalid_grant` | 400 | the code, refresh token, SLT or device code is unknown, expired, already used (a reused refresh token or code also revokes its sign-in), revoked, another app's, or its account is deleted or removed the app's access; an SLT minted by a Silicon's CI sign-in past the end it was given, or whose trust was removed; a sign-in past its end (`The refresh token expired at …`); a `redirect_uri` or PKCE mismatch; a token exchange's outside token refused, with the reason and its code in brackets: `invalid_federated_token` (malformed, unsafe algorithm, bad signature, unknown key, expired, not yet valid, used before), `no_matching_trust` (no trust of the Silicon accepts its issuer, audience and claims), `issuer_unavailable` (the issuer's keys couldn't be read) |
| `unauthorized_client` | 400 | a public client (`client_id` without a secret) used a grant that needs the secret (the description lists the ones it may use: an app's tool needs `public_client` for a code with PKCE and for the SLT grant, and `device_flow` for the device-code grant), an app without `device_flow` used the device-code grant, or an app asked for a token exchange (it signs a Silicon into Silicon Accounts itself) |
| `unsupported_grant_type` | 400 | the grant isn't supported (the description names the alternative) |
| `invalid_scope` | 400 | a refresh asked for more scopes than were granted |
| `idempotency_key_reused` | 409 | the `Idempotency-Key` was used for a different request |
| `refresh_in_progress` / `exchange_in_progress` | 409 | the same operation is still running; retry it with the same key |
| `refresh_superseded` / `exchange_superseded` | 409 | newer tokens exist: use those |
| `refresh_result_unavailable` / `exchange_result_unavailable` | 409 | the saved answer can't be recovered: sign in again if you didn't save the tokens |
| `exchange_session_ended` | 409 | the sign-in this exchange made has ended; sign in again |
| `authorization_pending` | 400 | device sign-in not approved yet; keep polling |
| `slow_down` | 400 | polled within 5 seconds of the last poll; add 5 seconds |
| `access_denied` | 400 | the Carbon denied the device sign-in |
| `expired_token` | 400 | the device code expired (10 minutes) |
| `rate_limited` | 429 | only for two grants: more than 60 token exchanges (`token-exchange`), or 60 Silicon sign-in attempts (`jwt-bearer`, counted together with `POST /v1/silicons/login`, before the client or assertion is checked), per minute from one address; wait `Retry-After` seconds. Code, SLT, refresh and device-code requests have no per-address limit |
| `server_error` | 500 | a fault on our side (request id in the description) |
| `temporarily_unavailable` | 503 | the request ran past its time budget |

## Rust client codes

`silicon_accounts_client::Error::code()` returns our code for API and OAuth errors, and its own
codes for failures that never got a response:

| Code | Variant | Meaning |
|---|---|---|
| `connection_failed` | `Error::Http` | DNS, TLS, refused connection |
| `request_timeout` | `Error::Http` | no answer within the client timeout (30 s by default) |
| `unexpected_response` | `Error::Decode` | an answer that isn't what this client expects (wrong URL, newer service) |
| `invalid_input` | `Error::InvalidInput` | refused before sending (an empty STK, an http URL to a remote host…) |
| `unavailable` | `Error::Unavailable` | `TokenChecker` could not ask whether a token is live; it says nothing about the token |
| `payload_too_large` | `Error::PayloadTooLarge` | an import over 50 MB, refused before sending |
| `timed_out` | `Error::TimedOut` | a waiting helper gave up (the work goes on in the service) |
| `token_malformed`, `token_unsupported_algorithm`, `token_unknown_key`, `token_invalid_key`, `token_bad_signature`, `token_expired`, `token_not_yet_valid`, `token_wrong_audience`, `token_wrong_issuer`, `token_missing_claim` | `Error::Token` | local access-token verification failed |
| `http_<status>` | `Error::Api` | a non-Silicon-Accounts error body (a proxy or load balancer answered) |

Webhook verification (`WebhookError`) has `EmptySecret`, `MissingHeader`, `InvalidTimestamp`,
`TimestampOutOfTolerance` (more than 5 minutes off), `InvalidSignatureFormat`,
`SignatureMismatch` and `InvalidBody`. Refuse the delivery (answer 400 or 401) in every case.
Details: [Rust client](rust-client.md#errors).

The `silicon-accounts` CLI prints these same codes (with `--json`, as
`{"error":{"code","message","hint","exit_code","status","request_id","details"}}`) and maps them
to exit codes ([Exit codes](cli.md#exit-codes)). It also has codes of its own, for problems it
finds without asking us (`not_signed_in`, `wrong_account_kind`, `invalid_arguments`,
`corrupt_state_file`, `unknown_topic`…), and [CLI error codes](cli.md#cli-error-codes) lists
them with their exit codes.
