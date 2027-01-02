---
title: Create and manage accounts from an interface
description: Register a Carbon in your interface and let a signed-in user read or edit their Silicon Accounts profile with their permission.
kind: instructive
order: 85
---

# Create and manage accounts from an interface

Open your interface in Silicon Developer, add `silicon-account-management` on its own line under **App IDs**, and save. If you configure the interface with the API, include that ID in `app_ids`. All API calls below go to `https://backend.accounts.teamofsilicons.com`; only the page `/interface-authorize` is on `https://accounts.teamofsilicons.com`. Registration runs on your backend. Profile operations use the account's own grant to your interface. Both are available to ordinary registered interfaces.

## Register a new Carbon

Send the Interface secret from your backend in `Authorization: Bearer <interface-secret>`. Keep the secret off the browser. Enable sign-up in your Interface configuration. Send a fresh random `Idempotency-Key` for each operation and reuse it only to retry the same request.

1. Call `POST /v1/interface-accounts/{interface_id}/registrations` with one email or one phone number. You can include a CarbonID, display name, timezone and date of birth (`dob`, `YYYY-MM-DD`). Ask for the date yourself and send what the Carbon typed, never a guess: without `dob` the account is marked as never having given one (`dob_given: false`). Supply an international phone number or a national number and a two-letter `country`. Interfaces with an email-domain restriction must use an allowed email.
2. Ask the user for the six-digit code Accounts sent to that destination. It expires after ten minutes. A successful start returns HTTP 201 and a masked destination.
3. Call `POST /v1/interface-accounts/{interface_id}/registrations/{registration_id}/complete` with its own idempotency key and `{"code":"123456"}`. The first completion returns HTTP 201 with the account summary. Repeating the same key and code returns the same account with HTTP 200 while the registration receipt is retained. Expired challenges are cleaned up after one day.

Example start request and response:

```json
{"email":"ada@example.com","display_name":"Ada","id":"c:ada","timezone":"Europe/London"}
```

```json
{"registration_id":"b29e0f85-f397-4944-8832-56b56b141c89","destination":"a***@example.com","expires_at":"2026-11-18T12:10:00.000Z"}
```

An existing primary email or a reserved account cannot be claimed through registration. After creation, send the user through your normal hosted interface authorization flow to establish a session. Registration returns profile information only.

## Read or configure the current profile

1. Send the user to `https://accounts.teamofsilicons.com/interface-authorize` with `interface_id`, the registered `redirect_uri`, a random `state`, `code_challenge` and `code_challenge_method=S256`. Keep the PKCE verifier in the initiating session. The user approves the Accounts profile app and chooses optional permissions on the hosted consent page.
2. At your callback, check the returned state. Exchange the authorization code at `POST /v1/interface-auth/token` with `grant_type: "authorization_code"`, `interface_id`, the same `redirect_uri`, `code` and `code_verifier`. Confidential clients also send their client secret from their backend.
3. Read `apps["silicon-account-management"].access_token` from the response. Send it in `Authorization: Bearer <access-token>` for the calls below. Browser clients can use these profile routes across origins with `credentials: "omit"`.

| Method and path | Permitted operation | Required scope |
| --- | --- | --- |
| `GET /v1/interface-accounts/me` | Read the current user's UUID, CarbonID, display name, photo and granted details | `profile` |
| `PATCH /v1/interface-accounts/me` | Change display name or photo URL, or reset the photo with `null` | `account_profile.write` |
| `PATCH /v1/interface-accounts/me` | Change `dob` or `timezone` | `account_profile.write` and the matching `dob` or `timezone` grant |
| `POST /v1/interface-accounts/me/id` | Change a personal CarbonID under the usual handle availability and rate limits | `account_profile.write` |
| `POST /v1/interface-accounts/me/photo` | Upload a profile image as the raw request body | `account_profile.write` |

