# Silicon Accounts production

Last updated: 2027-01-02

## What this is

How Silicon Accounts reaches production, and the record of what was released. Since 26 December 2026 the server runs on
the shared cluster in Mumbai (`ap-south-1`), and is released from there. Before that it ran on one host in Ohio
(`us-east-2`). This folder still holds that host's files, and the sections about it say so.

## How a release works today

**The server.** GitHub releases it, nobody runs a command:

1. A merge into `staging` builds and tests the image. Nothing goes live.
2. A merge of `staging` into `main` takes that same image live, but only while the GitHub variable `SILICON_DEPLOYS` is
   `on`. **Check the variable before you merge.**
3. `migrate` runs once, new copies start next to the old ones, and a job watches them for 15 minutes. If something is
   wrong, the last good version comes back by itself.

What counts as trouble, and what to do when a run is red, is in
[DEPLOYS.md](https://github.com/teamofsilicons/silicon-infrastructure/blob/main/DEPLOYS.md) of silicon-infrastructure.

**The two web sites.** Vercel publishes them when a change is merged to `main`, whatever `SILICON_DEPLOYS` says
(see "Front ends on Vercel").

## Settings and addresses

- What the server needs is listed in [`pod.yaml`](pod.yaml). The values are in silicon-infrastructure, in
  `apps/accounts/production/settings.yaml`; the secrets are in AWS Parameter Store. Their meaning is in
  [`.env.example`](../.env.example).
- How to build and try the image yourself is in [pods/README.md](pods/README.md).
- Each web site's settings are in its Vercel project.

## Where data is kept

In one PostgreSQL server on AWS in Mumbai. It can be brought back to any minute of the last 14 days, except about the
last ten minutes.

## Things that surprise people

- A merge to `main` releases the server and the account site together, when `SILICON_DEPLOYS` is `on` (see "Front ends on
  Vercel"). The developer site is another repository: release this one first when a page there needs a new API route.
- The old version keeps answering while `migrate` runs and the new copies start, so a migration may only add things.
  Even a new column is too much where the old version reads whole rows (`select a.*`): Postgres refuses its prepared
  statements then, and those requests fail until the old copies are gone. Name the columns in every query.
- A new version of the command line or the client crate is published by the same release. Raise the version and write its notes; a push to `staging` then builds and starts every package, and after a merge to `main`, once the backend was watched for 15 minutes, exactly these files are published. [`deploy/packages.toml`](../deploy/packages.toml) says what that is, and [DEPLOYS.md](https://github.com/teamofsilicons/silicon-infrastructure/blob/main/DEPLOYS.md#packages) how it works and what to do when it stops.
- `production.json`, `install.py`, `package.py`, `stack.json` and both `Caddyfile`s belong to the old host.
- The dated sections below say what was true on that day.
- The change of account UUIDs is a separate offline job, never part of a normal release.

## Details

### The old host in Ohio

Until 26 December 2026. "This host" in the sections below means this one.

`package.py` packed the ARM64 programs with Caddy, `install.py` and the `Caddyfile` into one archive. On the host,
`install.py` checked it, wrote the settings to `/etc/accounts/api.env`, saved a copy of the database, ran the migrations
and started the services. Its tests still run: `python3 -m unittest discover -s deploy`.

AWS profile `silicon-production`, account `234951665042`, region `us-east-2`.
`stack.json` provisions a dedicated ARM64 EC2 host, encrypted retained disk,
fixed public IP, SSM administration (no SSH ingress), private release/backup
bucket, and an instance role scoped to the Accounts secret and bucket.

The host answers `backend.accounts.teamofsilicons.com` and serves no pages. It runs only the
Rust services (the Accounts API and the Apps mail bridge), Caddy and PostgreSQL, as separate
systemd users. PostgreSQL and application ports bind to loopback; only HTTP/HTTPS are public.
Caddy overwrites incoming X-Forwarded-For with the actual peer address. Production secrets
reside in Secrets Manager and root-only environment files. Both front ends are on Vercel (next
section).

| Setting in the secret | Production value | What it is |
| --- | --- | --- |
| `ACCOUNTS_PUBLIC_URL` | `https://accounts.teamofsilicons.com` | the pages, and the token issuer (`iss`). It never changes: apps and clouds know Accounts by it |
| `SILICON_ACCOUNTS_BACKEND_URL` | `https://backend.accounts.teamofsilicons.com` | this host, as handed out to programs |
| `ACCOUNTS_SITE_KEY` | a random value of at least 32 characters, the same in the developer site's Vercel project | lets the developer site name each visitor's address |
| `SILICON_DEVELOPERS_URL` | `https://developers.teamofsilicons.com` | the developer site; its sign-in returns to exactly `/auth/callback` there |

Other apps' addresses have defaults (`crates/core/src/endpoints.rs`, `.env.example`).
Preserve all unrelated DNS records.

### Front ends on Vercel

Since 2026-12-26. Vercel team `shubham-guptas-projects-7ecb7811`, functions in `bom1` (Mumbai), beside the server.

| Address | Repository | Vercel project |
| --- | --- | --- |
| accounts.teamofsilicons.com (and `/__interface`, the sign-in design preview) | this one, `web/` | `silicon-accounts-web` |
| developers.teamofsilicons.com | [silicon-developers](https://github.com/teamofsilicons/silicon-developers) | `silicon-developers` |

Both addresses point at Vercel in DNS (Namecheap). `backend.accounts` points at the server.

**The account site goes live with the server.** Its Vercel project builds the branch `website` and nothing else, and puts
every build live. The run of a merge to `main` moves that branch when the new copies of the server are ready, and moves it
back when the server fails its 15-minute watch. Nobody pushes to `website` by hand. The developer site has no server of its
own: Vercel builds its `main` and puts it live.

**How the pages reach the API.** The browser calls the server itself, at `backend.accounts`, and the sign-in cookies are that address's. The
site passes nothing on. It redirects (307) two kinds of address there (`web/lib/server/backend.ts`):

| On accounts.teamofsilicons.com | On backend.accounts | Why |
| --- | --- | --- |
| `/oauth/callback/google`, `/apple` | `/v1/oauth/callback/{provider}` | the public addresses registered with Google and Apple |
| `/.well-known/*`, except the two discovery documents and `security.txt` | the same | old links; programs use `backend.accounts` |

It answers `/.well-known/openid-configuration` and `/.well-known/oauth-authorization-server` itself, because clients look for them at the issuer. Any `/v1/*`
there is a 404 that names `backend.accounts`.

**Order of release.** The API first, then the site, about two minutes later: a page can only call what the API already
answers. In between, and after going back, the old pages meet the new API or the other way round, so both must work.

**Visitors' addresses.** Pages of the account site call the server themselves, so it sees the visitor's address. The
developer site's server calls for its visitors, so it sends the visitor's address in `X-Accounts-Visitor-Address`, and
proves it may with `ACCOUNTS_SITE_KEY`. Without the key on both sides, everybody on the developer site shares one address, and per-address limits (codes sent, wrong tries) would stop real people from signing in.

Each project's variables are in its Vercel settings. The developer site keeps session state in the DynamoDB table
`silicon-browser-sessions-production` and passes large uploads through the S3 bucket
`silicon-developers-uploads-234951665042` (files go after a day); it reaches both through the role `silicon-developers-web`,
which only that project's production can take. `https://developers.teamofsilicons.com/api/ready` checks both.

**Undo a bad release** after the watch: `deploys/back.sh accounts` in silicon-infrastructure for the server, and for a site
its Deployments in Vercel ("Promote" on the one before) or `vercel rollback --scope shubham-guptas-projects-7ecb7811`.
After a rollback there Vercel puts no new build live until somebody promotes one ("Undo Rollback").

**There is no way back to the old host.** The server is gone, and its address `3.138.98.112` belongs to another company
now. Never point a DNS record at it and never trust it in a setting.

### Release on the old host

Kept as a record of how it worked. Today's release is described at the top of this page.

1. Run workspace tests. Build API and migration binaries
   using `cargo zigbuild --locked --release --target aarch64-unknown-linux-gnu.2.34
   -p silicon-accounts-server --bin accounts-api --bin accounts-migrate --bin accounts-migrate-uuids`.
2. Download Caddy 2.11.7 ARM64 from the official release, verify the upstream
   checksum, and place the archive under ignored `.dev/production/`.
3. Commit source and run `python3 deploy/package.py`. Upload the archive under
   `releases/` in the stack bucket. Record SHA-256 and source revision.
4. Via SSM fetch the archive, verify SHA-256 before extracting `install.py`,
   then invoke it with `--archive`, `--sha256`, `--revision`, `--secret`, `--bucket`, `--region`.
   The installer retains a database dump before migration, migrates, switches the
   release symlink, installs `Caddyfile`, starts services, and checks local readiness. Secrets must never
   appear in SSM commands or output.
   Silicon Accounts records no telemetry: the installer leaves the retired
   `ACCOUNTS_TELEMETRY_ENABLED` and `ACCOUNTS_TELEMETRY_TABLE_KEY` out of
   `/etc/accounts/api.env` (printing their names) if the secret still holds them;
   remove them from the secret.
5. Verify `https://backend.accounts.teamofsilicons.com/readyz` and `/v1/meta` (`backend_url`, `public_url`),
   discovery on both addresses, developer authentication redirect and real provider flows. Provider console callbacks must include
   `https://accounts.teamofsilicons.com/oauth/callback/google` and `/apple`.
   A redirect reaching a provider is not proof of a completed sign-in.

### Change the signing key

Accounts signs access tokens and `id_token`s with one Ed25519 key. To change it without signing anybody out, let the new key count first and the old one count a little longer. Every step is a release of the settings, and each can wait as long as you like.

1. Make a key, and write down its public half:

   ```sh
   openssl genpkey -algorithm ed25519 -out new.pem
   openssl pkey -in new.pem -pubout -outform DER | tail -c 32 | openssl base64 -A | tr '+/' '-_' | tr -d '='
   ```

2. Set `ACCOUNTS_JWT_PUBLIC_KEYS` to `{"<new key id>":"<its public half>"}`. The new key is now published and accepted. Wait 10 minutes: apps keep our key list for 5.
3. Set `ACCOUNTS_JWT_PRIVATE_KEY` and `ACCOUNTS_JWT_KEY_ID` to the new key, and `ACCOUNTS_JWT_PUBLIC_KEYS` to the old key's id and public half (`x` in `/.well-known/jwks.json`).
4. After an hour no token of the old key is left. Empty `ACCOUNTS_JWT_PUBLIC_KEYS`, and delete `new.pem` and the old key.

If the old key leaked, don't list it in step 3. Its tokens stop working at once, and apps get new ones with their refresh tokens.

### Moving the pages to Vercel (old host)

`Caddyfile` no longer answers on accounts.teamofsilicons.com. Installing it while DNS still sends that address here
takes the sign-in pages down. Until the move is done, pack the release with

```sh
python3 deploy/package.py --while-dns-moves
```

It installs [Caddyfile.move](Caddyfile.move) instead: backend.accounts as in `Caddyfile`, and accounts as before the
move, with the pages fetched from Vercel.

Release the API this way first, then the site, then move the DNS record. A day after the record moved, install
`Caddyfile` and delete `Caddyfile.move`, its tests and the option.

### Backups and recovery of the old host

`accounts-backup.timer` sends hourly PostgreSQL custom dumps to the private bucket;
local copies expire after three days, S3 dumps after fourteen days. Bucket versioning
is enabled. Instance disk and backup bucket are retained on stack deletion;
termination protection is enabled. The initial single-host deployment has
host-level downtime risk and an hourly database recovery point.

For a code-only rollback, inspect `/opt/accounts/previous-release`, verify schema
compatibility, restore `/opt/accounts/current` to that release and restart the API
and Caddy services. Never roll back code blindly after a migration.
For database recovery, stop writers, restore a selected dump to a new database,
validate it, then deliberately change the configured database URL. Retain the old
database until verification completes.

The standard account UUID cutover is a separate offline operation. Follow
[the coordinated UUID runbook](../docs/operations/account-uuid-migration.md); the
installer applies only additive schema migrations and never backfills identities
automatically.

### Local Accounts frontend against production

`http://localhost:9100` is the explicit development origin for the Accounts frontend.
Keep it in `ACCOUNTS_EXTRA_ALLOWED_ORIGINS` in Secrets Manager and `/etc/accounts/api.env`.
Start the frontend with `scripts/dev-live.sh`. Its pages call `https://backend.accounts.teamofsilicons.com`, which to
the browser is another site than localhost, so the cookies do not go along: it shows signed-out pages only. Signing in
needs the local stack (`scripts/dev.sh`).

First-party Google/Apple flows returning to an explicitly allowed `http://localhost`
origin park their provider answer on the production API, redirect an opaque single-use
ticket to the local site, which redirects it to the API again, and require the original flow cookie there before
exchanging the provider code. The registered provider callback stays on production.
Other apps do not get this handoff. Do not add wildcard origins or disable cookie security.

### Automatic Silicon Accounts registration — 2026-11-06

Migration 0037 registers all non-deleted identities with `silicon-accounts` and installs an
account INSERT trigger for future registrations. Production now has 10/10 active Carbons
and 11/11 active Silicons registered. The deleted Silicon remains a tombstone without a new
membership. The migration creates no sessions or sign-in timestamps and grants no other app
access. Existing memberships are preserved.

The rollout changed only the embedded `accounts-migrate` binary in a verified copy of the
current composite release. API, web, Developer, Node, and Caddy files were unchanged; no
service restart was needed. Source is based on the deployed interface broker revision, not
the older `main` snapshot. Future full releases must include migrations 0029–0037 and retain
the current composite frontend builds. The historical component revisions in production.json
are not an authoritative description of this composite release.

Receipt: [verification-automatic-registration-2026-11-06.json](verification-automatic-registration-2026-11-06.json).
The predeployment PostgreSQL backup was verified and uploaded. Production checks covered
complete membership coverage, idempotent rerun, migration readiness, and Carbon/Silicon
creation in a rolled-back transaction. Local verification: 348 integration tests passed.

### Contacts basic directory access — 2026-11-06

The API now supports an explicit `ACCOUNTS_PROFILE_DIRECTORY_APP_IDS` operator grant, empty
by default. Production enables only `silicon-contacts`, persisted in the Accounts runtime
secret and service environment. This grants name/photo lookup for active identities with an
active Accounts registration; it grants no private contact fields or first-party sessions.

API source `afaf544a0a667e8ae7d556aa3e6c2cac8fd60a93` was built from the deployed registration/
interface broker source. Deployment preserved all other files in the current composite
release, including migration 0037, Accounts web, and Developer. Both API services passed
readiness. The integrated Contacts add-contact preview was verified in a production browser
as `si:saket-agents`, without saving a contact.

Receipt: [verification-contacts-directory-2026-11-06.json](verification-contacts-directory-2026-11-06.json).

### Silicon notifications through Ting — 2026-11-10

API and web source `869bb868e6b0` are live with migration 0038. The old API was
stopped before the verified backup and migration, so the previous callback sender
could not race the cutover. Runtime configuration, Node, Caddy and the deployed
Contacts, Interfaces, registration and chooser features were retained. All twelve
Accounts notification types registered in Ting. Verification using only
`si:saket-agents` covered idempotent consent enrollment, an accepted outbox send,
durable inbox retrieval and delivery to an authenticated terminal receiver.
The labelled probes did not change profile data or notify another account.

Developer source `2a12ead2b61d` additionally fixes the app list and workspace for
publishing authors without access to Accounts sign-in configuration. Silicon
Accounts' protected first-party record remains protected; its publishing authors
can manage the store listing, releases, authors and history through Silicon Apps.
The Developer overlay preserved API and account-site files byte for byte.

Receipt: [verification-ting-2026-11-10.json](verification-ting-2026-11-10.json).
Rust validation passed 1,029 tests; the single OpenAPI coverage failure is identical
on the deployed baseline `7f1aa7c`. Both sites passed builds, typecheck, lint and
production routing; web and Developer unit suites passed 29 and 97 tests.
Three browser checks covered publishing-only access, non-author denial and
existing package upload confirmation, with desktop/mobile visual review.
CLI 0.7.0 is published on all nine targets as production release
`70dd7da4-8ee6-46c3-8a8b-84357bc0de4e`. Packages passed native verification in
workflow run 42823876740, Linux server validation, and uploader attestation for
Windows/macOS. The receipt records package hashes and publication separately
from service deployment.

### Account site redesign (PR 23) — 2026-11-13

Release `accounts-redesign-b08d20a` (source `b08d20a`) is live: the account site redesign on Silicon UI
(teamofsilicons/silicon-accounts#23) merged onto the composite production source, which is the Ting
branch (`869bb86`) plus the live developer delta (`6844616`). It is a code-only overlay: API, web and
Developer files over `cells-ting-dev-68446168ce4e`, with Node, Caddy, configuration and the schema
(migration 38) unchanged. No migration ran. A verified predeployment backup was uploaded first.

Also in this release: Interfaces can no longer be granted Silicon Apps (app-management) tokens, both
sites run Next.js 16.4.6 (GHSA-2464-fhr4-w9xw, GHSA-673q-mjm6-r5xr, GHSA-p3m5-59mp-jv5r), and the
developer site's zod is 4.6.6 (GHSA-mrhx-c7xc-m3w5). Production had no Interface or session that
named a privileged app.

Rollback is a symlink switch: no schema changed, so `/opt/accounts/previous-release` can be restored
directly. Receipt: [verification-redesign-2026-11-13.json](verification-redesign-2026-11-13.json).

### Audit fixes — 2026-11-13

Release `accounts-audit-c38050a` (source `c38050a`) replaced `accounts-redesign-b08d20a` 35 minutes
later, the same way: a code-only overlay, schema unchanged at 38, verified backup first. It carries
104 fixes from a reviewed audit of every crate and both sites, among them: key sign-in no longer
outlives a concurrent key revocation; federation errors no longer reveal internal DNS; logs no
longer carry raw paths (tickets, device codes, emails); production refuses the internal tokens
.env.example used to publish (checked first: production's own tokens differ); the developer site's
API proxy caps request bodies; embeds no longer allow wildcard or plain-http framing origins; the
client library refuses id_tokens as access tokens. The OpenAPI document now covers every route.
Receipt: [verification-audit-2026-11-13.json](verification-audit-2026-11-13.json).

### Silicon UI 0.5.0 (PR 24) — 2026-11-13

Release `accounts-sui05-fb03b11` changes only the account site: Silicon UI 0.5.0 from npm, with the
local 0.4.0 patch removed (teamofsilicons/silicon-accounts#24). Every file the patch changed is
identical in 0.5.0 except a hint-size fallback that tokens.css overrides site-wide. API binaries and
the developer site are release `accounts-audit-c38050a`'s exact files (ApiSourceRevision and
DeveloperSourceRevision stay `c38050a`). Schema unchanged at 38; verified backup first; backup
`backups/predeploy-redesign-20261113T183320Z.dump`, SSM command `a83ebfaa-7202-424b-b79f-c0c095853160`.

On 2026-11-13 the 67 older releases and the staging archives (all also in S3 under `releases/`)
were deleted, keeping only `current` and `previous-release`: the root disk went from 92% to 17%
used. Caddy kept running from a deleted release's binary, byte-identical to the current one; its
next restart starts `/opt/accounts/current/bin/caddy`. Keep only a few releases from now on: each
is about 470 MB on a 40 GB disk.

### Developer site: historical 1–2 character app ids (PR 1) — 2026-11-13

Release `accounts-dev1-c985cdd` changes only the developer site: its Silicon Apps proxy accepts app ids of 1 to
30 characters, so the live `dm` app opens there (teamofsilicons/silicon-accounts#1). API binaries and
the account site are release `accounts-sui05-fb03b11`'s exact files. Schema unchanged at 38;
verified backup `backups/predeploy-redesign-20261113T200453Z.dump` first; SSM command `d18a3d81-ce23-4071-9815-df7a2b04e777`. Checked live:
`/api/apps/apps/dm` answers 401 signed_out like any other id, no longer 404 not_proxied.


### Account switcher and Silicon UI 0.6.0 (PR 25) — 2026-11-18

Release `dc18dd7` changes only the account site: the account switcher at the sidebar's foot, the full-height shell,
Allo and Silicon UI 0.6.0 (teamofsilicons/silicon-accounts#25), and the phone rule that keeps the sidebar hidden until
the sheet swaps in. It is a web overlay on the live release `9cce3f4`, whose API (`69b0a49`, organization authors) and
Developer (`9cce3f4`, invitee profile pictures) come from `codex/*` branches not yet merged to main; both were copied
byte for byte. Schema unchanged at 44; only `accounts-web` restarted (1.1 s), after a loopback preflight. The previous
build's 159 static files stay served for open tabs. Rollback: point `current` at `previous-release` and restart
`accounts-web`. SSM command `261180da-34fa-4afd-811f-a6ef306cffb6`. Receipt:
[verification-web-pr25-2026-11-18.json](verification-web-pr25-2026-11-18.json).

Later that day main took in those branches (`44ec852`, `dd13197`, `4762132`). Main at `4762132` has the same source
as every live component (web `dc18dd7`, API `69b0a49`, Developer `9cce3f4`), so a release built from main no longer
rolls anything back.

### Team of Silicons' default sign-in card (PR 26) — 2026-11-19

Release `60e4374` changes the account site and the developer site: apps that kept the default look (Briefcase today) sign
in on Team of Silicons' card, and the embed buttons, the SDK script and the developer site's branding preview paint the
default look with the site's colours (teamofsilicons/silicon-accounts#26). The card's Help, Privacy and Terms row is left
out (60e4374): those teamofsilicons.com pages answer 404. The development playgrounds answer 404 in production. It is a
web and Developer overlay on the live release `dc18dd7`: API (`69b0a49`), migrations, Caddy and Node copied byte for byte.
Schema unchanged at 44; verified backup `backups/20261119T155939Z.dump` first; only `accounts-web` and `accounts-developer` restarted
(1.4 s), after a loopback preflight of the new web server. The previous builds' static files stay served for open tabs.
Rollback: point `current` at `previous-release` (`dc18dd7`) and restart both units. SSM command `7db28e10-cfc3-4759-982c-82d544eb2c03`. Receipt:
[verification-web-pr26-2026-11-19.json](verification-web-pr26-2026-11-19.json).

### Passkeys for Carbon sign-in (PR 27) — 2026-11-24

Release `accounts-passkeys-bf1379c` (source `bf1379c`) is live with migration 0045: Carbons add passkeys on Security and
sign in with them on every hosted sign-in page (teamofsilicons/silicon-accounts#27, with 3118014: the sign-in page asks
for passkey options one at a time). PR 27 is merged (97af13e), so main has the live source plus these records. It is an
API, migrations, web and Developer overlay on the live release `60e4374` ([passkeys-cutover.py](passkeys-cutover.py)):
Node, Caddy, `/etc/accounts` and the `accounts-*` units kept byte for byte (hash-checked), the previous builds' static
files kept for open tabs. Verified backup `backups/predeploy-passkeys-20261123T212330Z.dump` first; the live API kept
serving through the backup and migration (0045 only adds `passkeys` and `passkey_registrations`); schema 44 → 45; then
`accounts-api`, `accounts-web` and `accounts-developer` restarted and passed local readiness. The cutover stopped at its
last step: it wrote `previous-release` as a file, which is a symlink on this host. Nothing rolled back (every check
before it had passed); the symlink was repointed from `dc18dd7` to `60e4374` separately and the script now replaces it.
Rollback is a symlink switch to `previous-release` (0045 is additive; the old code ignores the new tables). SSM commands
`30214a69-5cdf-42e2-8d46-7ad637e1f631` (activation) and `c878678c-457b-4af4-ba39-4ba06fb23868` (symlink and receipt).
Briefcase's live sign-in shows Sign In with a Passkey at 1440 and 390 with no console errors. Receipt:
[verification-passkeys-2026-11-24.json](verification-passkeys-2026-11-24.json).

### Twilio Verify for SMS OTP — 2026-11-24

Release `accounts-twilio-verify-e02a2f5` (source `e02a2f5`) is live as an API-only overlay on `accounts-passkeys-bf1379c`
([twilio-verify-cutover.py](twilio-verify-cutover.py)): SMS OTP sends and code checks now go through Twilio Verify v2
(`ACCOUNTS_TWILIO_VERIFY_SERVICE_SID`, service `VAc1f4...ebe082` renamed from `"Silicon IAM"` to `"Silicon Accounts"`),
replacing the empty Programmable Messaging service (`MG1224...6b4cc7`, which had been failing with Twilio error `21704`).
Web, Developer, migrations (schema unchanged at 45), Node, Caddy, and all systemd units were kept byte for byte.
Verified backup `backups/predeploy-twilio-verify-20261124T183202Z.dump` uploaded first; Secrets Manager updated
(`addd98c1-fc39-49ab-8f88-db27285ab5e4`) and `/etc/accounts/api.env` refreshed; only `accounts-api` restarted and
passed local and public readiness. Rollback: point `current` at `previous-release` (`accounts-passkeys-bf1379c`) and
restart `accounts-api`. SSM command `3f986e72-44f9-428a-a830-476f88a270f2`. Receipt:
[verification-twilio-verify-2026-11-24.json](verification-twilio-verify-2026-11-24.json).

### AppShell and PageBar on Silicon UI 0.7 (PRs 29 and 30) — 2026-11-28

Release `accounts-web-pr30-782b373` (source `782b373`, main) changes only the account site: the shell is Silicon UI
0.7's AppShell with 0.7.1's AccountMenu as the account row (teamofsilicons/silicon-accounts#29), and every page's bar is
0.7.2's PageBar (teamofsilicons/silicon-accounts#30). Both were opened against `compact` and merged into main instead
(`2e0e19a`, `782b373`), so compact's `2834cf6` (Old sign-ins: API and migration 0046) is not released. Main now has the
source of every live component. It is a web overlay on `accounts-twilio-verify-e02a2f5` ([web-cutover.py](web-cutover.py)):
every file outside `web/` compared equal to the baseline, `/etc/accounts` and the `accounts-*` units hash-checked, the
previous builds' 702 static files kept for open tabs. Schema unchanged at 45 and the database untouched, so no backup.
The new server answered on loopback port 18590 first; only `accounts-web` restarted (1.4 s). Two earlier runs stopped
before switching: a failed transient `accounts-web-preflight` unit from PR 26 was still loaded (preflight units are now
named by time), then the repacked archive had not reached S3. Rollback: point `current` at `previous-release`
(`accounts-twilio-verify-e02a2f5`) and restart `accounts-web`. SSM command `2fda7e20-2403-4b30-b078-9837bf5ba951`.
Receipt: [verification-web-pr30-2026-11-28.json](verification-web-pr30-2026-11-28.json).

### Interfaces manage their users' Silicons (PR 32) — 2026-12-05

Release `accounts-interface-silicons-c5e8bdc` (source `c5e8bdc`, main) lets an interface create and manage its user's
Silicons under `/v1/interface-accounts/me/silicons` with the account management app's token, when the user turns on the
optional scope `silicons.manage` on the consent screen (teamofsilicons/silicon-accounts#32). It is an API and web overlay
on `accounts-web-pr30-782b373` ([interface-silicons-cutover.py](interface-silicons-cutover.py)): `bin/accounts-api` and
`web/` replaced, every other file compared equal to the baseline, `/etc/accounts` and the `accounts-*` units hash-checked,
the previous builds' 706 static files kept for open tabs. Schema unchanged at 45. Verified backup
`backups/predeploy-interface-silicons-20261205T100700Z.dump` first; the new web server answered on loopback port 18590,
then only `accounts-api` and `accounts-web` restarted (1.3 s). The new routes answer 401 `access_token_required` without a
token (404 before) and refuse cross-origin preflight; the profile routes keep theirs. The developer-portal Silicon sign-in
release staged that morning (`accounts-developer-silicons-4c9e410`) had been rolled back and is not in this release.
Rollback: point `current` at `previous-release` (`accounts-web-pr30-782b373`) and restart `accounts-api` and
`accounts-web`. SSM command `9f05ef11-6d6f-4cc9-ab54-e6a657d90940`. Receipt:
[verification-interface-silicons-2026-12-05.json](verification-interface-silicons-2026-12-05.json).

### Other identity providers, in both directions (PR 33) — 2026-12-10

Release `accounts-identity-providers-cf11110` (source `cf11110`, main; binaries built from `bab5156`, which differs only in
the cutover script) lets a Silicon sign in with a token from Microsoft Entra, Okta, Google Cloud or AWS, and lets other
services accept a Silicon's identity token (teamofsilicons/silicon-accounts#33). New public answers:
`GET /v1/federation/providers`, `/.well-known/spiffe-bundle.json` and `/.well-known/oauth-authorization-server`. It is an
API and developer-site overlay on `accounts-interface-silicons-c5e8bdc`
([identity-providers-cutover.py](identity-providers-cutover.py)): `bin/accounts-api` and `developer/` replaced (the docs
live there; the account site redirects `/docs` and was not rebuilt), every other file compared equal to the baseline,
`/etc/accounts` and the `accounts-*` units hash-checked, the previous developer builds' 287 static files kept for open
tabs. Schema unchanged at 45. Verified backup `backups/predeploy-identity-providers-20261210T160017Z.dump` first; the new
developer server answered both new guides on loopback port 18600, then only `accounts-api` and `accounts-developer`
restarted (1.7 s).

The first run (SSM `76f137fd-7b53-48b8-a96e-41f2e75ee433`, release `accounts-identity-providers-bab5156`) switched, failed
the script's own check on a wrong field name and switched itself back; that unused release directory remains on the host.
Not run on production: a sign-in with a real provider token. Okta was run against a real free org on a local server;
Entra, Google Cloud and AWS are from their documentation, and the guides say so. Rollback: point `current` at
`previous-release` (`accounts-interface-silicons-c5e8bdc`) and restart `accounts-api` and `accounts-developer`. SSM
command `40a3ad51-5906-478d-a7f2-fda2e8bea64d`. Receipt:
[verification-identity-providers-2026-12-10.json](verification-identity-providers-2026-12-10.json).

### A directory app lists its users' Silicons (PR 34) — 2026-12-10

Release `accounts-app-silicons-a727fc5` (source `a727fc5`, main; the binary was built from `1244900`, whose tree is the
same) adds `GET /v1/accounts/{uuid}/silicons`: an app in `ACCOUNTS_PROFILE_DIRECTORY_APP_IDS` lists the Silicons of one
of its own active users, each as its lookup answers (teamofsilicons/silicon-accounts#34). Any other app gets 403
`directory_app_only`. It is an API-only overlay on `accounts-identity-providers-cf11110`
([app-silicons-cutover.py](app-silicons-cutover.py)): `bin/accounts-api` replaced, every other file compared equal to
the baseline, `/etc/accounts` and the `accounts-*` units hash-checked. Schema unchanged at 45. Verified backup
`backups/predeploy-app-silicons-20261210T202638Z.dump` first, then only `accounts-api` restarted (1.2 s).

The grant itself changed a few hours earlier the same day: production now enables `silicon-contacts` and
`silicon-payments` (the service environment and the runtime secret; SSM `5d8dc163-cf8a-4ce2-bc72-9a4c6b2016ac`), so
Silicon Payments reads names and photos and, with this release, lists a Carbon's Silicons on its Budgets page. Called
from the Payments host with its own credentials, the list for one Carbon answered its Silicons with names and photos.

Not run on production: the 403 for an app outside the grant (the test covers it). The developer site was not rebuilt,
so the public API reference page shows the route only after its next release; `openapi.json` does now. Rollback: point
`current` at `previous-release` (`accounts-identity-providers-cf11110`) and restart `accounts-api`. SSM command
`48b511b7-6695-4ff2-9a5a-64688f863ed3`. Receipt:
[verification-app-silicons-2026-12-10.json](verification-app-silicons-2026-12-10.json).

### Accounts CLI 0.8.0 and Rust client 0.9.0 — 2026-12-12

CLI 0.8.0 (source `cf11110`) is published on all nine targets as production release
`1dcbd98d-6266-427a-8a62-d4bef6e7ebca`, promoted from development release `b0026d2e-4a76-4203-af4f-d006578eff58`. It has
the commands the 2026-12-10 guides use: `silicon trust add --entra | --entra-v1 | --okta | --google | --aws` with
`--principal`, `silicon trust providers`, the PROVIDER column in `trust list`, and `token identity --spiffe`. The
packages passed native verification in workflow run 48587619330 and matched their checksum files; a fresh public install
on macOS ARM64 gave `silicon-accounts 0.8.0`. `silicon-accounts-client` 0.9.0 and `silicon-accounts-cli` 0.8.0 are on
crates.io from the same commit. The service was not touched. Receipt:
[verification-cli-0.8.0-2026-12-12.json](verification-cli-0.8.0-2026-12-12.json).

### Hosted sign-in and terminal approval · 2026-12-15

Release `accounts-hosted-sign-in-3aa3398` updates the account site, API and migration runner.
The [cutover](hosted-sign-in-cutover.py) verified the backup, preflighted the web build on loopback,
applied 0046 and restarted the API before the web client. The prior build's 796 static files remain
available for open tabs. The developer site, Caddy, Node, runtime settings and published CLI are unchanged.
Older clients can omit the new terminal fields.

To roll back, point `/opt/accounts/current` at the previous release `accounts-app-silicons-a727fc5`
and restart `accounts-web` and `accounts-api`. Both new columns are nullable and the previous code ignores
them. See the [release receipt](verification-hosted-sign-in-2026-12-15.json) for checksums, backup and checks.

### Sign-in animation timing · 2026-12-15

The [web overlay](web-cutover.py) for `accounts-sign-in-entry-e5fc921` changes how approved details
appear and returns to the app 1.5 seconds after the last lock closes. Only `accounts-web` restarted.
The outgoing process exceeded the 45-second stop timeout. Caddy recorded eight HTTP 502 responses during
the switch. The new build passed all 16 public checks. See the [release receipt](verification-sign-in-entry-2026-12-15.json)
for the affected routes and verification results.

To roll back this change, point `/opt/accounts/current` at `accounts-hosted-sign-in-3aa3398` in the
releases directory and restart `accounts-web`. The API and schema are unchanged.

### Hosted sign-in layout · 2026-12-15

The [release of `accounts-sign-in-layout-d3d3d5d`](verification-sign-in-layout-2026-12-15.json)
groups Interface permissions under each app and keeps the current actions and attribution visible.
The only API change is the HTML and CSS for a provider error without a valid flow. Schema 46 and
the permission model are unchanged.

The [cutover](sign-in-layout-cutover.py) served a temporary copy of both services during the restart.
Build both copies of the site from the same source with the same public URLs. The regular build uses
`http://127.0.0.1:8589` for `ACCOUNTS_API_URL` and the temporary build uses `http://127.0.0.1:18589`.
The archive includes the temporary build’s changed files in `warm/`. Caddy served this build on
port 18590 with the temporary API’s workers disabled. The switch took 6.8 seconds.
Both temporary services stopped after routing returned to the primary services. All 17 public
checks passed and the proxy journal showed no gateway errors during the switch.

To roll back, restore `/opt/accounts/current` to `/opt/accounts/releases/accounts-sign-in-entry-e5fc921`
and restart `accounts-api` and `accounts-web`. No migration is needed.

### Public consent preview — 2026-12-16

[The consent demo](https://accounts.teamofsilicons.com/__interface) runs separately from the account site.
The host was already serving `accounts-sign-in-layout-d3d3d5d`, newer than the release in production.json.
That source was unavailable on origin. Keep the live sign-in work when reconciling the next full release.
The preview leaves `/opt/accounts/current`, the API, hosted sign-in, Developer and the database in place.

PR 37 made the demo from PR 36 public. The active preview comes from PR 38 at `7869138`, built with
`ACCOUNTS_ISOLATED_PREVIEW=1`. It serves a 103,562-byte WebP of the original 2,188,522-byte background.
The standalone bundle includes `.next/static` and `public`. A dedicated systemd service
`accounts-consent-preview` runs it from `/opt/accounts/consent-preview-7869138/web` on 127.0.0.1 port 18596
with a dynamic user, no account environment file and the current release's Node runtime. Caddy serves the
preview's compressed chunks at `/__interface/_next/static/*` and the image at `/banner/bg-131.webp`.
It proxies GET and HEAD for `/__interface`
without Cookie, Authorization or Set-Cookie. Other routes continue through the original handlers.
A full install regenerates the Caddyfiles. When the main web release includes the preview and the live
sign-in changes together, use its default build without the isolated prefix and retire the separate service.

To undo this deployment, remove the block from `# Consent preview 7869138` through `# End consent preview`
in both `/etc/accounts/Caddyfile` and `/etc/accounts-caddy/Caddyfile`. The preview directory contains
`Caddyfile.before` and `Caddyfile.active` for comparison. Preserve later edits. Validate the active file
with Caddy, reload `accounts-caddy`, verify the main site and disable and stop `accounts-consent-preview`.
See the [release receipt](verification-consent-preview-2026-12-16.json).

### Signed-out landing pages · 2026-12-22

[The landing release](verification-landing-2026-12-22.json) serves the reading page, Silk split,
Duet, pricing, audience pages and guides. Only the web service restarted. The API, database,
Developer and separate consent preview stayed in place.

The archive combines the file checks in `web-cutover.py` with the warm handoff in
`sign-in-layout-cutover.py`. Keep the preflight site on port 18590 serving during the restart.
Use the live Caddy JSON for the temporary route and check that only the web upstream changes.
Adapting a Caddyfile at a different path also changes the consent preview's file hiding rules.
Restore the original proxy before stopping the temporary site.

To roll back, restore `/opt/accounts/current` to `/opt/accounts/releases/accounts-sign-in-layout-d3d3d5d`
and restart `accounts-web`. Both releases use schema 46.

### Silicon Cells removed from the developer site · 2026-12-25

Release `accounts-developer-66fc6a3` (source `66fc6a3`, main) takes the Cells pages, `/api/cells/*` and every Cells control out of
the developer site (teamofsilicons/silicon-accounts#42). Only `accounts-developer` restarted.

The developer site does not run from `/opt/accounts/current`. The systemd drop-in
`/etc/systemd/system/accounts-developer.service.d/50-apps-mcp.conf` names its release directory, so switching `current` alone
leaves it unchanged. Before this release it named `accounts-mcp-82c621d`, whose source matched main. Keep that directory:
`accounts-apps-mail` still runs its API binary. `/etc/accounts/developer-interface-cells.env` is now ignored and kept for rollback.

To roll back, copy `50-apps-mcp.conf.before` from the release directory over the drop-in, run `systemctl daemon-reload` and
restart `accounts-developer`. See the [release receipt](verification-developer-cells-removal-2026-12-25.json).
