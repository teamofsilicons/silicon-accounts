# Priorities

The account site's redesign on Silicon UI, in order. Every session reads this first and updates it before finishing:
move done items to Done (with the commit), add what came up, keep Now to one item.
Decisions are in [decisions.md](decisions.md); every change is in [log.md](log.md). The product contract is
`../../understanding/UNDERSTANDING.md` (never edited); the design brief is `../../Silicon Accounts Redesign Design Review.md`.

Last updated: 2027-01-02

## Now
1. developer-site e2e suites still use the old hosted sign-in words ("Email", "Create account": j-pages, b-bff-session,
   f-signin-tab, h-details, i-flows); auth-flows-oidc needs openid-client installed.
## Next
0. Decide what follows Duet on the signed-out home. Preserve
   [Silk split](../../landing/apps/accounts/rounds/portal-choreography-1.jpg),
   [Pixel bloom](../../landing/apps/accounts/rounds/hero-reveals.jpg), Color exchange, the sticky navbar,
   fade to white and inline motions in landing/apps/accounts/decisions.md.
   Check the 120 Hz target on the requested i3 hardware and the zoom on a physical
   Pro Display XDR when available. The 6K browser captures cover the layout and detail.
1. The developer site's vendored Silicon UI: bring in #30 and #31 (6 of the overlays audit's last 7 failures; its ⌘K
   menu and docs search can then drop direct Radix).
2. Clear the remaining tolerated exceptions (eslint-suppressions.json, CSS baseline) as each screen is rebuilt.
3. Identity screens: `pnpm screens --only account-identity` fails while a real API runs on 8589; run with it stopped.
4. Run the whole e2e walk against the new addresses (2026-12-26: the suites call /api/v1 and the CLI gets the backend's address,
   but no stack was started), then have Anil read the two changed links: "API reference" on the landing and API in the footer.

5. The e2e walks of the hosted pages still look for wording from before the redesign (v2-flows most of all); only the ones about
   signing up were brought up to date with the date of birth (2027-01-02).
6. Silicon UI's Select takes no error of its own: the month of a date of birth can't be marked as wrong yet
   (components/foundation/birth-date/birth-date-field.tsx).

Done 2027-01-02: the date of birth is asked and looked back at, and who is too young for an app is told so (log.md).

Done 2026-11-28: the shell on Silicon UI 0.7's AppShell, the account row on AccountMenu (Switcher), tokens.css without what 0.7.0 ships.

Done since 2026-11-10 (ab05095 and after): Home without Your apps (2026-11-12), Silicons, Connected apps and Permissions, Security (Unlink dialog, row links,
Change key on the page), Personal info, Data & privacy with the delete page, sign-in and sign-up, /goodbye.
Done 2026-11-14 (uncommitted): deleting an account archives it for 10 days; the delete page's recovery card and
/goodbye say how to come back (decisions.md 2026-11-14).

Done 2026-11-23: passkeys. The API (WebAuthn in crates/core/src/webauthn.rs, routes in crates/account and
crates/auth), Security's passkey rows, "Sign In with a Passkey" on every hosted sign-in, the passkey offer in Needs you,
the SDK and embed buttons and the developer site's method toggle. Left: Anil updates understanding/UNDERSTANDING.md (four
methods there today); a deploy; a passkey's name is cut short beside Rename and Remove at phone width.

## Waiting on the API
- Everything in [api-gaps.md](api-gaps.md): notifications, data download, a Silicon's activity, apps and sign-in
  stats, wrong-keys alerts, automation, cloud services, per-field sharing.

## Later
- The consent step: pick a design in /__consent (round two: 1 Sentence, 2 Card, 3 One tap, 4 Band; earlier tries under Earlier), then rebuild the details and review steps on it (components/auth/steps/details.tsx, review.tsx) with their e2e words; move account/parts/rows.tsx to foundation so auth can share it.
- The request page: pick a design in /__request (A Choice, B Pass, C Sheet, D list), then move /silicons/requests/[id] onto it.
- Silicon cards: A Wash now follows the colours of each saved avatar image (Anil, 2026-11-13); decide whether to keep it after reviewing /__silicon-cards. The avatar editor is on the Silicon's page and saves its look in the uploaded GIF.
- Home's account cards (Anil, 2026-11-12: "we'll get back on this"): Home shows no apps section and no account cards for
  now. Four designs for cards to Connected Apps, Security and Personal Info, each with one live fact, wait in
  /__account (parts/account-cards.tsx: picture, band, cover, gradient); pick one and put it back on Home.
