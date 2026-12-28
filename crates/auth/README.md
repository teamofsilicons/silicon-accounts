# silicon-accounts-auth (`accounts_auth`)

Last updated: 2026-12-26

## What this is

Signing people (Carbons) in. This crate runs the hosted sign-in pages behind `/authorize`, sign-in with Google and
Apple, passkeys, the browser's sign-ins, the approval of a sign-in on another device, and sign-in for Interfaces. The
account site calls it from the browser, the `silicon-accounts` tool calls the code sign-in, and Interfaces call the
`interface-auth` routes. Silicons sign in through `crates/silicons`; tokens for apps come from `crates/oauth`.

## How it works

One sign-in, from start to end:

1. An app sends the browser to `/authorize` on the account site. The page calls `POST /v1/flows` (`src/flow/create.rs`),
   which checks the app and its return address, stores a flow for 60 minutes and ties it to this browser with a cookie.
2. The person proves who they are: an email or phone code (`src/flow/handlers.rs`), a passkey (`src/flow/passkey.rs`), or
   Google or Apple (`src/providers/`). Somebody new fills in the sign-up page (`src/flow/signup.rs`).
3. The details pages ask what to share with the app (`src/flow/details.rs`).
4. `src/flow/next.rs` decides every next step. At the end it checks the app's rules once more and makes the code that the
   app trades for tokens in `crates/oauth`.

`src/session.rs` holds the browser's sign-ins, `src/device.rs` the approval of another device, `src/cli_login.rs` the
code sign-in of the command line tool, `src/link.rs` connects Google or Apple to an account that is already signed in,
and `src/interfaces.rs` and `src/interface_registration.rs` serve Interfaces. The tables below list the routes;
[crates/server/openapi.json](../server/openapi.json) has every field.

## How to run and test it

It runs inside `accounts-api`; `scripts/dev.sh` starts everything, with a pretend Google, Apple, email and SMS. Tests:

```bash
scripts/dev-db.sh   # Postgres on 127.0.0.1:5444
CARGO_TARGET_DIR=target/auth cargo test -p silicon-accounts-auth
```

## Settings and addresses

Read in `crates/core/src/config.rs`:

- `ACCOUNTS_PUBLIC_URL`: where the sign-in pages and the Google and Apple return addresses are.
- `SILICON_ACCOUNTS_BACKEND_URL`: this service's own address. The account site redirects the Google and Apple return
  addresses to `/v1/oauth/callback/{provider}` here.
- `ACCOUNTS_EXTRA_ALLOWED_ORIGINS`: other sites whose pages may call the cookie routes.
- `ACCOUNTS_GOOGLE_*` and `ACCOUNTS_APPLE_*`: our own Google and Apple credentials and their addresses. An app may bring
  its own credentials instead.
- `ACCOUNTS_OTP_TTL_SECONDS`, `ACCOUNTS_OTP_LOCK_SECONDS`: how long a code lives, and how long too many wrong codes lock
  an address.
- `ACCOUNTS_IP_TIMEZONE_HEADERS`: request headers that carry the caller's timezone, used to fill in the sign-up page.
- `ACCOUNTS_IRIS_BASE_URL`: the service that draws the default photo.

## Where data is kept

In Postgres: `signin_flows`, `signup_sessions`, `browser_sessions`, `otp_challenges`, `authorization_codes`, and for
Interfaces `interface_login_flows`, `verified_interface_auth_flows`, `interface_sessions` and
`interface_refresh_tokens`. Every sign-in is also written to `signin_history` and `audit_log`. The browser holds only
cookies. `src/sweep.rs` deletes old flows and sign-up sessions every 15 minutes.

## Things that surprise people

- Only the browser that started a sign-in can finish it. A link sent to somebody else does not work.
- Optional details always start unticked, also when the account shared them before.
- Wrong codes count for the address, not for the sign-in: ten in a row lock it for 60 seconds everywhere.
- The answer from Google or Apple sets no sign-in cookie. The next request of the page does.
- A passkey signs in to an account that already has one. It never creates an account.
- `login_hint` from an app is ignored.

