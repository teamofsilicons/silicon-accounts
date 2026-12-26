---
title: Account endpoints
description: Look up any account by uuid or id, and manage your own profile, id, photo, emails and phones, linked identities, apps, sessions, history and deletion.
kind: informative
order: 63
related:
  - reference/api.md
  - learn/accounts.md
  - learn/ids-and-uuids.md
  - start/cli.md
  - reference/errors.md
  - reference/limits.md
---

# Account endpoints

Two kinds of endpoint live here. The lookups find any account by its uuid or its public id. `/v1/me` and the routes under it read and change your own account.

The `/v1/me` routes need **account** authentication: a first-party Bearer token with `aud = silicon-accounts`, or the account site's session cookie. A token your app got for a user doesn't work here. [Accounts](../../learn/accounts.md) and [IDs and UUIDs](../../learn/ids-and-uuids.md) explain the account model.

Here you read your own account:

```sh
curl -s "$SILICON_ACCOUNTS_BACKEND_URL/v1/me" -H "Authorization: Bearer $TOKEN"
```

```json
{
  "uuid": "6667d4b4-7c57-45de-b2c3-94185db3e175",
  "kind": "carbon",
  "id": "c:saket",
  "display_name": "Saket",
  "pfp_url": "https://iris.teamofsilicons.com/pfp/carbon?id=6667d4b4-7c57-45de-b2c3-94185db3e175",
  "dob": "2008-10-07",
  "timezone": "UTC",
  "status": "active",
  "created_at": "2026-10-07T02:31:52.122Z",
  "updated_at": "2026-10-07T02:31:52.122Z",
  "version": 1,
  "emails": [
    { "email": "saket@example.com", "is_primary": true, "verified_at": "2026-10-07T02:31:52.122Z", "verified_via": "code" }
  ],
  "phones": [],
  "identities": [],
  "custodian_of": 0
}
```

## Shapes

**Me** (`GET /v1/me`): `uuid` (permanent), `kind` (`carbon` | `silicon`), `id` (`c:…` / `si:…`,
null once deleted), `display_name`, `pfp_url`, `dob`, `timezone`, `status` (`active`,
`unclaimed`, `pending_custodian`, `archived`, `deleted`), `created_at`, `updated_at` and `version` (it bumps
on every change apps can see).

- Carbons add `emails` (`email`, `is_primary`, `verified_at`, `verified_via`: `code`, `google`
  or `apple`), `phones` (`phone`, `is_primary`, `verified_at`; a phone is only ever verified by
  code, and `GET /v1/me/phones` also lists `verified_via` and `created_at`), `identities` (linked
  Google/Apple accounts) and `custodian_of` (how many Silicons they are custodian of).
- Silicons add `custodian` (an account summary or null), `webhook_url` and `stk_rotated_at`.