- Add a Silicon's chevron: Silicon UI's DropdownMenuTrigger draws it at stroke 1.8 (about 1.13 px at 15 px) with no prop, while our icons are at 2. Anil wants 2 everywhere; choose between our own Button trigger via `asChild` (loses the flip on open) or a Silicon UI request for a chevron stroke option (2026-11-07).
- Make a Silicon's optional webhook URL easy to find now it's out of the create wizard; it lives in the Silicon page's settings (decisions.md, 2026-11-07).
- Move `components/foundation/layout` (Page, PageHeader, Section) to silicon-ui's page layout if #24 ships.
- Docs search on silicon-ui CommandPalette instead of direct Radix (the account command menu moves in phase 2).
- Custom surfaces' squircle fallbacks vs silicon-ui corner tokens: decide one system.
- Generalised decision inbox (custodian requests and account verification), once the API lists verification requests.
- The developer portal (teamofsilicons/silicon-developers, ~24k lines on its own Arc UI copies): its own redesign, after this site.

- **Activity, parked until orgs** (Anil, 2026-11-12: "not yet ready, we'll get back to this with the complete context of the orgs"). Direction: combine the current design (the kind's icon) with B · Who leads from /__activity, because in an org an admin may make changes for a user, so a row must say who acted. One idea to draw then: the kind's icon and the actor's photo together. Playground: /__activity (components/kitchen/activity/).

## Waiting on Anil
- Review the permission and app grouping in Column and compare it with Review, Compact, Grid, Summary and Split at `/__interface` before changing the hosted interface consent page.
- Team of Silicons' Help, Privacy and Terms under the default sign-in card: taken out before release because the pages
  don't exist on teamofsilicons.com yet (all 404). Put them back in flow/hosted-frame.tsx once they do (2026-11-19).
- The hosted sign-in: D is built into choose_method (2026-11-19). Still to design in /__signin: the choose-an-account step for several accounts (select_account), then the consent step and an app's page in Connected Apps; recapture /__landing's How it works cards after.
- Review /__landing, the landing in the account site's look with real screens (landing/apps/accounts/log.md, Lab): keep, change or drop; and whether the tour needs a heading of its own (it has none, so no words were invented) (2026-11-19).
- Confirm the Super Visuals licence: Home's introduction now shows BG 110, 102 and 127 (picture cards, 2026-11-11). Say whether to file the Silicon UI IntroBanner request (redesign/requests/silicon-ui-intro-banner.md) (2026-11-10).
- Review the compact experiment (branch `compact`; dev panel → Look → Density to compare) and say what to keep, and whether Home gets more air (2026-11-10).
- File the Silicon UI settings list request (redesign/requests/silicon-ui-settings-list.md, a draft); Personal info's rows move onto it once it ships (2026-11-09).
- Settle the typography in the dev panel's type lab and Edit text, then Copy CSS into styles/tokens.css and the pages' CSS; Silicon UI rules that need a change become tokens or requests (2026-11-09).
- Two Silicon UI sizes sit outside its steps: 21 px on /apps and /activity, 12.96 px in Home's app mark initials; check them in Edit text (2026-11-09).
- Needs you: Sign out on an unused device as primary instead of secondary? Bring the setup steps (recovery phone, email, sign-in provider) back as rows? (2026-11-08)
- Silicon UI request: a tone for Progress, so Needs you's bar can turn amber and red with its time left (2026-11-08).
- The first-visit story headlines are display (36) now; check them on /silicons (2026-11-09).
- Home rebuilt to the prototype: review it, then the other pages follow. Open in prototype-differences.md: canvas and page panel, Silicon photos or marks, when a device counts as not used lately, search as a field or the palette, help and app switcher.
- Landing, still open from the audit: sign-up as its own job; CLI fixes (`--self-create` default, one-line installer) are outside this site.
- Design review open questions: Proofs folded fully or a
  thin list; inbox placement; theme as a header control.

## Done (recent)
- 2026-12-17 · Integrated hosted sign-in release `d3d3d5d` alongside the separate consent preview.

- 2026-12-16 Made the consent preview available at `/__interface` for public review.

- 2026-12-16 Added the Column consent preview with a labelled account picker, visible request descriptions and inline permissions for Profile and connected apps. The fixed footer uses accent buttons that unlock at the end of the request.
- 2026-12-16 Updated the web app to Silicon UI 0.9.0, removed the inline SVG width cap and duplicate density rules, and enabled local preview interactions on IPv4 loopback.

- 2026-11-19 Team of Silicons' default sign-in card is live (PR 26, release 60e4374), without the Help, Privacy and Terms row.
- 2026-11-18 Your Accounts shows the work profile’s own picture and places the organization logo beside its name.
- 2026-11-18 Home shows the newest pending item with the full count. The profile picker aligns avatars, names and handles and marks the current account.

- 2026-11-18. Home notification counting and ordering, empty contact editing, profile switching and the hosted sign-in avatar ring.
- 2026-11-13 Activity is its own sidebar section below Security, also in the phone sheet and command menu (uncommitted).
- 2026-11-13 Old opaque Silicon avatar PNGs recover transparent artwork in cards; new saves upload a transparent animated GIF with embedded settings (uncommitted).
- 2026-11-12 Silicon UI #30 CommandPalette name, focus sequence and quiet text, and #31 headerless/top Dialog implemented in shared source and the account site's local patch; the account command menu now uses the shared Dialog (uncommitted; release deferred).
- 2026-11-10 PhoneInput country picker no longer clips inside the Security dialog and matches the field radius and corner shape; local patch and upstream artifact refreshed (uncommitted)
- 2026-11-10 PhoneInput audit: unsupported and overlong numbers preserved with validation, restricted default and form/accessibility fixes; local Silicon UI package patch refreshed (uncommitted)
- 2026-11-10 Silicon UI #28 PhoneInput spacing and #29 quiet Dialog close fixed in source and the account site's patched package; release deferred (uncommitted)
- 2026-11-09 Personal info on the page bar and Silicon UI Cards; a settings list request drafted for Silicon UI (uncommitted, web/radix-type)
- 2026-11-09 Radix undone: Silicon UI's typography in Hanken everywhere with our colours, no [data-silicon-ui] wrapper; the type lab and Edit text in the dev panel replace the type sets and the font lab (uncommitted, web/radix-type)
- 2026-11-09 Radix Themes' scale and light Slate in Inter made the site's system in styles/tokens.css (uncommitted, web/radix-type)
- 2026-11-09 Needs you: the device's age under its question, neutral count (uncommitted, web/home-type-needs)
- 2026-11-09 Linear as a fourth dev type set (uncommitted, web/home-type-needs)
- 2026-11-08 Font lab adds body size, weight, letter spacing and line height controls, saved with its existing settings and included in Copy CSS (uncommitted, web/home-type-needs)
- 2026-11-08 Select option highlight aligned in the account site's installed Silicon UI package; Font lab can link display and body fonts (uncommitted, web/home-type-needs)
- 2026-11-08 Four type sizes; Needs you as the countdown list (uncommitted, web/home-type-needs)
- 2026-11-06 Eight-role type scale and a dev type inspector (uncommitted)
- 2026-11-01 Home round two: the introduction as one bordered banner ("One Account for Your Silicons & Apps", round soft dismiss), the ring's spin, breathing halo and click glow, Your apps as simple white cards with Phosphor watermarks, dark Open and new lines (this commit)
- 2026-10-31 Home from a blank canvas: shell, greeting, Needs you, the introduction's cards, Your Silicons and Your apps, dev states panel (44e0dd0)
- 2026-10-30 Needs you lab (/__needs); Home's Needs you as the picked checklist with requests above it (uncommitted)
- 2026-10-30 Inset shell; system font; Carbon pixel avatars by default with an editor in Personal info (save uploads it as the photo) (uncommitted)
- 2026-10-30 Personal info to the prototype: Profile and Contact boxes from its own CSS, whole rows opening their editors by address (uncommitted)
- 2026-10-30 Home to the prototype's element design (cards, rows, icon tiles, Silicon marks, ring, introduction, tiles) in its states; blue accent; Hanken everywhere with a dev font switch; the prototype rules (uncommitted)
- 2026-10-30 Content layout rule on every account page: Page's narrow centred column, aside (Home) and an action's animated side column (SidePanel: a Silicon, Create a Silicon); page and section titles at Home's scale; Surface and SettingsGroup as tiles (uncommitted)
- 2026-10-30 Content layout rule written and prototyped: "Aside on action" in /__layouts (the column glides aside as the side column opens; a bottom drawer under 1024 px) (uncommitted)
- 2026-10-30 Flat shell, tiles, column + aside from the layout lab: the live shell has no panel, and Home's blocks are tiles in a main and a side column with Your details (uncommitted)
- 2026-10-30 Layout lab at /__layouts: shell, sidebar, element and content layouts explored in the loading state (17709c2)
- 2026-10-29 Local avatars show their photos: in development the CSP allows the stack's default mock Iris
- 2026-10-29 Silicon UI 0.4.0: faster motion and fluid hover; no site code changes needed
- 2026-10-29 Coherence pass after Anil's review: page panel on a grey canvas; Home in one centred column, one type scale, one card style; Needs you as rows with the recovery-phone check
- 2026-10-29 Home from the prototype: greeting with id, Needs you (warning) or "You're all set", dismissible introduction, Your Silicons (2 + New Silicon), Your apps (4); the identity card moved to /personal (Personal info in the sidebar)
- 2026-10-29 Shell from the prototype: NavList sidebar (Home, Silicons with a waiting count, Connected apps, Security; Developers and Docs at its foot), sticky top bar with "Search your account", bottom sheet under 900 px; dock and its tokens removed; next/link via SiliconProvider (uncommitted)
- 2026-10-29 Prototype v7 mapped to Silicon UI and routes (prototype-map.md); API gaps listed for developers (api-gaps.md) (uncommitted)
- 2026-10-18 Landing as a full landing page: 10 sections on a 12-column frame, sample identity card hero, consent still, FAQ (uncommitted)
- 2026-10-18 Brand assets neutral: app icon on grey #E3E3E3, og image on #FCFCFC in Geist and Hanken (uncommitted)
- 2026-10-18 Silicon UI fonts only: Geist titles and wordmark, Hanken text; serif and pixel faces removed (uncommitted)
- 2026-10-18 Landing rebuilt from the audit, Carbons first: hero, three Carbon reasons, Silicon steps with the STK alert; Docs moved to the footer (uncommitted)
- 2026-10-18 No beige: #FCFCFC page, neutral greys from Silicon UI; docs checklist tick on lucide Check; landing audit written (uncommitted)
- 2026-10-18 Identity card as a form: every element is a field, decoration removed (uncommitted)
- 2026-10-17 Proofs inside Access: each app card lists its live user verifications with Revoke; /proofs has a back link to Apps (uncommitted)
- 2026-10-17 Security pillar: sessions moved from Settings to /sign-in-methods with a way to Activity ("Silicon UI 0.3, Hanken, neutral accent and the Security pillar")
- 2026-10-17 Silicon UI 0.3.0 from npm; Hanken Grotesk body font; neutral ink accent; raw z-index on layer tokens (same commit)
- 2026-10-12 Four pillars in the dock, Developers/Docs in the top bar, attention strip, identity card trim (2f2c184,
  not yet on origin)

- 2026-12-14 · Hosted sign-in review implemented for apps, interfaces and terminals. Keep the approval list compact,
  auto-skip previously covered requests and test the transfer with slow artwork and reduced motion.
- 2026-12-14 · Compact Interface rows reviewed with real logos, missing descriptions and long permissions.
- 2026-12-14 · Reviewed the five-second sign-in animation from individual details to a locked confirmation,
  including reduced motion and the largest selection of seven fields.
- 2026-12-15 · Applied the One line motion and Team of Silicons header mark to hosted sign-in.
- 2026-12-15 · Added a staggered entrance, a pause before the approved details gather and a 1.5-second
  hold once the last lock closes.
- 2026-12-15 · Indented Interface permissions and kept dividers between apps. Review the proposed
  [access summary and editing flow](interface-permissions.md) before changing how access is granted.
- 2026-12-15 · Aligned multiline permission labels at the first line and corrected the site’s checkbox offset.
- 2026-12-15 · Fit hosted sign-in to the visible viewport. Long forms and permission lists scroll internally
  while the step actions and Powered by Silicon Accounts stay in view.
- 2026-12-15 · Kept the Powered by squircle outside the sign-in card and gave Deny a soft fill.
- 2026-12-15 · Tightened nested permission rows and left space before the next app’s divider.