## Details

The product contract is `understanding/UNDERSTANDING.md`.

```rust
let app = Router::new().merge(accounts_auth::router());           // routes below
let tasks = accounts_auth::spawn_background(state.clone());        // sweep of expired flows
```

### Endpoints

| route | auth | does |
|---|---|---|
| `POST /v1/flows` | public, same Origin | validates the authorize request (`intent=signin\|signup`, `method=google\|apple\|email\|phone`; `login_hint` is ignored entirely), creates the flow (60 min), sets `sa_flow`, `201 {"flow": FlowView}` |
| `GET /v1/flows/{id}` | flow | the flow; also **claims** a Google/Apple outcome (sets `sa_session` / `sa_signup`, see below) |
| `POST /v1/flows/{id}/continue` | flow + session | continue as the browser's Carbon |
| `POST /v1/flows/{id}/select-account` | flow | `{"account_uuid"}`: choose one of the linked accounts (Personal or Work) at the `select_account` step |
| `POST /v1/flows/{id}/switch` | flow | forget the chosen account → `choose_method` (the browser's account is not offered again). At the `signup` step ("Not you?") that sign-up ends: its session expires (no later flow resumes it), its photo upload is dropped and `sa_signup` is cleared when it names that sign-up (a newer sign-up of the same browser keeps its cookie). A signed-in browser stays signed in |
| `POST /v1/flows/{id}/email` · `/phone` | flow | send a 6-digit sign-in code (`{"email"}` · `{"phone","country"?}`) → `verify_code` |
| `POST /v1/flows/{id}/resend` | flow | new code to the same destination (sign-in code, or the code adding a missing detail) |
| `POST /v1/flows/{id}/verify` | flow | `{"code"}` → signs in / sign-up / finishing an import |
| `POST /v1/flows/{id}/passkey/options` · `/passkey` | flow | passkey request options; then `{"credential"}` → signs the passkey's account in (never signs up; `src/flow/passkey.rs`) |
| `POST /v1/flows/{id}/oauth/{google\|apple}` | flow | `{"authorize_url"}` |
| `GET\|POST /v1/oauth/callback/{google\|apple}` | the starting browser | provider answer → 302 `{PUBLIC_URL}/authorize/flow/{id}`; a cookieless form_post → 303 `GET …?ticket=` (see below); a connection (next row) → 302 back to its `return_to` |
| `POST /v1/me/identities/{google\|apple}` | session (Carbon, browser cookie + Origin) | connect Google/Apple to the signed-in Carbon (the account site's "Connect Google"): optional `{"return_to":"/sign-in-methods"}` (a path or URL on the site; default `/sign-in-methods`) → 201 `{"authorize_url","flow_id","provider","expires_at"}` + `sa_flow`. The browser navigates to `authorize_url`; the callback connects the provider account to this Carbon and adds its verified email **without a code** (UNDERSTANDING.md), then redirects to `return_to?linked={provider}&email_added=true\|false`, or `return_to?link_error={code}&provider={provider}&flow={flow_id}` (`GET /v1/flows/{flow_id}` → step `complete` with `error{code,message,hint}`). Refusals change nothing: `identity_in_use` (connected to another account), `email_in_use`, `email_limit_reached`, `email_not_verified`, `provider_email_invalid`, `session_changed` (the browser is no longer signed in as that Carbon), `provider_cancelled` / `provider_error` / `provider_token_invalid`. Errors at the start: 400 `browser_session_required` (an access token, not the site's cookie), 403 `method_not_enabled` (no managed Google/Apple credentials), 404 `unknown_provider`, 422 `return_to`, 429 after 30 per hour |
| `POST /v1/flows/{id}/signup/photo` | flow + `sa_signup` | the photo picked on the sign-up page, before the account exists: raw image, same rules as `POST /v1/me/photo` (≤ 2 MB, PNG/JPEG/WebP/GIF, 20 per sign-up per hour) → 201 `{"pfp_url","photo":{…}}`; replaces the sign-up's earlier upload and becomes `signup.pfp_url` |
| `POST /v1/flows/{id}/signup` | flow + `sa_signup` | create the Carbon (or finish the imported one) |
| `POST /v1/flows/{id}/details/add` | flow + session | `{"email"}` or `{"phone","country"?}`: a 6-digit code to add a **missing** email/phone of the page on screen (required or optional; purpose `requirement`). Already on the account (another tab): nothing is sent, the page shows it. 409 `detail_not_on_page` / `email_in_use` / `phone_in_use`, 403 `email_domain_not_allowed`, 429 as every code send, and after 20 add attempts per account (30 per network) in 10 minutes, counted also when the answer is 409 and shared with the account site's adds (`contact_add:*` buckets) |
| `POST /v1/flows/{id}/details/verify` | flow + session | `{"code"}` → the email/phone is added verified (primary when none is verified); the page stays and shows it (an optional one starts ticked). 409 `no_code_sent`, code errors as `/verify` |
| `POST /v1/flows/{id}/details/continue` | flow + session | `{"share": ["timezone"]}` = the optional details of this page the Carbon ticked (required ones may be listed). Records the answers → next page, `review`, or complete (the code). 422 `share[i]` (not an optional detail of this page, or a missing email/phone), 409 `requirements_missing` (`details.missing`), 409 `flow_changed` (the app's flow changed: GET shows the new page) |
| `POST /v1/flows/{id}/details/back` | flow + session | the previous page (from `review`: the last details page); answers kept. 409 `no_previous_page` |
| `POST /v1/flows/{id}/review` | flow + session | `{"approve": true}` on the review page → code; `{"approve": false}` on any details page or the review page → `error=access_denied`. 409 `requirements_missing` (a required detail went missing: back on its page) |
| `GET /v1/session`, `POST /v1/session/signout` | session | the browser session; sign-out clears `sa_session` + `sa_signup` (204). Without a live session: 401, and stale cookies are cleared only for the site's own pages (Origin passes the CSRF guard): a cross-site form POST carries no SameSite=Lax cookie, but its browser would apply a clearing Set-Cookie (logout CSRF) |
| `GET /v1/session/return?flow={flow_id}` or `?to=/path` | public | the browser itself comes here (not a fetch) after a page changed who is signed in: sets its live session cookies again, because Safari keeps those a page's fetch received for 7 days only, then 302 to the finished flow's stored redirect or to that path of the account site |
| `GET /v1/session/accounts`, `POST /v1/session/accounts/switch` | session (browser cookie) | the accounts signed in on this browser and their linked accounts; `{"account_uuid"}` makes another one active |
| `GET /v1/device/{user_code}`, `POST …/approve`, `POST …/deny` | session (Carbon) | approve or refuse a sign-in on another device: the CLI's, or the command-line tool of an app that turned on `device_flow` (approving answers 204). For an app's tool the answer names the app and what it will see, and approving checks its rules: 403 `email_domain_not_allowed`, 409 `requirements_missing` |
| `POST /v1/cli/login/start`, `POST /v1/cli/login/verify` | public | headless code sign-in → token response (aud = `silicon-accounts`) |

For Interfaces (sites and tools that sign an account in to several apps at once; `src/interfaces.rs`):

| route | auth | does |
|---|---|---|
| `GET /v1/interface-auth/{id}/info` | public | the Interface's name and branding |
| `POST /v1/interface-auth/flows`, `POST …/flows/{flow}/decision` | session (browser) | the account site's approval page: what each app gets, then approve or deny |
| `POST /v1/interface-auth/token`, `/revoke`, `/introspect` | the Interface | its tokens, also from its registered browser origins (CORS `*`) |
| `POST /v1/verified-interface-auth/start`, `/action` | the Interface's secret, never a browser | a verified Interface that shows the sign-in pages itself |
| `POST /v1/interface-accounts/{interface_id}/registrations`, `…/{id}/complete` | the Interface | create a new Carbon after proving an email or phone |
| `GET /v1/me/interface-sessions`, `DELETE …/{session}`, `DELETE /v1/me/interfaces/{id}` | session | see and end an account's Interface sign-ins |

Every flow POST passes the CSRF Origin guard (`origin_not_allowed`); every flow endpoint needs
the binding cookie (`flow_not_bound`), and so does the provider callback (see Google and Apple).
Responses carrying flow state are `Cache-Control: no-store`.

### The flow

```text
choose_method ──email/phone──▶ verify_code ──┐
      │  └──google/apple (callback + claim)──┼──▶ signup (new / finishing an import, 48 h sign-up session)
      └──continue as the browser's Carbon ───┤        │
                                             ▼        ▼
                     details (one page per step of the app's flow) ──▶ review (flow.review) ──▶ complete
                                                                       (code, or error=access_denied)
prompt=none that can't sign in silently ─────────────────────────────────────────────▶ failed (error redirect)
```

- **The details pages** (`flow::details`): the
  app's `flow` (sign-in config) lists its steps; `flow: null` is one step with every requested
  detail (the what's-shared page; with no requested details it shows the profile). Every page is
  shown the first time the Carbon signs in to the app on these pages (no active membership, or an
  active one whose Carbon never answered the pages: made by a short-lived token from the CLI or a
  Silicon) and with `prompt=consent`; after that only a page with something new: a required detail
  not granted yet, a required email/phone the account doesn't have (verified), an optional detail
  the app asks for now that the Carbon was never offered, or a `scope` detail not granted. Optional
  details left unticked before stay quiet. Nothing new: straight to complete. Never shown for the
  first-party apps `silicon-accounts` and `developer` (Silicon Accounts registration is automatic; no consent-managed membership).
- **The answer record**: finishing the pages writes `consent.granted` to the audit log (actor: the
  Carbon; `details.offered` = every detail the app offered them so far, `details.shared` = what they
  share now). The latest one since the app's access was last removed (`membership.access_removed`)
  is what "answered the pages" and "offered" mean above, and drives `details.fields[].new`.
- **Required** details are always shared; only email/phone can be missing (a verified primary is
  needed; dob and timezone always exist) and are added on the page with a code before continuing.
  **Optional** details (the app's `optional_fields`, plus `scope` details the app doesn't request,
  which join the last page) are checkboxes, unticked unless the Carbon ticks them, also when one was
  shared before (the page only says so, `previously_granted`); one added on the page starts ticked.
  Answers are kept per detail, so `back` keeps them. Grant = profile + required + ticked optional (+ openid); an optional detail on a page the
  Carbon didn't see keeps its previous grant.
- A page stays until the Carbon continues (also once its missing detail was added elsewhere: it
  shows `missing: false`). When the app changes its flow mid-sign-in and the page is gone, actions on
  it answer 409 `flow_changed` and `GET /v1/flows/{id}` (by the browser signed in as the flow's
  account) moves the flow to its next page.
- **prompt**: `login` ignores the browser session; `consent` forces the screen; `select_account` shows
  the chooser (it is always shown when the browser is signed in — flows never auto-continue);
  `none` completes silently or ends `failed` with `login_required` / `consent_required` /
  `interaction_required` and `redirect_to = redirect_uri?error=…&state=…`.
- **Linked accounts**: a remembered Carbon session with multiple linked identities starts at
  `select_account`, showing Personal and Work together. It does not require an initial
  "Continue as" on the main account. Fresh email/provider authentication reaches the same
  chooser; choosing an identity still checks the live session, link and organization policy.
  A single identity keeps "Continue as". `prompt=login` and `remember_browser=false` still
  require fresh authentication, and `prompt=none` never silently picks between linked accounts.
- **Sign-up prefill**: display name (provider name → email local part → `Carbon 1234`), id
  (`repo::accounts::suggest_id` from the email local part then the name), timezone (IP header →
  browser `timezone` sent to `POST /v1/flows` → UTC), dob (exactly 18 years before the Carbon's own today, counted in the prefilled timezone: just after midnight in Kolkata it is still yesterday in UTC), photo (our default Carbon
  photo from Iris, as UNDERSTANDING.md says; a Google picture is offered separately as
  `signup.provider_pfp_url` and stored only when sent back as `pfp_url`; a photo uploaded with
  `POST …/signup/photo` replaces the default as the prefill). The only photo of this service a
  sign-up may use is its own upload (`POST …/signup/photo`): it becomes the new (or finished
  imported) account's own upload; any other photo of this service is refused (422; keeping an
  imported account's current photo is fine). `POST …/signup` fields are
  all optional: missing ones keep the prefill; `pfp_url: null` = our default photo (the upload is
  dropped). Uploads of sign-ups that expire or finish without them are swept. A live sign-up
  session resumes in a new flow in the same browser (48 h), when the app allows sign-up, has the
  method enabled and accepts the email domain.
- **Only verified emails and phones identify an account** (core's `repo::contacts::lookup` /
  `after_proof`). The one exception is an imported account nobody finished yet (`unclaimed`):
  proving one of its addresses finishes it. Any other unverified row is *unproven* and never signs
  anyone in (hosted codes, Google/Apple email linking, CLI code sign-in); whoever proves such an
  address takes it over (the row is removed from the other account, audit
  `contact.unverified_removed`). Core keeps unverified rows on unfinished imports only.
- **Imported (unclaimed) accounts** go to sign-up with `finishing_import: true`, prefilled from the
  account the import created, and `imported_by: {app_id, name}` naming the app whose import created
  it (the earliest `import` membership; it may differ from the app being signed into, so the page
  never credits the wrong app); completing keeps the uuid and runs core's
  `repo::accounts::finish_claim`: the proven email/phone becomes verified (primary if the old
  primary wasn't), **the import's other (unproven) emails and phones are removed** (the app keeps
  them in `memberships.imported_profile`), and the account is activated; this crate changes the
  id/profile (member apps get webhooks). The claim only holds while the account is unclaimed: other sign-ups that pointed
  at it become ordinary sign-ups of their own proven address (they never see the finished account's
  data); in an app that takes no new accounts such a sign-up ends with `signup_not_allowed` and the
  flow goes back to the methods.
- **Codes** (core's `repo::otp`): the 10-tries lockout counts per address, not per flow. Wrong
  codes of every live code to the same email/phone (any flow, the CLI, the details pages, the account
  site's add codes) add up; the 10th in a row locks all of them for 60 s
  (`details.remaining_attempts` counts down for the address), and while one is locked no code to the
  address is checked (423). A right code ends the streak. Sends to one address are serialized, so
  the 10-per-10-minutes limit holds under bursts. When a lock starts on a sign-in code for an
  account's address, its sign-in history gets a `failed` row and the audit log `signin.locked`.
- **auth_time**: a browser session records when its Carbon last proved who they are
  (`authenticated_at`: a code, Google, Apple or a finished sign-up moves it, also when the session
  is reused). The authorization code carries it, so the id_token's `auth_time` is the real
  authentication (continue-as, choosing a linked account and `prompt=none` keep the earlier time).
- **App rules**: `allowed_email_domains` — every method only lets in an account with a verified
  email at one of the domains (it needn't be the primary; the app still gets the primary as
  `email`): an email is checked before its code is sent and at verify, a provider email at the
  callback, and the account itself whenever a flow learns it — a phone code of an existing account
  (403 `email_domain_not_allowed`, the flow back at the methods with the error, a `failed` sign-in
  and `signin.refused` in its history), a Google/Apple sign-in of a linked account, "continue as"
  and `prompt=none` (`interaction_required`). A sign-up that proved no email (a new phone, or
  finishing an import by phone) is only accepted when the app requires an email: its details page
  then asks for one at the domains (with a code) before anything completes; otherwise it is refused
  at verify (403 `email_domain_not_allowed`, no sign-up session), and a phone-only sign-up open in
  the browser doesn't resume there nor submit. `next::complete` checks the account once more before
  any code is minted. `allow_signup: false` (new accounts refused after the code proves the address:
  `signup_not_allowed`; imported accounts still finish).

#### FlowView

Its fields are in `crates/server/openapi.json`. Among them: `prompt`, `intent` (`signin`/`signup`: which
version of the pages) and `method_hint` (the app's own "Continue with …" button: `email`/`phone`
open that entry field, `google`/`apple` show the opening page first), and
`signup.provider_pfp_url` (the Google picture the page may offer). `details` (step `details`):
`{index, count, id, title, subtitle, continue_label, layout, fields: [{field, mode, label, value,
missing, shared, previously_granted, new}], challenge}` (`new`: the app asks for the detail since
the Carbon last answered its pages, an optional one never offered or a required one not shared;
always false on a Carbon's first pages, so the page marks only what is new); `review` (step `review`): `{fields: [{field,
mode, label, value, shared}]}`, the profile first, then every detail that will be shared. `state` and `nonce` are stored and echoed
exactly as sent (never trimmed; control characters are refused). Email/phone values are masked
like code destinations.
`redirect_to` is set at `complete`/`failed` (the stored copy is keyring-encrypted: it holds a code).
`error` carries the last failure (provider cancelled, `signup_expired`, …) until the next action.

#### Errors (selection)

`unknown_app` · `app_disabled` · `redirect_uri_not_registered` (400, never offers a redirect; also
any `redirect_uri` with a `#fragment`, RFC 6749 §3.1.2, which the loopback any-port rule would
otherwise let through) ·
`invalid_scope` / `invalid_request` / `unsupported_response_type` / `method_not_enabled` (400, with
`details.redirect_to` = the RFC 6749 error redirect) · `flow_not_found` 404 · `flow_not_bound` 403 ·
`flow_expired` 410 · `invalid_step` / `flow_completed` / `flow_failed` 409 · `invalid_code` 422
(`details.remaining_attempts`) · `verification_locked` 423 · `code_expired` 410 · `rate_limited` 429
(`Retry-After`) · `email_domain_not_allowed` 403 · `signup_not_allowed` 403 · `signup_not_bound` 403 ·
`signup_expired` 410 · `id_taken` 409 (`details.suggestions`) · `validation_failed` 422 ·
`requirements_missing` 409 · `detail_not_on_page` 409 · `no_previous_page` 409 · `flow_changed` 409 ·
`email_in_use` / `phone_in_use` 409 · `session_required` 401 ·
`account_changed` 409 · `continue_not_allowed` / `reauthentication_required` 403 ·
`provider_not_configured` 503 · `unknown_provider` 404. Callback pages: `invalid_state` 400,
`flow_not_bound` 403 (an answer delivered by another browser); flow errors include
`provider_answer_elsewhere`, `provider_cancelled`, `provider_error`, `provider_token_invalid`,
`provider_unavailable`.

### Google and Apple

- Start: state = `{flow_id}.{32 random bytes}` (only its HMAC is stored), nonce, PKCE S256 (Google;
  verifier keyring-encrypted), redirect_uri `{PUBLIC_URL}/oauth/callback/{provider}`. Google:
  `scope=openid email profile`, `prompt`/`hd` from the app config; never a `login_hint` (apps can't
  hand us a Carbon's email or phone, so none is forwarded).
  Apple: `response_mode=form_post`, `scope=name email`.
- Credentials: `mode: managed` → `ACCOUNTS_GOOGLE_*` / `ACCOUNTS_APPLE_*`; `mode: byo` → the app's
  client id/Services ID from its config and the secret/.p8 key from `app_signin_configs` (keyring).
  Missing → 503 `provider_not_configured`.
- Callback: the leg is single use; the code is exchanged (Google: client_secret_post + verifier;
  Apple: ES256 client secret JWT `kid`=key id, `iss`=team, `sub`=Services ID, `aud`=Apple issuer,
  5 min); the id_token is verified against the provider JWKS (cached per URL, refetched on unknown
  `kid`; RS256/ES256 only; iss, aud, exp/nbf ±60 s, nonce, `email_verified` true/"true", Google `hd`).
  Resolution: known (provider, sub) → its account; else a verified email of an account → linked;
  else sign-up (Google name + picture, Apple `user` name on first login). Failures become the flow's
  `error`; the browser always lands on `/authorize/flow/{id}`.
- **A provider request that gets no answer at all is sent once more on a new connection**
  (`providers::send`: the code exchange and the JWKS fetch). The usual cause is a kept-alive
  connection the provider already closed: servers drop idle connections after seconds (Node after
  5 s), reqwest's pool reuses them for 90 s, and the request dies with "connection closed before
  message completed". The provider never saw it, so the code is still unused (had it seen it, the
  second exchange is refused with `invalid_grant`). Timeouts are not retried. `provider_unavailable`
  and the logs carry the whole cause chain, e.g. `tcp connect error: Connection refused`, and say
  when it was tried twice.
- **Only the browser that started the sign-in can deliver the answer.** The callback request must
  carry the flow's binding cookie (`sa_flow`, SameSite=Lax). A Google redirect is a top-level GET,
  so it does. Apple's form_post is a cross-site POST, which doesn't: its answer is parked on the leg
  (keyring-encrypted) and the browser is sent `303` to `GET /v1/oauth/callback/apple?ticket=…` (a
  one-time ticket, only its HMAC stored), a GET that carries the cookie and is checked the
  same way. An answer delivered by any other browser is discarded (403 `flow_not_bound` page; the
  leg is used up so it can't be replayed; the flow shows `provider_answer_elsewhere`). Without this
  a genuine Google/Apple link forwarded to a victim would sign the sender in as the victim, and a
  stolen answer could be used for login CSRF.
- **Why the callback sets no cookies**: the verified outcome is recorded on the flow
  (`provider_state.pending`); the next request carrying the binding cookie, normally the sign-in page's
  `GET /v1/flows/{id}`, creates the browser session or the sign-up session.
- A provider answer refused by the app's rules (domains, Workspace domain, unverified email) for an
  identity already linked to an account is recorded in that account's sign-in history (`failed`,
  audit `signin.refused`).

### Storage

Owns `signin_flows`, `signup_sessions` and the Interface sign-in tables (and sets `browser_sessions.authenticated_at` /
`authorization_codes.auth_time`, migration 0002). The sweep runs every 15 minutes: flows go 1 day after they
expired, sign-up sessions 7 days after they expired or were used. Flow fields without a column live as JSON in
`signin_flows.provider_state` (`FlowExtras`: provider leg, pending outcome, error, browser timezone,
auth method, …). The binding cookie value is reused for every flow of a browser, so parallel
sign-ins stay bound. History: `signin_history` at completion (method email/phone/google/apple/
session, outcome success/new_account), on a cancelled sign-in (`review` with `approve: false`), on a code lockout and on a refused
provider answer for a linked identity or a phone code the domain rule refused (outcome failed);
`audit_log` (`account.created`, `account.claimed`, `identity.linked`, `contact.added` (with the
added address under `email`/`phone`), `contact.unverified_removed`, `consent.granted` (the answer
record, see the details pages), `signin.locked`, `signin.refused`, `session.signed_out`,
`session.created`, `device.approved|denied`).

### Tests

`tests/common/mock_oidc.rs` is an in-process Google/Apple (token + JWKS, strict about client auth,
redirect_uri, PKCE and the ES256 client secret); `tests/common/dropping_front.rs` puts an HTTP/1.1
front before it that closes a kept-alive connection, unanswered, when a request is reused on it.
`tests/testkit_contract.rs` runs the same legs against the real testkit mock-oidc (`node --import tsx src/start.ts` on free ports); it is skipped
(with a note on stderr) when `testkit/node_modules` is missing. Test keys in `tests/fixtures/` are
throwaway, test-only keys.
