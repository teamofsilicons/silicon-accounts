# silicon-accounts-account (`accounts_account`)

Last updated: 2026-12-26

## What this is

What a signed-in account can do with itself: name, photo, id, emails and phones, sign-in methods, connected apps,
sign-ins, history and deletion. It also answers "who is this account?" for apps, and holds the work accounts that Silicon
Organizations manages. The account site, the `silicon-accounts` tool, apps and Silicon Organizations call it.

## How it works

| Address | What it does |
|---|---|
| `GET /v1/ids/available`, `/v1/accounts/{uuid}`, `/v1/accounts/by-id/{id}`, `/v1/accounts/lookup`, `/v1/accounts/{uuid}/silicons` | look up an id, an account, or up to 100 at once |
| `/v1/me`, `/v1/me/id`, `/v1/me/photo`, `GET /v1/photos/{id}` | profile, id, photo, deletion |
| `/v1/me/emails…`, `/v1/me/phones…`, `/v1/me/identities…`, `/v1/me/passkeys…` | contacts and ways to sign in |
| `/v1/me/apps…`, `/v1/me/sessions…`, `GET /v1/me/history` | connected apps, sign-ins, one timeline |
| `/v1/me/linked-accounts…`, `POST /v1/me/personal-account` | link a personal and a work account and switch between them |
| `/v1/work-invitations/{ticket}…` | accept an invitation to an organization |
| `/v1/interface-accounts/me…` | profile, id and photo for an Interface acting for the account |
| `/v1/internal/organizations/…` | only for Silicon Organizations: create and manage work accounts |

A change, from start to end: the route in `src/lib.rs` calls its file (`profile.rs`, `contacts.rs`, `photos.rs` and so
on). The file checks the input, opens a transaction, locks the account's row, writes the change with the shared code in
`crates/core/src/repo/`, stores the events for apps in the same transaction, and answers with the new state. Every
minute a sweep in `src/lib.rs` deletes accounts whose 10 days of waiting are over, and old id reservations.

All routes are in [crates/server/openapi.json](../server/openapi.json).

## How to run and test it

It runs inside `accounts-api`; `scripts/dev.sh` starts everything. Tests:

```bash
scripts/dev-db.sh   # Postgres on 127.0.0.1:5444
CARGO_TARGET_DIR=target/account cargo test -p silicon-accounts-account
```

## Settings and addresses

Read in `crates/core/src/config.rs`, except the last one, which this crate reads itself:

- `ACCOUNTS_PUBLIC_URL`: the base of photo and invitation links.
- `ACCOUNTS_IRIS_BASE_URL`: the service that draws the default photo.
- `ACCOUNTS_PROFILE_DIRECTORY_APP_IDS`: the apps whose lookups also show names and photos, and that may list a Carbon's
  Silicons.
- `SILICON_TING_BACKEND_URL`: where notifications for linked accounts are sent.
- `SILICON_ORGANIZATIONS_URL`: the Silicon Organizations site; invitations may only lead back there.

## Where data is kept

In Postgres: `accounts`, `account_emails`, `account_phones`, `photos` (the image bytes too), `handle_reservations`,
`handle_history`, `account_links`, `account_link_requests`, `organization_projections` and `organization_invitations`.
History is read from `signin_history`, `audit_log` and the other history tables.

## Things that surprise people

- Deleting an account does not delete it at once. It is archived for 10 days, and signing in with a code brings it back.
  Apps hear about it only after the 10 days.
- One verified email may be on several accounts, as long as it is the primary address of only one.
- An old id stays reserved for its account for 10 days. An account can change its id 5 times in 24 hours.
- An app that looks up an account sees its uuid, id, kind and status. Names and photos come with a
  sign-in, except for the few apps in `ACCOUNTS_PROFILE_DIRECTORY_APP_IDS`.
- A Silicon cannot delete itself. Its custodian does that (see `crates/silicons`).

## Details