**Account summary** (lookups, custodians, lists): `uuid`, `kind`, `id`, `display_name`,
`pfp_url`, `status`. A looked-up Silicon adds `custodian` (an app's lookup has neither name nor photo, and its `custodian` is `{uuid, id}`).

## `GET /v1/ids/available`

Can this id be taken? Public, 120 requests per minute per IP. `?id=` is the full id with its
prefix. An invalid id isn't an error: you get a normal 200 with `reason: "invalid"` and a message
saying exactly why.

```sh
curl -s "$SILICON_ACCOUNTS_BACKEND_URL/v1/ids/available?id=c:saket"
```

```json
{
  "id": "c:saket",
  "available": false,
  "reason": "taken",
  "message": "c:saket is taken by another account.",
  "reclaimable": false,
  "suggestions": ["c:saket-2", "c:saket-3", "c:saket-4"]
}
```

| `reason` | Meaning |
|---|---|
| `null` | available |
| `taken` | another account has it |
| `reserved` | it was changed away from in the last 10 days and is held for its previous owner (the message says until when) |
| `reserved_word` | a word nobody may use (`admin`, …) |
| `invalid` | not a valid id: no prefix, too short or long, a character outside `a-z 0-9 - _` |

`suggestions` holds up to three free ids close to the one you asked for. It is empty when the id
is available, or when it has no prefix. When you are signed in, an id reserved for **you** is
`available: true, reclaimable: true`.

A custodian adds `&for=<uuid or si:id>` to ask for one of its Silicons. Here the Silicon `8559a06f-4c3b-4480-ade8-fde4f7428bba`
was renamed from `si:scout` to `si:scout-two`, and its custodian asks whether it can take
`si:scout` back:

```sh
curl -s "$SILICON_ACCOUNTS_BACKEND_URL/v1/ids/available?id=si:scout&for=8559a06f-4c3b-4480-ade8-fde4f7428bba" -H "Authorization: Bearer $CARBON_TOKEN"
```

```json
{
  "id": "si:scout",
  "available": true,
  "reason": null,
  "message": "si:scout was an id of si:scout-two; it is reserved for si:scout-two until 2026-10-17T02:34:34.926Z and you can take it back for it.",
  "reclaimable": true,
  "suggestions": []
}
```

Errors: 400 `invalid_query` (no `id`), 401 `unauthenticated` (`for` without a session), 404
`silicon_not_found` (`for` names a Silicon you aren't custodian of), 429 `rate_limited`.

## `GET /v1/accounts/{uuid}` and `GET /v1/accounts/by-id/{id}`

The current public identity of an account. **app or account**. All lookup routes together allow 600
lookups per minute per app or per account. To look up many accounts, use
[`POST /v1/accounts/lookup`](#post-v1accountslookup). New account UUIDs are canonical UUIDv4 values; the
limit bounds directory scraping and resource use. `by-id` matches current public ids only.
Retired short UUIDs do not resolve after the coordinated migration.

A signed-in Carbon or Silicon gets the account summary, and for a Silicon its custodian's
summary too:

```sh
curl -s "$SILICON_ACCOUNTS_BACKEND_URL/v1/accounts/8559a06f-4c3b-4480-ade8-fde4f7428bba" -H "Authorization: Bearer $TOKEN"
```

```json
{
  "uuid": "8559a06f-4c3b-4480-ade8-fde4f7428bba",
  "kind": "silicon",
  "id": "si:scout",
  "display_name": "Scout",
  "pfp_url": "https://iris.teamofsilicons.com/pfp/silicon?id=8559a06f-4c3b-4480-ade8-fde4f7428bba",
  "status": "active",
  "custodian": {
    "uuid": "4143123f-b494-481c-adbf-c14b14cfccc0", "kind": "carbon", "id": "c:ada", "display_name": "Ada King",
    "pfp_url": "https://iris.teamofsilicons.com/pfp/carbon?id=4143123f-b494-481c-adbf-c14b14cfccc0", "status": "active"
  }
}
```

By default, an app gets only the public identity, and a Silicon's custodian as `{uuid, id}`, the way apps
see a custodian everywhere. A display name and photo are details an account shares by signing in
to your app, so read them from your [user base](apps.md#get-v1appsapp_idusersuuid):

```sh
curl -s "$SILICON_ACCOUNTS_BACKEND_URL/v1/accounts/8559a06f-4c3b-4480-ade8-fde4f7428bba" -u "$APP_ID:$APP_SECRET"
```

```json
{ "uuid": "8559a06f-4c3b-4480-ade8-fde4f7428bba", "kind": "silicon", "id": "si:scout", "status": "active", "custodian": { "uuid": "4143123f-b494-481c-adbf-c14b14cfccc0", "id": "c:ada" } }
```

An operator can explicitly authorize a trusted directory app with
`ACCOUNTS_PROFILE_DIRECTORY_APP_IDS` (empty by default; production enables `silicon-contacts` and
`silicon-payments`).
Its authenticated app lookup also includes `display_name` and `pfp_url` for active accounts
with an active `silicon-accounts` registration and `profile` scope. The target need not have
signed into the directory app. This directory permission is separate from an app sign-in
grant, so removing a Contacts sign-in does not hide the basic directory identity. It grants
no email, phone, birthday, timezone, sessions, or first-party account authority. Custodians
still appear only as `{uuid, id}`. Ordinary apps retain the response and consent rules above.

For a self-created Silicon still waiting for its custodian to accept, `custodian` is `null` in
both views.

Errors: 400 `invalid_uuid` (an id was given; the hint points to `by-id`), 400 `invalid_id`, 404
`account_not_found` (for `by-id`, the hint says when the id was released recently), 404
`account_deleted` (with when), 401 `unauthenticated`, 429 `rate_limited`.

## `POST /v1/accounts/lookup`

Up to 100 accounts in one call, by uuid or current id, mixed. **app or account**.

```sh
curl -s "$SILICON_ACCOUNTS_BACKEND_URL/v1/accounts/lookup" -u "$APP_ID:$APP_SECRET" -H "Content-Type: application/json" \
  -d '{"accounts": ["00000000-0000-4000-8000-000000005101", "c:example-only", "00000000-0000-4000-8000-00000000dead"]}'
```

```json
{
  "items": [
    {
      "query": "00000000-0000-4000-8000-000000005101",
      "account": {
        "uuid": "00000000-0000-4000-8000-000000005101", "kind": "silicon", "id": "si:example-only", "status": "active",
        "custodian": { "uuid": "00000000-0000-4000-8000-00000000c001", "id": "c:example-only" }
      }
    },
    {
      "query": "c:example-only",
      "account": { "uuid": "00000000-0000-4000-8000-00000000c001", "kind": "carbon", "id": "c:example-only", "status": "active" }
    },
    {
      "query": "00000000-0000-4000-8000-00000000dead",
      "error": {
        "code": "account_not_found",
        "message": "No account has the uuid '00000000-0000-4000-8000-00000000dead'.",
        "hint": "uuids are case-sensitive; check the value, or look the account up by its id with GET /v1/accounts/by-id/{id}."
      }
    }
  ]
}
```

- The answers are in the order of your entries. `query` is the entry as you sent it, and next to it is either
  `account` or `error`.
- Each entry is answered as the single lookup above answers you: the same fields, the same rules and the same error
  codes (`invalid_uuid`, `invalid_id`, `account_not_found`, `account_deleted`). One broken entry doesn't fail the
  others.
- Every entry counts as one of your 600 lookups per minute, also a repeated or broken one. If fewer are left than your
  list needs, the whole call is 429 `rate_limited` and nothing is counted: wait `Retry-After` seconds, or send a
  shorter list.
- The call changes nothing, so you can safely send it again.

Errors for the whole call: 422 `validation_failed` (an empty list, more than 100 entries, or not a list of texts), 400
`invalid_json`, 401 `unauthenticated` or `invalid_app_credentials`, 429 `rate_limited`.

## `GET /v1/accounts/{uuid}/silicons`

The Silicons one of your users is custodian of. **app**, and only an app the operator trusts as
a directory (`ACCOUNTS_PROFILE_DIRECTORY_APP_IDS`; production enables `silicon-contacts` and
`silicon-payments`). An account's Silicons are not part of its public identity, so the list is
answered only for an active account with an active membership at your app: it signed in to your
app and has not removed its access.

The list is the custodian's own (`GET /v1/me/silicons`), oldest first, in pages (`limit`,
`cursor`). Each item is what your lookup of that Silicon answers. One call counts as one lookup.

```sh
curl -s "$SILICON_ACCOUNTS_BACKEND_URL/v1/accounts/4143123f-b494-481c-adbf-c14b14cfccc0/silicons" -u "$APP_ID:$APP_SECRET"
```

```json
{
  "items": [
    {
      "uuid": "8559a06f-4c3b-4480-ade8-fde4f7428bba", "kind": "silicon", "id": "si:scout", "status": "active",
      "display_name": "Scout", "pfp_url": "https://iris.teamofsilicons.com/pfp/silicon?id=8559a06f-4c3b-4480-ade8-fde4f7428bba",
      "custodian": { "uuid": "4143123f-b494-481c-adbf-c14b14cfccc0", "id": "c:ada" }
    }
  ],
  "next_cursor": null
}
```

Errors: 403 `directory_app_only` (your app is not a trusted directory), 404 `user_not_found` (no
active account with that uuid is an active user of your app), 400 `invalid_cursor`, 401
`app_credentials_required` or `invalid_app_credentials`, 429 `rate_limited`.

## `GET /v1/me`

The full account (Me, above). Works for Carbons and Silicons.

## `PATCH /v1/me`

Change your `display_name`, `timezone`, `dob` (Carbons only) or `pfp_url`. **Idempotent.** Only
real changes are written, and they bump `version`. Apps that can see a changed field get
`account.updated` with just those fields, and a Silicon's own webhook gets `silicon.updated`.

| Field | Rule |
|---|---|
| `display_name` | 1 to 100 characters after trimming, no control characters |
| `timezone` | an IANA timezone (`Asia/Kolkata`); case is normalized |
| `dob` | `YYYY-MM-DD`, in the past, not before 1900-01-01. A Silicon's dob is the day it was created: 422 `dob_immutable` (sending the current value is fine) |
| `pfp_url` | an https URL (at most 2048 characters), your own upload written exactly as `POST /v1/me/photo` returned it, or `null` for the default photo |

**200** Me. Every bad field is reported at once, so you can fix them all in one go:

```json
{
  "error": {
    "code": "validation_failed",
    "message": "Invalid fields: display_name: The display name is empty; it must be 1 to 100 characters.; dob: The date of birth 1800-01-01 is before 1900-01-01.; email: emails are managed with POST /v1/me/emails (add, then verify the code), POST /v1/me/emails/{email}/primary and DELETE /v1/me/emails/{email}; and 1 more.",
    "hint": "Fix the fields listed in details.fields and send the request again.",
    "details": {
      "fields": {
        "display_name": "The display name is empty; it must be 1 to 100 characters.",
        "dob": "The date of birth 1800-01-01 is before 1900-01-01.",
        "email": "emails are managed with POST /v1/me/emails (add, then verify the code), POST /v1/me/emails/{email}/primary and DELETE /v1/me/emails/{email}",
        "timezone": "'Mars/Base' is not an IANA timezone; use a tz identifier like Asia/Kolkata, America/New_York or UTC."
      }
    }
  }
}
```

## `POST /v1/me/id`

Change your own id. Send `{"id": "c:ada-king"}` (a bare handle gets your prefix).
**Idempotent.** **200** Me.

- Your old id is reserved for you for 10 days. Nobody else can take it, and you can take it
  back, which ends the reservation.
- Every app you signed into gets `account.id_changed`, and a Silicon's own webhook gets
  `silicon.id_changed`. Apps key on the uuid, so nothing breaks.
- At most 5 id changes per account in any 24 hours. Reclaims and a custodian's changes count;
  asking for the current id again is a free no-op. Over it you get 429 `rate_limited` with
  `details.limit`, `details.window_seconds` and `details.retry_at`.

Errors: 422 `invalid_id` (`details.reason`), 409 `id_taken` (`details.suggestions`), 409
`id_reserved` (`details.reserved_until`), 429 `rate_limited`.

```json
{
  "error": {
    "code": "id_reserved",
    "message": "c:ada-king was released recently and is reserved for its previous owner until 2026-10-17T02:35:21.100Z.",
    "hint": "Pick another id, or wait until the reservation ends.",
    "details": { "reserved_until": "2026-10-17T02:35:21.100Z" }
  }
}
```

## `POST /v1/me/photo`

Upload a profile photo. The body is the raw image with its `Content-Type`: `image/png`,
`image/jpeg` (also `image/jpg`), `image/webp` or `image/gif`. **Idempotent.**

- At most 2 MB (2,097,152 bytes), 8192 px a side and 50 megapixels. The bytes must really be the
  format the `Content-Type` names.
- 20 uploads per account per hour.

```sh
curl -s -X POST "$SILICON_ACCOUNTS_BACKEND_URL/v1/me/photo" -H "Authorization: Bearer $TOKEN" \
  -H 'Content-Type: image/png' --data-binary @photo.png
```

**201**:

```json
{
  "pfp_url": "https://backend.accounts.teamofsilicons.com/v1/photos/01a11437-b512-76e4-ae95-3378b29e547e",
  "photo": {
    "id": "01a11437-b512-76e4-ae95-3378b29e547e",
    "content_type": "image/png",
    "bytes": 179,
    "width": 64,
    "height": 64
  },
  "me": { "uuid": "4143123f-b494-481c-adbf-c14b14cfccc0", "pfp_url": "https://backend.accounts.teamofsilicons.com/v1/photos/01a11437-…", "…": "…" }
}
```

Apps that see `profile` get `account.updated` (`pfp_url`). We delete your older uploads, unless
another account still shows one (a Silicon whose custodian gave it the photo). Errors: 415
`unsupported_media_type`, 413 `photo_too_large`, 422 `empty_photo`, `invalid_image`,
`photo_type_mismatch` (`details.detected_content_type`), `photo_dimensions_too_large`, 429
`rate_limited`.

```json
{
  "error": {
    "code": "photo_type_mismatch",
    "message": "The body is a PNG image, but Content-Type says image/jpeg.",
    "hint": "Send it with Content-Type: image/png.",
    "details": { "detected_content_type": "image/png" }
  }
}
```

## `DELETE /v1/me/photo`

Goes back to the default photo, which Iris draws from the uuid. **200** Me.

## `GET /v1/photos/{id}`

Public. The uploaded image, with `Cache-Control: public, max-age=31536000, immutable`, an `ETag`
(304 on `If-None-Match`), `Content-Security-Policy: default-src 'none'; sandbox`,
`Cross-Origin-Resource-Policy: cross-origin` and `X-Content-Type-Options: nosniff`. 404
`photo_not_found`.

## Emails and phones

**account (Carbon)**. Silicons have no email or phone (403 `carbon_only`). A Carbon has at most 10
emails and 10 phone numbers. Each account can choose one primary of each kind. An email can be primary on one account and verified as secondary on others. Email sign-in selects its verified primary account or its sole verified owner. Multiple secondary claims without a verified primary require another sign-in contact. A phone number belongs to one account.

### `GET /v1/me/emails` and `GET /v1/me/phones`

```json
{
  "items": [
    { "email": "ada.work@example.test", "is_primary": true, "verified_at": "2026-10-07T02:35:26.539Z", "verified_via": "code", "created_at": "2026-10-07T02:35:26.539Z" },
    { "email": "ada@example.test", "is_primary": false, "verified_at": "2026-10-07T02:32:51.018Z", "verified_via": "code", "created_at": "2026-10-07T02:32:51.018Z" }
  ],
  "next_cursor": null
}
```

The primary comes first. Phones have `phone` (E.164) instead of `email`.

### `POST /v1/me/emails` and `POST /v1/me/phones`

Send `{"email": "ada.work@example.test"}` or `{"phone": "98765 43210", "country": "IN"}`, and we
send a 6-digit code (purpose `add_email` / `add_phone`). **Idempotent.** **201**:

```json
{
  "challenge_id": "01a11437-6c90-71b9-9c41-ca133b9f6e51",
  "channel": "phone",
  "destination": "+919876543210",
  "expires_at": "2026-10-07T02:45:39.022Z",
  "resend_available_at": "2026-10-07T02:36:09.022Z"
}
```

Errors: 409 `email_in_use` / `phone_in_use` (another account has it), 409 `email_already_added`
/ `phone_already_added`, 422 `email_limit_reached` / `phone_limit_reached` (10 already), 422
`invalid_email`, `invalid_phone`, `invalid_country`, 429 `rate_limited`. Every add attempt counts
toward the limit (20 per account and 30 per IP per 10 minutes) before any 409 or 422, so nobody
can use this endpoint to test which addresses have accounts.

### `POST /v1/me/emails/verify` and `POST /v1/me/phones/verify`

`{"challenge_id": "…", "code": "123456"}`. **Idempotent.** **200** the updated list. The first
address of its kind becomes the primary, and a new primary bumps `version` and sends
`account.updated` (`email` / `phone`) to apps with that scope.

Errors: 422 `invalid_code` (`details.remaining_attempts`), 423 `verification_locked`, 410
`code_expired`, 409 `code_already_used`, 404 `challenge_not_found`, 409 `email_in_use` /
`phone_in_use` (someone proved it first), 409 `account_deleted`. Wrong codes count per address,
together with every sign-in code sent to it: 10 in a row lock the address for 60 seconds.

### `POST /v1/me/emails/{email}/primary` and `POST /v1/me/phones/{phone}/primary`

Makes a verified address the primary. **200** the updated list. Errors: 404 `email_not_found` /
`phone_not_found`, 409 `email_not_verified` / `phone_not_verified`.

### `DELETE /v1/me/emails/{email}` and `DELETE /v1/me/phones/{phone}`

**200** the updated list. You can't remove the primary, so make another one primary first (409
`cannot_remove_primary`). 404 `email_not_found` / `phone_not_found`.

## Linked identities

### `GET /v1/me/identities`

**account (Carbon).** The Google and Apple accounts linked to this account:

```json
{
  "items": [
    {
      "provider": "google",
      "subject": "197493376868068930444",
      "email": "ada.google@example.test",
      "created_at": "2026-10-07T02:43:19.686Z",
      "last_used_at": "2026-10-07T02:43:19.686Z"
    }
  ],
  "next_cursor": null
}
```

Linking happens in the browser: [`POST /v1/me/identities/{provider}`](sign-in.md#post-v1meidentitiesprovider).

### `DELETE /v1/me/identities/{provider}/{subject}`

**204.** Errors: 400 `invalid_provider`, 404 `identity_not_found`, 409 `last_sign_in_method`
(no email, phone or passkey would be left to sign in with).

## Passkeys

A Carbon adds passkeys on the account site and signs in with them on any hosted sign-in page
(`POST /v1/flows/{id}/passkey`). They are WebAuthn discoverable credentials for the Silicon
Accounts site (no attestation; ES256, EdDSA or RS256). `GET /v1/me` lists them in `passkeys`.

### `GET /v1/me/passkeys`

```json
{
  "items": [
    { "id": "019a8d6e-5b1c-7f3a-9c2d-4e8f1a2b3c4d", "name": "iCloud Keychain on macOS", "backed_up": true,
      "created_at": "2026-11-23T10:15:00.000Z", "last_used_at": null }
  ],
  "next_cursor": null
}
```

### `POST /v1/me/passkeys/options`

Starts adding one: the `PublicKeyCredentialCreationOptionsJSON` for
`navigator.credentials.create()`, with your passkeys already added excluded. Open for five
minutes; a newer one replaces it. The account site's session only (400
`browser_session_required` with an access token), signed in within the last 30 minutes (403
`reauthentication_required`: sign in again with `prompt=login`). 409 `passkey_limit` at 20.

### `POST /v1/me/passkeys`

`{"credential": PublicKeyCredential.toJSON(), "name"?}` → **201** with the passkey. `name` is up to
64 characters (default `Passkey`). Errors: 400 `passkey_invalid` (another origin, another
challenge, a key we don't take), 409 `passkey_registration_expired` (none open, or used: each
registration is used once, even when refused), 409 `passkey_in_use` (on an account already), 400
`invalid_passkey_name`.

### `PATCH /v1/me/passkeys/{id}`

`{"name"}` → the passkey. 404 `passkey_not_found`.

### `DELETE /v1/me/passkeys/{id}`

**204.** 404 `passkey_not_found`; 409 `last_sign_in_method` when it is the only way left to
sign in. Every change is in your history (`account.passkey.added`, `.renamed`, `.removed`).

## Apps you signed into

### `GET /v1/me/apps`

The apps you signed into, most recently used first. Filter with
`?status=active|access_removed|imported`; paginated. The account site itself isn't listed.

```json
{
  "items": [
    {
      "app": { "app_id": "briefcase", "name": "Briefcase", "logo_url": "data:image/svg+xml;base64,…", "logo_dark_url": "data:image/svg+xml;base64,…", "homepage_url": "http://127.0.0.1:8593/briefcase/" },
      "membership_id": "briefcase:8559a06f-4c3b-4480-ade8-fde4f7428bba",
      "status": "active",
      "source": "slt",
      "granted_scopes": ["profile", "timezone"],
      "first_signed_in_at": "2026-10-07T02:33:57.696Z",
      "last_signed_in_at": "2026-10-07T02:53:55.928Z",
      "access_removed_at": null,
      "active_sessions": 1,
      "last_active_at": "2026-10-09T08:12:40.511Z"
    }
  ],
  "next_cursor": null
}
```

`source` is `signin` (the hosted pages), `slt` (a short-lived token) or `import`.

### `DELETE /v1/me/apps/{app_id}`

Removes an app's access. **204.** We revoke the app's tokens for you and the User verification
proofs it issued about you, the membership becomes `access_removed`, and the app gets
`membership.access_removed`. Repeating it does nothing more. Signing into the app again restores
the membership. Errors: 404 `membership_not_found`, 400 `first_party_app` (the account site
can't lose access; revoke its sessions instead).

## Sessions

### `GET /v1/me/sessions`

Everywhere you are signed in: browser sessions, live first-party sign-ins (CLI, Silicon login,
device flow) and sign-ins to the developer platform (developers.teamofsilicons.com), newest
first.

```json
{
  "items": [
    {
      "id": "01a11437-10a5-7215-b68c-22d59b673762",
      "kind": "cli",
      "label": "ada laptop",
      "origin": "cli_code",
      "ip": "127.0.0.1",
      "user_agent": "curl/8.7.1",
      "created_at": "2026-10-07T02:35:15.492Z",
      "last_seen_at": "2026-10-07T02:35:15.492Z",
      "expires_at": "2029-03-25T02:35:15.492Z",
      "current": true
    },
    {
      "id": "01a11434-dc55-749b-ade3-86876993bf97",
      "kind": "browser",
      "label": "curl",
      "origin": null,
      "ip": "127.0.0.1",
      "user_agent": "curl/8.7.1",
      "created_at": "2026-10-07T02:32:51.018Z",
      "last_seen_at": "2026-10-07T02:32:51.018Z",
      "expires_at": "2029-03-25T02:32:51.018Z",
      "current": false
    }
  ],
  "next_cursor": null
}
```

`kind` is `browser`, `cli` or `developer` (a developer-platform sign-in, labelled "Silicon
Developer (developers.teamofsilicons.com)"). `origin` for CLI sign-ins is `cli_code`, `device` or
`silicon_login`. `current` marks the session making the request.

### `DELETE /v1/me/sessions/{id}`

**204.** That browser, CLI or developer-platform sign-in is signed out at once: a revoked cookie
answers 401 `session_expired`, and a revoked token 401 `token_revoked`. Revoking the session whose
cookie made the call also clears the cookie. 404 `session_not_found` for an unknown session,
another account's, or an app's sign-in (you remove apps with `DELETE /v1/me/apps/{app_id}`).

## `GET /v1/me/history`

Everything that happened to the account, newest first. Filter with
`?kind=signin|id_change|custodian|proof|app_access|security`; paginated.

```json
{
  "items": [
    {
      "id": "audit:53",
      "kind": "security",
      "at": "2026-10-07T02:35:39.078Z",
      "title": "Phone number +919876543210 added",
      "detail": null,
      "app": null,
      "meta": {
        "action": "account.phone.added",
        "actor_id": "4143123f-b494-481c-adbf-c14b14cfccc0",
        "actor_kind": "account",
        "details": { "phone": "+919876543210", "primary": true },
        "ip": "127.0.0.1",
        "target_id": "4143123f-b494-481c-adbf-c14b14cfccc0",
        "target_kind": "account"
      }
    }
  ],
  "next_cursor": "WzE3OTEzNDA1MjY1Mzk2MzcsImEiLCI1MCJd"
}
```

A sign-in row (`kind: "signin"`) names the app and the method, with `meta.method` and
`meta.outcome`: for example `Signed in to Briefcase with a short-lived token` (method `slt`), or
`Signed in to Notes with a short-lived token, exchanged by the app's public client` (method
`slt_public_client`, when the app's own tool exchanged it with its `client_id` alone).

Rows written by someone else (a custodian acting on its Silicon, an app, or the service itself)
show `meta.ip: null`, mask email addresses and phone numbers, and add `By c:…` to `detail`. Rows
about a Silicon name it by its current si:id and carry it in `meta.silicon`. Errors: 400
`invalid_history_kind`, 400 `invalid_cursor`.

## `DELETE /v1/me`

Deletes your account. **account (Carbon).** Send `{"confirm": "c:ada"}` with your current id
(case and the prefix don't matter). **204**, and a cookie session's cookie is cleared.

The account is archived first: it becomes `archived`, every session and sign-in is revoked, and
its primary email is told when it will be deleted. Its id, emails, phones, linked identities and
memberships stay, and apps are told nothing. Signing in again with an email or phone code
(`POST /v1/flows/{id}/verify`) within 10 days makes it `active` again. Otherwise, 10 days later,
it is deleted in one step:

- the account becomes `deleted` and releases the CarbonID held since the deletion request;
- emails, phones and linked identities are removed;
- every session, sign-in and User verification proof about it is revoked;
- the photo goes back to the default;
- apps lose the personal data they imported about it;
- every app it signed into gets `account.deleted`.

Self-created Silicons still waiting for you to accept are released and told
(`silicon.custodian.declined`, reason `custodian_account_deleted`).

Errors: 409 `custodian_of_silicons` while you are custodian of any Silicon (`details.silicons`
lists them). Every Silicon must have a custodian, so transfer or delete each one first. Also 422
`confirmation_required` / `confirmation_mismatch`, and 403 `custodian_required` for a Silicon
(its custodian deletes it with `DELETE /v1/me/silicons/{uuid}`).

```json
{
  "error": {
    "code": "custodian_of_silicons",
    "message": "c:ada is the custodian of 2 Silicon(s) (si:scout, si:herald), and every Silicon must always have a custodian, so the account can't be deleted yet.",
    "hint": "Transfer each Silicon to another Carbon (POST /v1/me/silicons/{uuid}/transfer, accepted by them) or delete it (DELETE /v1/me/silicons/{uuid}), then delete the account.",
    "details": {
      "silicons": [
        { "uuid": "8559a06f-4c3b-4480-ade8-fde4f7428bba", "kind": "silicon", "id": "si:scout", "display_name": "Scout the Second", "pfp_url": "https://iris.teamofsilicons.com/pfp/silicon?id=8559a06f-4c3b-4480-ade8-fde4f7428bba", "status": "active" },
        { "uuid": "2c39a4d8-922c-45cb-bf06-102061d9af0c", "kind": "silicon", "id": "si:herald", "display_name": "Herald", "pfp_url": "https://iris.teamofsilicons.com/pfp/silicon?id=2c39a4d8-922c-45cb-bf06-102061d9af0c", "status": "active" }
      ]
    }
  }
}
```

After deletion, every token of the account answers 401 `token_revoked` (`account_deleted`).
