# web-auth: the hosted sign-in pages

The completion page shares one redirect claim between its timer and Continue link. Clicking the link cancels the
timer, and repeated clicks cannot open the same single-use code again while the destination loads. Run
`pnpm exec tsx components/auth/test/redirect-browser.mts` from `web/` to check this with the actual component and a
slow callback, including reduced motion, blocked storage, double clicks, and the timer winning first.

The pages a Carbon sees while signing into an app, the account site's own sign-in, CLI device approval and the embed
page. Routes are in `app/(app)/(auth)/`, everything else is here. Read `web/README.md` first (topology, conventions, hooks,
branding runtime); the product contract is `understanding/UNDERSTANDING.md`.

| Route | Component | What it does |
| --- | --- | --- |
| `/authorize` | `authorize.tsx` | Creates the flow from the app's query (`POST /v1/flows`, with the browser's time zone) and hands it to the flow page through the query cache. `intent=signin\|signup` and `method=` pass through; `login_hint` (and any email or phone) is dropped: an app never hands us a Carbon's email or phone. A link that cannot start shows why in plain words and never redirects (the server's reason and fix are in the details for the app's developers); mistakes the server may report to the app offer "Back to the app", the rest "Go to your account". |
| `/authorize/flow/[id]` | `flow-page.tsx` | One sign-in, driven by `FlowView.step`: the Opening page (`method=google\|apple`), `choose_method` (Continue as / Use another account, Google and Apple, email or phone, a passkey; the sign-in or sign-up version by `intent`), `select_account` (several accounts to choose from), `verify_code`, `signup`, `details` (each page of the app's flow), `review`, `complete`, `failed`. Google and Apple come back here. |
| `/sign-in` | `sign-in.tsx` | Both ends of the account site's own sign-in (first-party app `silicon-accounts`, redirect `{origin}/sign-in`): starts it with `return_to` remembered against the state, and finishes it (`?code&state`, or `?error&state` with a way to try again). A code or error counts only when this browser saved its state; the page never shows the address's `error` or `error_description` (fixed words per error code), so nobody can put their own text on it with a link. |
| `/goodbye` | `goodbye.tsx` | After a Carbon asks to delete their account: "Account deletion requested", signed out everywhere, a sign-in with a code within 10 days gets it back (the CarbonID comes from this tab's session storage, `lib/deleted-account.ts`, never the address), "Sign in to recover". |
| `/work-invitations/[ticket]` | `work-invitation.tsx` | An invitation to a work account. |
| `/device` | `device.tsx` | Compare the terminal code and check the reported name, OS, time zone, destination and permissions. Approval still expires on the original clock. |
| `/interface-authorize` | `interface-authorize.tsx` | Permissions sit under their app logo, with dividers between apps. Critical actions remain visible when collapsed. Approval sends the selected IDs and per-app choices. Trusted redirects keep the server defaults. |
| `/embed/v1/buttons` | `embed/embed-buttons.tsx` | The buttons apps frame: a button per method ("Continue with Google", "Continue with email", "Continue with phone number"…, `method=` keeps one), or with `buttons=intents` "Sign in" and "Sign up" (`intent=` keeps one), each opening our pages (`intent=signup` the sign-up version). No email or phone is ever passed on. The page declares the frame's color scheme from `theme` on the first byte. A config read the browser cut off is tried twice more (after 0.5 s and 1.5 s) before a problem is reported: Safari cancels a frame's requests when the page around it starts leaving, before the answer (`network_error`) or after its 200 headers while the body is still on its way (`http_200`). |

## The prototype's pages (2026-11-12)

Anil chose, for every app's pages in its own branding: one "Email or phone" field instead of the Email | Phone switch
("or get a code" above it, "Send Me a Code", the note that there are no passwords and that Silicons sign in with their
secret key); the code step with the address in its sentence and "Use a Different Email" beside Resend; and a sign-up
that asks only for the name and the CarbonID ("Welcome to {app}", the photo in a ring), with the browser's timezone,
the default date of birth and the prefilled photo going with it, all three changeable in Personal info. A number typed
without "+" is read in the visitor's likely country (`guessCountry`), named under the field, with "Choose Country"
opening PhoneField. "Not You?" stays on the sign-up: the verified address is someone's.

## Inside

- `flow/controller.ts`: the flow's state (`useFlowController`): the FlowView in the query cache, fatal failures, the
  notice kept when the server moved the flow, and every action. Failures come back to the step that asked.
- `flow/model.ts`: browser memory (the /authorize query for "Start again", "already redirected", the once-per-flow
  provider jump, the app's look), safe redirects, and the split layout's hero copy, which follows the step:
  "Sign in to {app}" or "Sign up to {app}" on the sign-in steps, never a "welcome back" to a new account.
- `flow/errors.ts`: every error in the Carbon's words (API instructions, internal ids and exact UTC instants stay out,
  with the words that introduced them: "expired at 2026-…Z: a verified…" reads "expired. A verified…"), with the
  one-click fix where there is one ("Sign in again").
- `flow/hosted-frame.tsx`: the page around a step: the app's branding on its own subtree, card, split or minimal, logo
  and name, and "Powered by Silicon Accounts" outside the branded subtree (in the split layout, in the form's column).
  The frame fits the visible viewport. Only the middle of the panel scrolls. Use `StepActions` for the current
  step’s controls. A submit button there needs the form’s `id` in its `form` attribute. Controls for individual
  rows or a nested verification stay with the content they affect. The legal and help links move into the reading
  area on short screens. Keep the attribution outside both the scroll area and the app’s branding.
- `flow/morph.tsx`: the card morph between steps (Arc's sign-in block motion); the leaving step is inert.
- `flow/parts.tsx`: headings, field notes, alerts, rows, provider buttons, the code entry (submits on the sixth digit,
  warnings for the last three attempts, expiry and resend), and the email/phone form. The account and destination rows never
  cut a name, c:id or address short: the action moves under the text when it needs the room, and an address breaks after
  "@" or before a ".". "Resend code in 0:27" is named by exactly those words (a visually hidden copy; the rolling digits
  are aria-hidden) and shows keyboard focus while it waits.
- Phone numbers go through the foundation's `components/foundation/phone-field` (PhoneField + phone-data, moved there
  from this area so the account site's "Add a phone number" takes any country too): Arc's picker knows 49 countries; a
  number it would rewrite moves to a field for the number with its country code and is sent exactly as typed.
- `flow/id-field.tsx`, `id-check.ts`: the c:id with live availability and free ids. `flow/birth-date.tsx`: the
  question, the look back and the page for who is too young (the fields are in `components/foundation/birth-date`).
- The sign-up timezone is Arc's Combobox as is: the list opens on typing, ArrowDown or a click rather than on focus,
  closes when focus moves on, and is no Tab stop.
- `flow/legible.ts`: error text stays at 4.5:1 in every app's colours: a `danger` below that on the card or page moves
  toward the text colour. Every other colour stays as the app chose it. (The default dark danger, #FF8A80, is 8.39:1 on
  the default #0B0F18 card.)
- Keyboard focus shows on everything (Arc draws no rings). Arc's Switch, SegmentedControl and DatePicker trigger and
  the foundation's "Powered by" pill show it themselves now; the hosted pages add the rest (the consent switches' rows,
  the footer links, the date of birth trigger's refused state).
- `steps/*`: one file per step. `mocks/flows.ts`: sample FlowViews for every step (and `scenarioAfter`, how the mock walks a
  multi-page flow).

## The v2 pages (UNDERSTANDING.md "What's shared with the app", "Flows", "Adding sign-in to an app")

- **Methods and intents.** The heading, tab and split hero use “Sign in to {app}” or “Sign up to {app}”.
  The embedded method buttons and the SDK give each method equal visual weight.
- **Completion.** The One line SVG shows only approved scope names and selected apps. Cards fade in
  from left to right and hold together for at least 400 ms. At 1.1 seconds they fold into the Team of
  Silicons mark, a stroke draws the lock, and the destination marks dissolve into checks that
  close into locks. One to three recipients get individual marks. Four share a tile. Larger sets show the
  first three and a count. The header and sender share `flow/team-mark.tsx`. The standalone provider error
  embeds the same SVG in the API. The countdown and return use the same timing as the animation
  in `steps/handoff-motion.ts`. The last lock closes around 4.2 seconds and the browser returns 1.5 seconds
  later. Without cards, skip the first 1.1 seconds. Continue leaves immediately, as do silent requests, failures
  and intermediate interface proofs. Reduced motion shows a static confirmation for 600 ms.
- **Direct buttons** (`FlowView.method_hint`). `email`/`phone` open on that method's empty field (nothing is ever
  prefilled; there is no login_hint), with "Other ways to sign in". `google`/`apple` first show the **Opening page**
  (`steps/opening.tsx`): "Opening Google to sign you in to Briefcase…" (or `copy.opening_title` with `{provider}` and
  `{app}`), in the app's look with "Powered by Silicon Accounts", then the browser moves on by itself after 900 ms
  (`OPENING_DELAY_MS`). "Continue to Google" is always there as the fallback, "Other ways to sign in" leaves for the
  methods. The move happens once per flow in this tab (`claimAutoStart`): back from Google (back button, or a reload)
  the page is paused with its button. Reduced motion: no pulse and no filling bar, same behaviour. A flow that comes
  back with an error (a cancelled Google sign-in) shows the methods page with the error instead.
- **Details** (`steps/details.tsx`, `FlowView.details`): one page of the app's flow, with the step's own title,
  subtitle, continue label and layout (`HostedFrame`'s `layout` overrides the branding's for that page), "Step 1 of 2"
  when the sign-in shows several pages. Required details use checked, disabled controls; a required email or phone the
  account lacks is added right there (`details/add` → the code → `details/verify`), and Continue says what is still
  missing before submitting. Optional details start unchecked on a fresh review, even when previously granted.
  The server skips pages with no new requests unless review is forced. Back restores choices from this flow.
  The first page includes Switch Account and the profile. Continue sends the
  ticked optional details of the page (`details/continue {share}`), Back returns with the choices kept
  (`details/back`), Cancel ends the sign-in (`review {approve:false}`, the app gets error=access_denied). Without a flow
  of its own an app gets one page: the what's-shared screen ("Share and continue").
- **Review** (`steps/review.tsx`, `FlowView.review`): everything the app will see, profile first; "Share and
  continue" (`review {approve:true}`), Back, Cancel.
- Every page, the Opening page and the details and review pages included, keeps "Powered by Silicon Accounts" linking
  to https://accounts.teamofsilicons.com (HostedFrame renders it outside the branded subtree).

The sign-up mascot renders locally. On submit the chosen PNG is attached via `POST /v1/flows/{id}/signup/photo`.
Existing photos stay in place until changed. Imported accounts receive the same short migration message.
"Not you?" calls `POST /v1/flows/{id}/switch`, which ends that sign-up in this
browser (the server clears its cookie).

The hosted content renders after hydration: the flow is read in the browser (its cookies prove it is this browser's)
and the visitor's theme is known only there. Before that the server sends a quiet loading card in the site's look.

## Screens and checks

`test/*.test.ts` are unit tests of the pure helpers (error lines, which page a flow is on), no stack needed:
`pnpm exec tsx --test components/auth/test/*.test.ts`.

Run `checks.ts` separately. It exercises the hosted pages in a browser, including the internal scroll
area, checkbox alignment and fixed actions. TypeScript and ESLint exclude these browser scripts.

```
pnpm screens --only auth-,device-                   every step for 4 brandings, interactions, device states
SCREENS_ERRORS=1 pnpm screens --only auth-problem,auth-default-verify-wrong --allow-errors
pnpm exec tsx components/auth/checks.ts --base http://localhost:8590            mock API
pnpm exec tsx components/auth/checks.ts --base http://localhost:8590 --engine webkit
LIVE_OIDC_URL=http://127.0.0.1:8591 LIVE_APP_ORIGIN=http://127.0.0.1:8593 LIVE_PSQL="psql -h 127.0.0.1 -p 5444 -U postgres -d silicon_accounts" \
  pnpm exec tsx components/auth/checks.ts --live http://localhost:8590              end to end
```

Keyboard checks walk with Tab in Chromium and Option+Tab in WebKit (like Safari on macOS, WebKit's plain Tab skips
buttons and links).

The mock checks need any running site (`--base`); the browser's API calls are answered by `scripts/mock` with
`mocks/flows.ts`. The embed checks cut the config's body off after its 200 (and, with a local server that holds the
body back, let the page around the frame leave meanwhile: Safari's race, failing on the code before the fix in WebKit),
and the Resend check runs axe-core's label-content-name-mismatch. The live checks need the site, accounts-api with the dev outbox (`scripts/dev.sh` sets it) and the
testkit's mock Google/Apple; `LIVE_APP_ORIGIN` is the fake apps' registered origin (dev.sh on other ports rewrites it,
for example `http://127.0.0.1:8703`). Apps' own pages (callbacks, pages that frame the buttons or load the SDK) are
answered inside the browser on that origin. `CHECKS_SHOTS=<dir>` keeps screenshots of failed checks.