Built on `accounts_core` (see `crates/core/README.md`); the server merges `accounts_account::router()`
and starts `accounts_account::spawn_background(state)`: every minute it deletes the Carbons archived
more than 10 days ago and the id reservations that ended over a day ago.

Auth: **session** = the `sa_session` cookie (mutations need an allowed `Origin`) or
`Authorization: Bearer <access token with aud=silicon-accounts>`. **app** = `Authorization: Basic
base64(app_id:app_secret)`. Errors use the standard body `{"error":{"code","message","hint","details"}}`.
Timestamps are RFC 3339 UTC with milliseconds. Lists are `{"items":[…],"next_cursor":…}`
(`?limit=1..200&cursor=`).

### Lookups

| route | auth | response |
|---|---|---|
| `GET /v1/ids/available?id=c:saket` | public, 120/min per IP (429 `rate_limited`) | `{"id","available","reason":"taken"\|"reserved"\|"reserved_word"\|"invalid"\|null,"message","reclaimable","suggestions":[…]}`; `suggestions` holds up to 3 free ids close to the one asked for (empty when it is available or has no prefix); with a session, an id reserved for the caller is `available:true, reclaimable:true`; a custodian adds `&for=<uuid or si:id>` of one of its Silicons to ask for that Silicon (an id reserved for it is `available:true, reclaimable:true`, and the message names the Silicon; another Carbon's Silicon → 404 `silicon_not_found`; no session → 401 `unauthenticated`; a blank `for` is ignored); invalid ids are a 200 answer; missing `id` → 400 `invalid_query` |
| `GET /v1/accounts/{uuid}` | app or session; 600 per minute per app or per account, all lookup routes together (429 `rate_limited`) | session: AccountSummary `{"uuid","kind","id","display_name","pfp_url","status"}`; Silicons add `"custodian": AccountSummary\|null`. app: the public identity only, `{"uuid","kind","id","status"}`; Silicons add `"custodian": {"uuid","id"}\|null` (no display name or photo: an account shares those with an app by signing in to it and takes them back by removing its access, so apps read them from their user base, `GET /v1/apps/{app_id}/users/{uuid}`; only the apps in `ACCOUNTS_PROFILE_DIRECTORY_APP_IDS` also get `display_name` and `pfp_url` of active accounts here). 400 `invalid_uuid` (the hint points to by-id when given an id), 404 `account_not_found`, 404 `account_deleted` |
| `GET /v1/accounts/by-id/{id}` | app or session; same limit | same view; current ids only. 400 `invalid_id`, 404 `account_not_found` (hint says when the id was released recently) |
| `POST /v1/accounts/lookup` | app or session; same limit, each entry counts | `{"accounts":[…]}`, 1 to 100 uuids and ids (else 422 `validation_failed`) → `{"items":[{"query","account"}\|{"query","error"}]}` in the same order; each entry as the single lookup answers it, from at most four queries for the whole list (`src/lookup.rs`) |
| `GET /v1/accounts/{uuid}/silicons` | an app in `ACCOUNTS_PROFILE_DIRECTORY_APP_IDS` (403 `directory_app_only`); same limit | the Silicons of one of that app's own active members, a page at a time, each as its lookup answers |

### Profile and id (`session`, Carbons and Silicons)

- `GET /v1/me` → Me (core `MeView`: Carbon `emails`, `phones`, `identities` (with `subject`),
  `custodian_of`; Silicon `custodian`, `webhook_url`, `stk_rotated_at`).
- `PATCH /v1/me` `{"display_name"?,"timezone"?,"dob"?,"pfp_url"?}` → Me. Only real changes are
  written; `version` bumps; member apps (live memberships with a webhook) get `account.updated`
  with only the changed fields their granted scopes can see (apps that can see none are
  skipped); a Silicon hears about it through Ting (`silicon.updated`). `"pfp_url": null` = default photo.
  A new `pfp_url` on this service must be the caller's own upload, written exactly as
  `POST /v1/me/photo` returned it: `{PUBLIC_URL}/v1/photos/{photo_id}` with a lowercase id and
  no query string, `#fragment` or extra path. Any other spelling is a 422 whose message gives
  the exact URL. Sending back the current `pfp_url` unchanged is always accepted, even when it
  isn't the caller's upload (a Silicon whose custodian set its photo). The check is core's
  `repo::photos::check_usable`, run under the account's row lock, so a photo can't be pruned
  between the check and the update. Every bad
  field is reported at once: 422 `validation_failed` with `details.fields` (fields that live
  elsewhere, like `id` or `email`, say which endpoint to use). A Silicon's dob: 422
  `dob_immutable` (sending the current value is fine). Accepts `Idempotency-Key`.
- `POST /v1/me/id` `{"id":"c:new"}` (bare handle → the account's prefix) → Me. Old id reserved
  10 days for this account; reclaiming one's own reserved id removes that reservation. Apps get
  `account.id_changed`, a Silicon `silicon.id_changed` through Ting. At most 5 id changes per account in any
  24 hours (`ID_CHANGES_PER_DAY`, enforced by core's `accounts::change_id` for every caller, so
  `POST /v1/me/silicons/{uuid}/id` shares it), counting every change of the account's id by
  anyone (a Silicon's custodian too) and reclaims. Asking for the current id again is a no-op and always
  allowed. Over the limit: 429 `rate_limited` with `Retry-After` and `details.limit`,
  `details.window_seconds`, `details.retry_at`. This bounds the reserved ids one account can
  hold (at most 50) and the webhooks it can cause. 422 `invalid_id` (`details.reason`), 409
  `id_taken` (`details.suggestions`), 409 `id_reserved` (`details.reserved_until`). Accepts
  `Idempotency-Key`.

### Photos

- `POST /v1/me/photo` — (the reading rules live in core's `photo_upload`, shared with a custodian's
  `POST /v1/me/silicons/{uuid}/photo` and the sign-up page's `POST /v1/flows/{id}/signup/photo`)
  raw image body, `Content-Type` image/png, image/jpeg (also image/jpg),
  image/webp or image/gif, at most 2 MB (2 097 152 bytes). The bytes must be that format
  (checked by signature) and at most 8192 px a side / 50 megapixels. → **201**
  `{"pfp_url":"{PUBLIC_URL}/v1/photos/{photo_id}","photo":{"id","content_type","bytes","width","height"},"me":Me}`.
  Apps get `account.updated` (`pfp_url`). Older uploads of the account are deleted (core's
  `repo::photos::prune`), except
  those another account that isn't deleted still shows. That is a Silicon its custodian gave the
  photo to, even after the Silicon was transferred; such an upload goes at the uploader's next
  photo change once nobody shows it. 20 uploads per account per hour. Errors: 415
  `unsupported_media_type`, 413 `photo_too_large`, 422 `empty_photo` / `invalid_image` /
  `photo_type_mismatch` (`details.detected_content_type`) / `photo_dimensions_too_large`.
  Accepts `Idempotency-Key`. **The route reads the body itself; a server-wide body limit must
  let at least 2 MB through on this route.**
- `DELETE /v1/me/photo` → Me, back to `{IRIS}/pfp/{carbon|silicon}?id={uuid}`; uploads nobody
  else shows are deleted.
- `GET /v1/photos/{id}` — public. Stored type, `Cache-Control: public, max-age=31536000,
  immutable`, `ETag` (304 on `If-None-Match`, which only checks that the photo still exists and
  never reads its bytes), `X-Content-Type-Options: nosniff`, `Content-Security-Policy:
  default-src 'none'; sandbox`, `Cross-Origin-Resource-Policy: cross-origin`. 404
  `photo_not_found` (also for a revalidation of a removed photo).

### Emails and phones (`session`, Carbons only — Silicons get 403 `carbon_only`)

| route | response |
|---|---|
| `GET /v1/me/emails` | `{"items":[{"email","is_primary","verified_at","verified_via","created_at"}],"next_cursor":null}` (primary first) |
| `POST /v1/me/emails` `{"email"}` | **201** `{"challenge_id","channel":"email","destination","expires_at","resend_available_at"}` — a 6-digit code (purpose `add_email`) goes to the address. 409 `email_in_use` / `email_already_added`, 422 `email_limit_reached` (10) / `invalid_email`, 429 `rate_limited` (10 codes per address per 10 minutes; and every add attempt counts before any 409/422 answer: 20 per account per 10 minutes for emails and phones together, `CONTACT_ADDS_PER_ACCOUNT`, and 30 per client IP per 10 minutes, `CONTACT_ADDS_PER_IP`, so `email_in_use` can't be used to check addresses without limit). Accepts `Idempotency-Key` |
| `POST /v1/me/emails/verify` `{"challenge_id","code"}` | the updated list. 422 `invalid_code` (`details.remaining_attempts`), 423 `verification_locked`, 410 `code_expired`, 409 `code_already_used`, 404 `challenge_not_found`, 409 `email_in_use` if someone proved it first, 409 `account_deleted` if the account was deleted while the request was in flight (nothing is added). Wrong codes count **per address** (core's `otp::verify`), together with every sign-in code and every other account's add code to the same address: 10 wrong in a row lock the address for 60 s, so adding someone else's address never buys more guesses than signing in with it. Accepts `Idempotency-Key` |
| `POST /v1/me/emails/{email}/primary` | the updated list. 404 `email_not_found`, 409 `email_not_verified` |
| `DELETE /v1/me/emails/{email}` | the updated list. 409 `cannot_remove_primary`, 404 `email_not_found` |

An email may be on several accounts as a secondary address. `email_in_use` means that it would become this account's
primary while it already is another account's primary, or that an unfinished import or an archived account holds it
(core's `contacts::check_other_owner`). A phone number belongs to one account.

Phones: the same under `/v1/me/phones` with `{"phone","country"?}` (E.164, or a local number
with an ISO country), purpose `add_phone`, errors `phone_*` / `invalid_phone` /
`invalid_country`. A new primary (including the first one added), or an unverified (imported)
primary that gets verified (apps see `email_verified` / `phone_verified` change), bumps
`version` and sends `account.updated` (`email` / `phone`) to apps holding that scope.

### Identities, apps, sessions

- `GET /v1/me/identities` (Carbon) → `{"items":[{"provider","subject","email","created_at","last_used_at"}],"next_cursor":null}`.
  Connecting one from the account site is the auth crate's `POST /v1/me/identities/{provider}`
  (a browser round trip through Google or Apple that also adds the provider's verified email).
- `DELETE /v1/me/identities/{provider}/{subject}` → 204. 400 `invalid_provider`, 404
  `identity_not_found`, 409 `last_sign_in_method` (no email, phone or passkey left to sign in with).
- Passkeys (`src/passkeys.rs`; the WebAuthn checks are `accounts_core::webauthn`): `GET /v1/me/passkeys`;
  `POST /v1/me/passkeys/options` (account site session, signed in within 30 minutes) → creation options, one open
  registration per account for five minutes; `POST /v1/me/passkeys` `{credential, name?}` → 201; `PATCH` `{name}` and
  `DELETE /v1/me/passkeys/{id}` (409 `last_sign_in_method`). `GET /v1/me` lists them in `passkeys`.
- `GET /v1/me/apps?status=active|access_removed|imported&limit&cursor` → items
  `{"app":{"app_id","name","logo_url","logo_dark_url","homepage_url"},"membership_id","status","source","granted_scopes","first_signed_in_at","last_signed_in_at","access_removed_at","active_sessions","last_active_at"}` (`last_active_at`: the later of the last sign-in and the app's last token refresh),
  most recently used first; the first-party apps (`silicon-accounts`: the account site and CLI;
  `developer`: the developer platform) are not listed.
- `DELETE /v1/me/apps/{app_id}` → 204: the app's token families for the account and the User verification
  proofs it issued about the account are revoked, the membership becomes `access_removed`, the
  app gets `membership.access_removed`. Repeating it does nothing (no second webhook). 404
  `membership_not_found`, 400 `first_party_app` for `silicon-accounts` and `developer` (Silicon
  Accounts' own apps hold sessions, not access: the hint points to `DELETE /v1/me/sessions/{id}`).
- `GET /v1/me/sessions?limit&cursor` → items `{"id","kind":"browser"|"cli"|"developer","label","origin","ip","user_agent","created_at","last_seen_at","expires_at","current"}`
  (browser sessions, live `aud=silicon-accounts` token families as `cli` and live `aud=developer` ones
  as `developer`, labelled "Silicon Developer (developers.teamofsilicons.com)"), newest first. A browser session's
  `label` describes its user agent the way sign-in history does (`sessions::describe_user_agent`):
  "Safari on macOS" for a browser (only a `Mozilla/…` or `Opera/…` agent is ever called one, "A
  browser" when it isn't recognized), "silicon-accounts CLI 0.1.0" for the CLI
  (`accounts-cli/<v> silicon-accounts-client/<v>`), "Silicon Accounts Rust package 0.1.0" for
  the package (after the program's own product when it names one: "dm 2.0 (Silicon Accounts Rust
  package 0.1.0)"), any other program by its product ("curl 8.4.0"), else "An unknown client".
- `DELETE /v1/me/sessions/{id}` → 204; revoking the calling cookie session also clears the
  cookie. 404 `session_not_found` (unknown, another account's, or another app's sign-in).

### History

`GET /v1/me/history?kind=signin|id_change|custodian|proof|app_access|security&limit&cursor` →
items `{"id","kind","at","title","detail","app":AppSummary|null,"meta":{…}}`, newest first,
stable keyset pagination. Sources: `signin_history` (signin), `handle_history` (id_change),
`custodian_history` (custodian), `proof_families` User verification proofs about the account, issued and
revoked (proof), `memberships` first sign-in and imports (app_access), and `audit_log` rows
with `account_uuid` = the account: actions `membership.*`, `consent.*`, `app_access.*` →
app_access; actions containing `custodian` or `transfer` → custodian; everything else →
security. To avoid duplicates, audit actions `proof.*`, `account.id.*`, `silicon.id.*` and
custodian/transfer actions ending in `.accepted` are not shown. Audit rows that another actor
wrote into the account's history (a custodian's action on its Silicon, a Silicon naming this
Carbon as custodian, an app, the service) show `meta.ip: null` and mask email addresses and
phone numbers in `meta.details`; only the account's own actions show their IP; a row written by
another account adds `By c:…` to `detail`. Every audit row about a Silicon (target `silicon`)
names it in its title by its current si:id (or the id the row recorded once it was deleted):
"STK of si:scout rotated", "Webhook of si:scout set" (detail "Events go to https://…"),
"Profile of si:scout updated", "New profile photo for si:scout", "Transfer of si:scout to c:x
requested", "Custodian request of si:scout declined"…, and carries the Silicon's AccountSummary
in `meta.silicon`. 400 `invalid_history_kind`, 400 `invalid_cursor`.

Titles and details are sentences, never codes. A sign-in's detail is `from {ip} · {client}`
(the client as for sessions above). A revoked proof's detail says why in the Proofs page's words:
"Revoked by you", "Revoked by DM", "Revoked by DM's owner", "Revoked because its refresh token
was used twice, which can mean it leaked", "Ended when your sign-in at DM ended", "Ended when
you removed DM's access"; only an unknown reason falls back to "Revoked by … (reason)". Audit
actions written by other crates have titles of their own (`history::other_entry`), for example
`contact.added` (auth's requirement step) → "Phone number added while signing in to DM" (with
the address when the entry records it as `details.email` / `details.phone`), `identity.linked`
→ "Google account connected", `session.created` → "New CLI sign-in", `device.approved` →
"Approved a terminal sign-in", `signin.locked` → "Too many wrong codes for s***@example.com",
`oauth.refresh_reuse_detected` → "Sign-in at DM ended"; an action nobody mapped yet shows its
code in words. Sign-outs are named as what was signed out: `account.session.revoked` (Settings)
→ "A browser session was signed out", "A CLI sign-in was signed out" or "A developer site
sign-in was signed out" (detail "Silicon Developer (developers.teamofsilicons.com)"), and
`oauth.token_revoked` of a first-party sign-in → "Signed out of a CLI sign-in" (the family's
label as detail, never the internal `code:…` marker) or "Signed out of the developer site".

### Deleting the account

`DELETE /v1/me` `{"confirm":"c:saket"}` (Carbons; case-insensitive, bare handle accepted) → 204
(+ cookie cleared for cookie sessions). 422 `confirmation_required` / `confirmation_mismatch`;
409 `custodian_of_silicons` (`details.silicons`: AccountSummary list) while custodian of any
non-deleted Silicon; Silicons get 403 `custodian_required` (their custodian deletes them). The
account is archived first (core's `accounts::archive_account`): status `archived`, sessions and
token families (`account_archived`) revoked, an `account_archived` email to the verified primary
email, everything else kept and no app told. A sign-in code to one of its verified emails or
phones in the hosted flow restores it (`accounts::restore_archived`, audit `account.restored`).
After `ARCHIVE_DAYS` (10) the minute sweep (`delete_archived_accounts`, audit `account.deleted`
by `system`) runs core's `accounts::delete_account`, in one transaction: status `deleted`, CarbonID released at the end of the ten-day recovery period, emails/phones/identities removed, sessions, token families and User verification proofs revoked,
pending custodian requests cancelled, `pfp_url` reset and the uploads no other account shows
deleted, the apps' imported personal data about the account dropped (`imported_profile`; their
`external_id` stays), `account.deleted` to every live member app. A second `DELETE /v1/me`
already in flight waits for the first and answers 204 without doing anything, so the email goes
out once. If the id changed while the request waited, it answers 422
`confirmation_mismatch` and nothing is deleted. Self-created Silicons still waiting for this
Carbon to accept are released (id free at once), with the event `silicon.custodian.declined`
`{uuid,id,request_id,custodian,decided_at,reason:"custodian_account_deleted",released:true}`
(core's `events::silicon_custodian_declined`, the payload the silicons crate records) and the
`silicon.custodian_request.closed` audit entry. A waiting Silicon that attached an anonymous Ting session
to its request gets a short hint there to read the request again; nothing goes to a webhook. The
`account.deleted` audit entry lists `released_silicons` and `deleted_photos`.

### Work accounts and linked accounts

A work account is an account that belongs to an organization in Silicon Organizations. Its roles and teams stay there;
here is only the account and the policy it must follow (`src/organizations.rs`, `src/work_invitations.rs`).

- `/v1/internal/organizations/…` (app auth, only the `silicon-organizations` app; others get 403
  `organizations_service_required`): `actor` and `linked-accounts` check a token of the person acting, `{org}` stores an
  organization's name and logo, `{org}/accounts` creates a work account, `{org}/accounts/{uuid}/policy` sets its policy,
  `{org}/accounts/{uuid}/{action}` acts on one (state, link requests, notifications), `{org}/invitations` and
  `{org}/mail` send mail, `events` lists what happened to work accounts.
- `GET /v1/me/linked-accounts` lists the accounts linked to the caller; `requests`, `link`, `link/start` and
  `link/complete` make a link; `switch` signs the browser in to a linked account; `POST /v1/me/personal-account` makes a
  personal account for somebody who only has a work account.
- `GET /v1/work-invitations/{ticket}` shows an invitation; `/email-code` sends a code to the invited address and
  `/verify` checks it, without making a personal account.

### Interfaces

`GET` and `PATCH /v1/interface-accounts/me`, `POST …/me/id` and `POST …/me/photo` do the same as the `/v1/me` routes for
an Interface. They accept only a token made for the account management app (core's `InterfaceGrant`).