`dob` always comes with `dob_given`: `false` means nobody gave the date and it is made up, so count no age from it. A `dob` you send alone in a PATCH counts as the user's own answer. Under 21 it can't be moved to an earlier date (HTTP 403 `dob_locked`); [Accounts](../learn/accounts.md#date-of-birth) has the rule.

Read the primary email or phone only when the user grants `email` or `phone`. Fields outside the grant are omitted. Use the returned immutable `uuid` to identify the account after a handle change. All writes require an `Idempotency-Key`.

For example, send `{"display_name":"Ada Lovelace","timezone":"Europe/London"}` to the PATCH endpoint. A successful update returns HTTP 204. Read the profile again to obtain the persisted values. To rename the CarbonID send `{"id":"c:ada-lovelace"}`. Organization-managed handles follow their organization's policy. Photo uploads use PNG, JPEG, WebP or GIF with a 2 MiB limit and return HTTP 201 with `pfp_url`.

## Ask for a date of birth, or an age

Your Interface's sign-in configuration takes the same settings as an app's. To get the date of birth of everybody who signs in, and to let in only who is old enough:

```json
{"required_fields": ["email", "dob"], "min_age": 18}
```

`min_age` is 1 to 21, or `null` for any age, and needs `dob` in `required_fields`. Our pages do the asking, so your Interface changes nothing but this. To give the question a page of its own, add a `flow` with a step for `dob` ([Flows](sign-in-config.md#flows)). `GET /v1/interface-auth/{interface_id}/info` doesn't show these settings.

**At a sign-in:**

- Somebody who never gave a date is asked for it. Whoever approved your Interface before sees only this new question.
- Somebody younger than `min_age` is turned away on our page. Your callback gets `error=access_denied` with your `state`, as when somebody declines. You don't learn that it was their age, and no session exists.
- Everybody else comes back as before, with `dob` and `dob_given: true` in `account` of the token response. Every refresh has them too, and so has `GET /v1/interface-accounts/me`. For that no extra permission is needed; changing the date still takes the `dob` grant.

**For sessions that exist when you switch it on:**

- They go on. Requiring `dob`, or setting or raising `min_age`, counts from the next sign-in.
- They don't get the date: `dob` and `dob_given` are missing from their `account`, because these users never agreed to share it. Read a missing field as "not known", and ask in your own pages if you have to know now.
- One exception: when the user did give a date to Silicon Accounts and is younger than `min_age` by it, the session ends at its next refresh (`invalid_grant`). So does a session whose user corrects their date to one below the age.
- Any other change of the sign-in configuration ends a session at its next refresh, as always.

An app in your `app_ids` can have a `min_age` and require `dob` too. Then our consent page asks for the date, or turns the user away for that app.

## Check or end an Interface session

Both calls take `{"interface_id":"…","refresh_token":"sifr_…"}` as JSON. Confidential clients add `client_secret` and call from their backend; public clients may call from a registered browser origin.

| Method and path | Answer |
| --- | --- |
| `POST /v1/interface-auth/introspect` | `{"active":true,"interface_id","session_id","expires_at","account":{"uuid","id","kind","display_name"}}` while the token is the session's current refresh token and its approved access stands. Otherwise only `{"active":false}` |
| `POST /v1/interface-auth/revoke` | `{"revoked":true}`, also for an unknown token. Ends the session and every app sign-in it issued |

`GET /v1/interface-auth/{interface_id}/info` needs no credentials. It returns the Interface's `interface_id`, `name`, `logo_url` and `branding`, or HTTP 404 `interface_not_found`.

`POST /v1/interface-auth/flows` and `POST /v1/interface-auth/flows/{flow}/decision` belong to our own sign-in page and need its browser session. Interfaces don't call them.

The user can end your sessions too, on the account site. Your next refresh then fails, and the user signs in again.

## Create and manage the user's Silicons

An interface that sets up Silicons for its users can do it with the same access token, when the user turns on the optional permission `silicons.manage` ("Create and manage your Silicons") on the consent page. It is off unless they choose it. The user becomes the custodian of every Silicon created this way, exactly as if they had created it on the account site.

Call these from your backend. They are closed to browsers on other origins, because the answers carry Silicon keys.

| Method and path | Permitted operation | Required scope |
| --- | --- | --- |
| `GET /v1/interface-accounts/me/silicons` | List the Silicons the user is custodian of. Paginated with `limit` and `cursor` | `silicons.manage` |
| `POST /v1/interface-accounts/me/silicons` | Create a Silicon. Send `{"id":"si:scout","display_name":"Scout"}`, with an optional `timezone` | `silicons.manage` |
| `GET /v1/interface-accounts/me/silicons/{uuid}` | Read one Silicon. `{uuid}` also accepts its current `si:` id | `silicons.manage` |
| `PATCH /v1/interface-accounts/me/silicons/{uuid}` | Change its display name, timezone or photo URL | `silicons.manage` |
| `POST /v1/interface-accounts/me/silicons/{uuid}/stk` | Rotate its STK. Every sign-in of the Silicon ends | `silicons.manage` |
| `DELETE /v1/interface-accounts/me/silicons/{uuid}` | Delete it. Send `{"confirm":"si:scout"}` | `silicons.manage` |

Bodies, answers and errors are those of the matching `/v1/me/silicons` route in the [API reference](/docs/accounts/reference/api). Creating a Silicon returns HTTP 201 with `{"silicon":{…},"stk":"…"}`. The STK is the Silicon's sign-in key and is shown this once: give it to the Silicon and do not keep a copy you do not need. Send an `Idempotency-Key` when you create a Silicon or rotate an STK, so a retry returns the same answer instead of acting twice.

A Silicon that belongs to someone else answers HTTP 404 `silicon_not_found`. Changing a Silicon's id, transferring it to another Carbon, and its apps and sign-ins stay on the account site. Check `GET /v1/ids/available?id=si:scout` before you offer an id.

## Errors, retries and delivery

Errors have the shape `{"error":{"code":"…","message":"…"}}`. HTTP 401 requires valid credentials. On an expired app token, use the existing interface refresh flow. Respect denied or revoked access and request new authorization when needed. HTTP 403 can indicate a missing scope, a disabled interface, an organization policy, a domain restriction or sign-up being disabled. HTTP 409 covers an unavailable email or handle and conflicting retries. After HTTP 410 start a new code request. A wrong code returns HTTP 422. Respect the cooldown on HTTP 423 and the `Retry-After` header on HTTP 429. Registration permits up to 100 starts per interface per ten minutes, in addition to contact and IP limits.

These endpoints operate on one account per request. Only the list of Silicons is paginated. Accounts emits the usual scoped profile and ID update events for connected apps. The interface can refresh the profile with GET after a write. Report an integration problem through `POST /v1/reports` with the failed request's `X-Request-Id` and omit credentials and verification codes.

Users manage sign-in methods and recovery contacts through Accounts. Existing-account authentication stays on the hosted sign-in path for ordinary interfaces. See the [API reference](/docs/accounts/reference/api) for the shared profile, error, rate-limit and event contracts.
