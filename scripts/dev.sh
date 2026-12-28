#!/usr/bin/env bash
# The whole local Silicon Accounts stack, one command:
#
#   Postgres (scripts/dev-db.sh) → accounts-migrate → accounts-seed (testkit/fake-apps.json)
#   → testkit (mock Google/Apple, mock Postmark/Twilio, the fake app server, mock Iris, the stand-in Silicon Apps API)
#   → accounts-api on 127.0.0.1:8589, wired to the mocks (ACCOUNTS_DELIVERY=providers, dev outbox on, the default
#     profile photos from mock Iris, so no page loads anything from the internet)
#   → the account site (Next.js, web/) on http://localhost:8590: the public origin. It serves the
#     pages, and they call accounts-api at its own address, http://localhost:8589 (SILICON_ACCOUNTS_BACKEND_URL), as in
#     production. Open the pages on localhost, not 127.0.0.1: that is another site to the browser, so no cookie goes along.
#   → the developer platform (Next.js, the silicon-developers repository) on http://localhost:8600, when it is checked
#     out beside this one (../silicon-developers) or ACCOUNTS_DEVELOPER_DIR names it:
#     its Next server signs Carbons in through the account site (first-party app `developer`) and calls
#     accounts-api server to server. accounts-api gets SILICON_DEVELOPERS_URL so the developer platform's sign-ins may return to
#     {its URL}/auth/callback. Its publishing calls go to the Silicon Apps API at SILICON_APPS_BACKEND_URL (below): the testkit's
#     stand-in by default, or with --apps=on the sibling silicon-apps checkout's apps-server, trusting this stack's
#     accounts site, so the apps workspace and publishing work end to end.
#
#   scripts/dev.sh               run in the foreground; Ctrl-C stops everything it started
#   scripts/dev.sh --detach      start in the background, print the URLs and return
#                                (stop it with scripts/stop.sh)
#   scripts/dev.sh --prod        run the site as a production build: pnpm -C web build, then the standalone server
#                                production runs (node <build dir>/standalone/server.js, with <build dir>/static and
#                                public/ copied beside it)
#   scripts/dev.sh --web=MODE    what serves the public origin:
#       auto      (default) next when web/package.json depends on "next", else none (with a warning)
#       next      the Next.js site: `pnpm -C web dev` (or build + start with --prod)
#       proxy     scripts/dev-proxy.mjs, a stand-in without pages: redirects the provider callbacks and answers
#                 /.well-known/* as the site does (proves the API with a separate site without building it)
#       external  nothing; you run the site yourself:
#                 PORT=8590 SILICON_ACCOUNTS_BACKEND_URL=http://localhost:8589 pnpm -C web dev
#       none      API only: the public URL is accounts-api's own origin (http://localhost:8589)
#   scripts/dev.sh --developer=MODE   the developer platform (../silicon-developers):
#       auto      (default) start it when its package.json depends on "next" and the site mode is next
#                 (its sign-in goes through the account site's hosted pages)
#       on        always start it (fails when there is no checkout)
#       off       never start it
#   scripts/dev.sh --apps=MODE        the Silicon Apps API the developer platform publishes through (SILICON_APPS_BACKEND_URL):
#       stand-in  (default) the testkit's stand-in on APPS_API_PORT (testkit/src/mock-silicon-apps.ts): it lists no
#                 apps and creates none, so the apps workspace loads and nothing leaves the machine
#       on        start $SILICON_APPS_DIR's apps-server on APPS_API_PORT, trusting this stack's accounts site
#                 (SILICON_ACCOUNTS_BACKEND_URL = its accounts-api), its data in .dev/apps/<ACCOUNTS_PORT>/; accounts-api and it share
#                 a per-stack ACCOUNTS_INTERNAL_TOKEN (local only) for creating apps
#       off       start nothing: the developer platform calls SILICON_APPS_BACKEND_URL as you give it (the default when you set
#                 SILICON_APPS_BACKEND_URL). An Apps API that trusts another Silicon Accounts refuses this stack's tokens, and the
#                 developer platform says so on its pages
#   scripts/dev.sh --api-only    same as --web=none;   scripts/dev.sh --proxy   same as --web=proxy
#   scripts/dev.sh --no-build    use the binaries that are already built (skip cargo build)
#   scripts/dev.sh --release     build and run the release binaries
#   scripts/dev.sh --reseed      re-apply every fake app's sign-in setup and webhook (accounts-seed --force)
#   scripts/dev.sh --reset-db    drop and recreate the database first (all local data is lost)
#
# Idempotent: running it again stops the stack it started before on the same ports, applies
# pending migrations, seeds (existing apps keep their users and setup) and starts again.
# Postgres keeps running afterwards (scripts/stop.sh --db stops it too).
#
# Environment (defaults in brackets) — set them to run a second stack on other ports:
#   ACCOUNTS_PORT [8590] (the public site)   ACCOUNTS_API_PORT [8589] (accounts-api)
#   MOCK_OIDC_PORT [8591]   MOCK_MESSAGING_PORT [8592]   FAKE_APPS_PORT [8593]   MOCK_IRIS_PORT [8594]
#   DEVELOPER_PORT [8600 on the default stack, else ACCOUNTS_PORT+5] (the developer platform)
#   SILICON_DEVELOPERS_URL [http://localhost:$DEVELOPER_PORT]   the developer platform's public URL (accounts-api's
#                redirect rule for the `developer` app, GET /v1/meta developer_url, and the developer site's own origin)
#   ACCOUNTS_DEVELOPER_DIR [../silicon-developers]   the developer platform's checkout
#   DEVELOPER_NEXT_DIST_DIR [like NEXT_DIST_DIR]   the developer platform's build directory inside its directory
#   APPS_API_PORT [ACCOUNTS_PORT+6]   the Silicon Apps API's port (the stand-in, or the real one with --apps=on)
#   SILICON_APPS_BACKEND_URL [http://127.0.0.1:$APPS_API_PORT]   where the developer platform calls Silicon Apps, server to server
#                (setting it means --apps=off unless --apps says otherwise)
#   SILICON_APPS_DIR [../silicon-apps]   the Silicon Apps checkout for --apps=on
#   APPS_SERVER_BIN [$SILICON_APPS_DIR/target/integration/debug/apps-server]   its built apps-server
#   ACCOUNTS_PGPORT [5444]  ACCOUNTS_DB_NAME [silicon_accounts]
#   ACCOUNTS_PUBLIC_URL [http://localhost:$ACCOUNTS_PORT; with --web=none http://localhost:$ACCOUNTS_API_PORT]
#   ACCOUNTS_EXTRA_ALLOWED_ORIGINS [the public URL's port on 127.0.0.1]
#   ACCOUNTS_TRUST_FORWARDED_FOR [true: accounts-api runs behind the site]
#   TESTKIT_ACCOUNTS_URL [the API]   how the fake apps reach Silicon Accounts server to server
#   ACCOUNTS_IRIS_BASE_URL [mock Iris: http://127.0.0.1:$MOCK_IRIS_PORT]   the default profile photos
#   ACCOUNTS_WEB_DIR [web]   the Next.js site to run (another checkout or a probe app)
#   NEXT_DIST_DIR [.next on port 8590, else .next-$ACCOUNTS_PORT]   the site's build directory inside the site's
#                directory: every stack builds into its own, so stacks running at the same time never share or
#                overwrite a build
#   ACCOUNTS_WEB_BUILD_SLOTS [2]   production builds of the site that may run at once across stacks (others wait)
#   CARGO_TARGET_DIR [target]   PG_BIN [/opt/homebrew/opt/postgresql@16/bin]
#
# Logs: .dev/logs/ (or .dev/logs/<ACCOUNTS_PORT>/ for a non-default port).
# State (pid files, the generated env, web.dist naming the site's build directory): .dev/run/<ACCOUNTS_PORT>/.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

usage() { awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "$0"; }

DETACH=0
BUILD=1
PROFILE=debug
RESEED=0
RESET_DB=0
PROD=0
WEB_MODE=auto
DEVELOPER_MODE=auto
APPS_MODE=""
for arg in "$@"; do
  case "$arg" in
    -d|--detach) DETACH=1 ;;
    --no-build) BUILD=0 ;;
    --release) PROFILE=release ;;
    --reseed) RESEED=1 ;;
    --reset-db) RESET_DB=1 ;;
    --prod) PROD=1 ;;
    --api-only) WEB_MODE=none ;;
    --proxy) WEB_MODE=proxy ;;
    --web=*) WEB_MODE="${arg#--web=}" ;;
    --developer=*) DEVELOPER_MODE="${arg#--developer=}" ;;
    --apps=*) APPS_MODE="${arg#--apps=}" ;;
    -h|--help) usage; exit 0 ;;
    *)
      echo "error: unknown argument '$arg'" >&2
      echo "hint: scripts/dev.sh [--detach] [--prod] [--web=auto|next|proxy|external|none] [--developer=auto|on|off] [--apps=off|on] [--api-only] [--proxy] [--no-build] [--release] [--reseed] [--reset-db]" >&2
      exit 2
      ;;
  esac
done
case "$WEB_MODE" in
  auto|next|proxy|external|none) ;;
  *)
    echo "error: --web=$WEB_MODE is not a mode" >&2
    echo "hint: use --web=auto, next, proxy, external or none (scripts/dev.sh --help explains each)" >&2
    exit 2
    ;;
esac
case "$DEVELOPER_MODE" in
  auto|on|off) ;;
  *)
    echo "error: --developer=$DEVELOPER_MODE is not a mode" >&2
    echo "hint: use --developer=auto, on or off (scripts/dev.sh --help explains each)" >&2
    exit 2
    ;;
esac
# An Apps API you name yourself (SILICON_APPS_BACKEND_URL) is used as it is; otherwise the testkit stands in for it.
if [ -z "$APPS_MODE" ]; then
  if [ -n "${SILICON_APPS_BACKEND_URL:-}" ]; then APPS_MODE=off; else APPS_MODE=stand-in; fi
fi
case "$APPS_MODE" in
  stand-in|on|off) ;;
  *)
    echo "error: --apps=$APPS_MODE is not a mode" >&2
    echo "hint: use --apps=stand-in, on or off (scripts/dev.sh --help explains each)" >&2
    exit 2
    ;;
esac

say() { printf 'dev: %s\n' "$*"; }
rel() { case "$1" in "$ROOT"/*) printf '%s' "${1#"$ROOT"/}" ;; *) printf '%s' "$1" ;; esac; }
warn() { printf 'dev: warning: %s\n' "$*" >&2; }
fail() {
  printf 'error: %s\n' "$1" >&2
  [ $# -gt 1 ] && printf 'hint: %s\n' "$2" >&2
  exit 1
}

WEB_DIR="${ACCOUNTS_WEB_DIR:-$ROOT/web}"
case "$WEB_DIR" in /*) ;; *) WEB_DIR="$ROOT/$WEB_DIR" ;; esac

DEVELOPER_DIR="${ACCOUNTS_DEVELOPER_DIR:-$(dirname "$ROOT")/silicon-developers}"
case "$DEVELOPER_DIR" in /*) ;; *) DEVELOPER_DIR="$ROOT/$DEVELOPER_DIR" ;; esac

# Does a directory hold a Next.js app (a "next" dependency in its package.json)?
has_next() {
  [ -f "$1/package.json" ] || return 1
  node -e '
    const p = require(process.argv[1]);
    const has = (d) => !!(d && Object.prototype.hasOwnProperty.call(d, "next"));
    process.exit(has(p.dependencies) || has(p.devDependencies) ? 0 : 1);
  ' "$1/package.json" 2>/dev/null
}
web_has_next() { has_next "$WEB_DIR"; }

if [ "$WEB_MODE" = auto ]; then
  if web_has_next; then
    WEB_MODE=next
  else
    WEB_MODE=none
    warn "$(rel "$WEB_DIR")/package.json has no \"next\" dependency yet, so there is no site to start: serving the API only (its own origin is the public URL). Use --web=proxy to put the site's proxy in front, or --web=external to run the site yourself."
  fi
fi
if [ "$WEB_MODE" = next ] && ! web_has_next; then
  fail "--web=next needs the Next.js site, but $(rel "$WEB_DIR")/package.json has no \"next\" dependency" \
    "build the site in web/ first, or use --web=proxy / --web=none"
fi
if [ "$PROD" = 1 ] && [ "$WEB_MODE" != next ]; then
  fail "--prod runs the Next.js site as a production build, but the site mode is '$WEB_MODE'" \
    "drop --prod, or use it with --web=next once web/ has its Next.js app"
fi

# The developer platform: on by default next to the Next.js site (its sign-in uses the site's hosted pages).
START_DEVELOPER=0
case "$DEVELOPER_MODE" in
  on)
    has_next "$DEVELOPER_DIR" || fail "--developer=on needs the developer platform, but $(rel "$DEVELOPER_DIR")/package.json has no \"next\" dependency" \
      "clone github.com/teamofsilicons/silicon-developers beside this repository, set ACCOUNTS_DEVELOPER_DIR, or use --developer=off"
    START_DEVELOPER=1
    ;;
  auto)
    if [ "$WEB_MODE" = next ] && has_next "$DEVELOPER_DIR"; then START_DEVELOPER=1; fi
    ;;
esac

ACCOUNTS_PORT="${ACCOUNTS_PORT:-8590}"
API_PORT="${ACCOUNTS_API_PORT:-8589}"
MOCK_OIDC_PORT="${MOCK_OIDC_PORT:-8591}"
MOCK_MESSAGING_PORT="${MOCK_MESSAGING_PORT:-8592}"
FAKE_APPS_PORT="${FAKE_APPS_PORT:-8593}"
MOCK_IRIS_PORT="${MOCK_IRIS_PORT:-8594}"
# The developer platform: 8600 next to the default site (its fixed local origin), else base+5 so stacks on port
# bases 10 apart (scripts/e2e.sh) never collide.
if [ "$ACCOUNTS_PORT" = 8590 ]; then DEFAULT_DEVELOPER_PORT=8600; else DEFAULT_DEVELOPER_PORT=$((ACCOUNTS_PORT + 5)); fi
DEVELOPER_PORT="${DEVELOPER_PORT:-$DEFAULT_DEVELOPER_PORT}"
# The Silicon Apps API: base+6 on every stack (8596 next to the default one), so a stack never sends its tokens to an
# Apps API that trusts another stack's Silicon Accounts (silicon-apps' own development port 4310 belongs to none).
APPS_API_PORT="${APPS_API_PORT:-$((ACCOUNTS_PORT + 6))}"
PGPORT="${ACCOUNTS_PGPORT:-5444}"
DB="${ACCOUNTS_DB_NAME:-silicon_accounts}"
PG_BIN="${PG_BIN:-/opt/homebrew/opt/postgresql@16/bin}"

for p in "$ACCOUNTS_PORT" "$API_PORT" "$MOCK_OIDC_PORT" "$MOCK_MESSAGING_PORT" "$FAKE_APPS_PORT" "$MOCK_IRIS_PORT" "$DEVELOPER_PORT" "$APPS_API_PORT" "$PGPORT"; do
  case "$p" in
    ''|*[!0-9]*) echo "error: ports must be numbers, got '$p'" >&2; exit 2 ;;
  esac
done
[ "$ACCOUNTS_PORT" != "$API_PORT" ] || fail "ACCOUNTS_PORT and ACCOUNTS_API_PORT are both $API_PORT" \
  "the site and accounts-api need their own ports, e.g. ACCOUNTS_PORT=8590 ACCOUNTS_API_PORT=8589"

# The public origin: the site (or its stand-in), or accounts-api itself when nothing fronts it.
if [ "$WEB_MODE" = none ]; then
  DEFAULT_PUBLIC_URL="http://localhost:$API_PORT"
else
  DEFAULT_PUBLIC_URL="http://localhost:$ACCOUNTS_PORT"
fi
PUBLIC_URL="${ACCOUNTS_PUBLIC_URL:-$DEFAULT_PUBLIC_URL}"
PUBLIC_URL="${PUBLIC_URL%/}"
public_port="$(node -e 'const u = new URL(process.argv[1]); process.stdout.write(u.port || (u.protocol === "https:" ? "443" : "80"))' "$PUBLIC_URL" 2>/dev/null || echo "$ACCOUNTS_PORT")"
EXTRA_ORIGINS="${ACCOUNTS_EXTRA_ALLOWED_ORIGINS-http://127.0.0.1:$public_port}"
TRUST_FORWARDED_FOR="${ACCOUNTS_TRUST_FORWARDED_FOR:-true}"
API_URL="http://127.0.0.1:$API_PORT"
# The backend's own address, as Accounts hands it out (photos, discovery, /v1/meta backend_url).
BACKEND_URL="${SILICON_ACCOUNTS_BACKEND_URL:-http://localhost:$API_PORT}"
BACKEND_URL="${BACKEND_URL%/}"
# Lets the developer platform's server tell accounts-api which visitor it calls for. Every local stack makes its own.
SITE_KEY="${ACCOUNTS_SITE_KEY:-local-stack-$ACCOUNTS_PORT-site-key-not-for-production}"
FRONT_URL="http://127.0.0.1:$ACCOUNTS_PORT"
TESTKIT_ACCOUNTS_URL="${TESTKIT_ACCOUNTS_URL:-$API_URL}"
DB_URL="postgres://postgres@127.0.0.1:$PGPORT/$DB"
IRIS_URL="${ACCOUNTS_IRIS_BASE_URL:-http://127.0.0.1:$MOCK_IRIS_PORT}"
IRIS_URL="${IRIS_URL%/}"
# The developer platform's public URL: accounts-api only lets the `developer` app's sign-ins return to
# {DEVELOPER_URL}/auth/callback, and reports it as GET /v1/meta developer_url (the account site's /developer redirect).
DEVELOPER_URL="${SILICON_DEVELOPERS_URL:-http://localhost:$DEVELOPER_PORT}"
DEVELOPER_URL="${DEVELOPER_URL%/}"
DEVELOPER_FRONT_URL="http://127.0.0.1:$DEVELOPER_PORT"
SILICON_APPS_BACKEND_URL="${SILICON_APPS_BACKEND_URL:-http://127.0.0.1:$APPS_API_PORT}"
SILICON_APPS_BACKEND_URL="${SILICON_APPS_BACKEND_URL%/}"
SILICON_APPS_DIR="${SILICON_APPS_DIR:-$ROOT/../silicon-apps}"
APPS_SERVER_BIN="${APPS_SERVER_BIN:-$SILICON_APPS_DIR/target/integration/debug/apps-server}"
# --apps=on: accounts-api and the Apps API share this (local only) for the Apps API's private calls (creating apps).
APPS_INTERNAL_TOKEN="${ACCOUNTS_INTERNAL_TOKEN:-local-stack-$ACCOUNTS_PORT-internal-token-not-for-production}"
if [ "$APPS_MODE" = stand-in ] && [ "$SILICON_APPS_BACKEND_URL" != "http://127.0.0.1:$APPS_API_PORT" ]; then
  fail "--apps=stand-in serves the stand-in Silicon Apps API on http://127.0.0.1:$APPS_API_PORT, but SILICON_APPS_BACKEND_URL is $SILICON_APPS_BACKEND_URL" \
    "leave SILICON_APPS_BACKEND_URL unset (set APPS_API_PORT to move it), or use --apps=off to call $SILICON_APPS_BACKEND_URL"
fi
if [ "$APPS_MODE" = on ]; then
  [ -x "$APPS_SERVER_BIN" ] || fail "--apps=on needs the Silicon Apps API, but $APPS_SERVER_BIN does not exist" \
    "build it: (cd $SILICON_APPS_DIR && CARGO_TARGET_DIR=target/integration cargo build -p silicon-apps-server), or set APPS_SERVER_BIN"
  [ "$SILICON_APPS_BACKEND_URL" = "http://127.0.0.1:$APPS_API_PORT" ] || fail "--apps=on starts the Apps API on http://127.0.0.1:$APPS_API_PORT, but SILICON_APPS_BACKEND_URL is $SILICON_APPS_BACKEND_URL" \
    "leave SILICON_APPS_BACKEND_URL unset with --apps=on (set APPS_API_PORT to move it)"
fi

# The site's build directory (inside the site's directory). The default stack keeps Next's own .next; any other port
# gets .next-<port>, so stacks running side by side never share a build (web/next.config.ts reads NEXT_DIST_DIR).
if [ "$ACCOUNTS_PORT" = 8590 ]; then DEFAULT_DIST_DIR=.next; else DEFAULT_DIST_DIR=".next-$ACCOUNTS_PORT"; fi
DIST_DIR="${NEXT_DIST_DIR:-$DEFAULT_DIST_DIR}"
case "$DIST_DIR" in
  .next|.next-*) ;;
  *) fail "NEXT_DIST_DIR must be .next or .next-<name> (a directory inside the site's directory), got '$DIST_DIR'" ;;
esac
case "$DIST_DIR" in */*|*' '*) fail "NEXT_DIST_DIR must be a plain directory name like .next-9600, got '$DIST_DIR'" ;; esac
# The developer platform builds into a directory of the same name inside its checkout.
DEVELOPER_DIST_DIR="${DEVELOPER_NEXT_DIST_DIR:-$DIST_DIR}"
case "$DEVELOPER_DIST_DIR" in
  .next|.next-*) ;;
  *) fail "DEVELOPER_NEXT_DIST_DIR must be .next or .next-<name> (a directory inside its checkout), got '$DEVELOPER_DIST_DIR'" ;;
esac
case "$DEVELOPER_DIST_DIR" in */*|*' '*) fail "DEVELOPER_NEXT_DIST_DIR must be a plain directory name like .next-9600, got '$DEVELOPER_DIST_DIR'" ;; esac

RUN_DIR="$ROOT/.dev/run/$ACCOUNTS_PORT"
if [ "$ACCOUNTS_PORT" = 8590 ]; then LOG_DIR="$ROOT/.dev/logs"; else LOG_DIR="$ROOT/.dev/logs/$ACCOUNTS_PORT"; fi
mkdir -p "$RUN_DIR" "$LOG_DIR" "$ROOT/.dev/seed"

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
case "$TARGET_DIR" in /*) ;; *) TARGET_DIR="$ROOT/$TARGET_DIR" ;; esac
BIN="$TARGET_DIR/$PROFILE"

# Is something listening on 127.0.0.1:$1? (bash's /dev/tcp; no lsof/nc needed)
port_busy() { (exec 3<>"/dev/tcp/127.0.0.1/$1") 2>/dev/null; }

who_listens() {
  if command -v lsof >/dev/null 2>&1; then
    lsof -nP -iTCP:"$1" -sTCP:LISTEN 2>/dev/null | awk 'NR==2 {print $1" (pid "$2")"}'
  fi
}

# --- 0. stop what an earlier run of this script left running on these ports --------------------
if [ -d "$RUN_DIR" ] && ls "$RUN_DIR"/*.pid >/dev/null 2>&1; then
  say "stopping the stack started earlier on port $ACCOUNTS_PORT"
  ACCOUNTS_PORT="$ACCOUNTS_PORT" "$ROOT/scripts/stop.sh" --quiet
fi

ports_to_check=("$API_PORT" "$MOCK_OIDC_PORT" "$MOCK_MESSAGING_PORT" "$FAKE_APPS_PORT" "$MOCK_IRIS_PORT")
case "$WEB_MODE" in next|proxy) ports_to_check+=("$ACCOUNTS_PORT") ;; esac
[ "$START_DEVELOPER" = 1 ] && ports_to_check+=("$DEVELOPER_PORT")
[ "$APPS_MODE" != off ] && ports_to_check+=("$APPS_API_PORT")
for p in "${ports_to_check[@]}"; do
  if port_busy "$p"; then
    fail "port $p is already in use by $(who_listens "$p" || echo 'another process')" \
      "stop it, or pick other ports: ACCOUNTS_PORT=9590 ACCOUNTS_API_PORT=9589 MOCK_OIDC_PORT=9591 MOCK_MESSAGING_PORT=9592 FAKE_APPS_PORT=9593 MOCK_IRIS_PORT=9594 DEVELOPER_PORT=9595 APPS_API_PORT=9596 scripts/dev.sh"
  fi
done

# --- 1. binaries ------------------------------------------------------------------------------------
if [ "$BUILD" = 1 ]; then
  say "building accounts-api, accounts-migrate, accounts-seed and the silicon-accounts CLI ($PROFILE) into $TARGET_DIR"
  release_flag=()
  [ "$PROFILE" = release ] && release_flag=(--release)
  CARGO_TARGET_DIR="$TARGET_DIR" cargo build ${release_flag[@]+"${release_flag[@]}"} \
    -p silicon-accounts-server -p silicon-accounts-cli >"$LOG_DIR/build.log" 2>&1 \
    || { tail -n 40 "$LOG_DIR/build.log" >&2; fail "cargo build failed (full log: $LOG_DIR/build.log)"; }
fi
for b in accounts-api accounts-migrate accounts-seed silicon-accounts; do
  [ -x "$BIN/$b" ] || fail "$BIN/$b does not exist" "run without --no-build, or set CARGO_TARGET_DIR to the target dir you built into"
done

# --- 2. Postgres + database ---------------------------------------------------------------------------
if [ "$RESET_DB" = 1 ]; then
  say "dropping database $DB (--reset-db)"
  ACCOUNTS_PGPORT="$PGPORT" ACCOUNTS_DB_NAME=postgres PG_BIN="$PG_BIN" "$ROOT/scripts/dev-db.sh" >/dev/null
  PGOPTIONS='--client-min-messages=warning' "$PG_BIN/dropdb" -h 127.0.0.1 -p "$PGPORT" -U postgres --if-exists --force "$DB"
  rm -f "$ROOT/.dev/seed/$DB-$PGPORT.sha256"
fi
ACCOUNTS_PGPORT="$PGPORT" ACCOUNTS_DB_NAME="$DB" PG_BIN="$PG_BIN" "$ROOT/scripts/dev-db.sh" | grep -v '^next:' | sed 's/^dev-db: /dev: /'

# Everything the three binaries share. Explicit values win over a .env file in the repo root.
base_env() {
  export ACCOUNTS_ENVIRONMENT=development
  export ACCOUNTS_DATABASE_URL="$DB_URL"
  export ACCOUNTS_BIND_ADDR="127.0.0.1:$API_PORT"
  export ACCOUNTS_PUBLIC_URL="$PUBLIC_URL"
  export SILICON_ACCOUNTS_BACKEND_URL="$BACKEND_URL"
  export ACCOUNTS_EXTRA_ALLOWED_ORIGINS="$EXTRA_ORIGINS"
  export SILICON_DEVELOPERS_URL="$DEVELOPER_URL"
  # accounts-seed creates the fake apps' owner Carbons, whose default photo is an Iris URL: without this they would
  # point at the production Iris while every account made at runtime points at this stack's mock Iris.
  export ACCOUNTS_IRIS_BASE_URL="$IRIS_URL"
}

say "applying migrations to $DB_URL"
( base_env; exec "$BIN/accounts-migrate" ) >"$LOG_DIR/migrate.log" 2>&1 \
  || { cat "$LOG_DIR/migrate.log" >&2; fail "accounts-migrate failed (log: $LOG_DIR/migrate.log)"; }

# --- 3. seed the fake apps ----------------------------------------------------------------------------
# fake-apps.json points every webhook at the fake app server on 127.0.0.1:8593; another port
# gets a rewritten copy so deliveries reach this stack's fake apps.
FAKE_APPS_JSON="$ROOT/testkit/fake-apps.json"
if [ "$FAKE_APPS_PORT" != 8593 ]; then
  sed "s#http://127.0.0.1:8593#http://127.0.0.1:$FAKE_APPS_PORT#g" "$ROOT/testkit/fake-apps.json" >"$RUN_DIR/fake-apps.json"
  FAKE_APPS_JSON="$RUN_DIR/fake-apps.json"
fi
# Existing apps keep their sign-in setup and webhook; when the seeded file changed since the last
# seed of this database (or --reseed), re-apply them so the database follows the file.
SEED_STAMP="$ROOT/.dev/seed/$DB-$PGPORT.sha256"
seed_sum="$(shasum -a 256 "$FAKE_APPS_JSON" | cut -d' ' -f1)"
force_flag=()
if [ "$RESEED" = 1 ] || { [ -f "$SEED_STAMP" ] && [ "$(cat "$SEED_STAMP")" != "$seed_sum" ]; }; then
  force_flag=(--force)
fi
say "seeding the fake apps from ${FAKE_APPS_JSON#"$ROOT"/}${force_flag[0]+ (re-applying sign-in setups and webhooks)}"
( base_env; exec "$BIN/accounts-seed" --fake-apps "$FAKE_APPS_JSON" ${force_flag[@]+"${force_flag[@]}"} ) >"$LOG_DIR/seed.log" 2>&1 \
  || { cat "$LOG_DIR/seed.log" >&2; fail "accounts-seed failed (log: $LOG_DIR/seed.log)"; }
printf '%s\n' "$seed_sum" >"$SEED_STAMP"

# --- 4. testkit ---------------------------------------------------------------------------------------
if [ ! -x "$ROOT/testkit/node_modules/.bin/tsx" ]; then
  command -v pnpm >/dev/null 2>&1 || fail "pnpm is not installed" "install Node >= 24 and pnpm (corepack enable), then run this again"
  say "installing the testkit's dependencies"
  pnpm -C "$ROOT/testkit" install --frozen-lockfile >"$LOG_DIR/testkit-install.log" 2>&1 \
    || { tail -n 20 "$LOG_DIR/testkit-install.log" >&2; fail "pnpm install in testkit/ failed"; }
fi

# A site build uses every core, so more than a couple at once only slow each other and the walks of stacks that are
# already up. A production build takes one of ACCOUNTS_WEB_BUILD_SLOTS [2] slots, .dev/locks/web-build-<n> (mkdir is
# atomic; a slot whose holder died is taken over), and waits while all are taken. Builds never share files (see
# NEXT_DIST_DIR), so this is only about the machine's cores.
BUILD_SLOT=""
take_build_slot() {
  local slots="${ACCOUNTS_WEB_BUILD_SLOTS:-2}" n dir owner said=0
  case "$slots" in ''|*[!0-9]*|0) fail "ACCOUNTS_WEB_BUILD_SLOTS must be a positive number, got '$slots'" ;; esac
  mkdir -p "$ROOT/.dev/locks"
  while :; do
    for n in $(seq 1 "$slots"); do
      dir="$ROOT/.dev/locks/web-build-$n"
      if mkdir "$dir" 2>/dev/null; then
        printf '%s\n' "$$" >"$dir/pid"
        BUILD_SLOT="$dir"
        return 0
      fi
      owner="$(cat "$dir/pid" 2>/dev/null || true)"
      if [ -n "$owner" ] && ! kill -0 "$owner" 2>/dev/null && mv "$dir" "$dir.stale.$$" 2>/dev/null; then
        rm -rf "$dir.stale.$$"
      fi
    done
    if [ "$said" = 0 ]; then
      say "waiting for a build slot (other stacks are building; ACCOUNTS_WEB_BUILD_SLOTS=$slots at a time)"
      said=1
    fi
    sleep 1
  done
}
release_build_slot() {
  if [ -n "$BUILD_SLOT" ]; then rm -rf "$BUILD_SLOT"; fi
  BUILD_SLOT=""
}

PIDS=()
started=0
cleanup_done=0
stop_all() {
  [ "$cleanup_done" = 1 ] && return
  cleanup_done=1
  echo
  say "stopping…"
  ACCOUNTS_PORT="$ACCOUNTS_PORT" "$ROOT/scripts/stop.sh" --quiet || true
  say "stopped (Postgres keeps running; scripts/stop.sh --db stops it)"
}
# Foreground: Ctrl-C (or any failure) stops everything. Detached: only a failure during start-up does.
trap 'release_build_slot; stop_all; exit 130' INT
trap 'release_build_slot; stop_all; exit 143' TERM
trap 'release_build_slot; if [ "$DETACH" = 0 ] || [ "$started" = 0 ]; then stop_all; fi' EXIT

# Each background service gets its own process group (job control on just for the launch), so
# stopping it stops its children too (tsx and pnpm run node as children), and Ctrl-C reaches
# only this script, which then stops the services in order.
launch() { # name, then the command; output goes to $LOG_DIR/<name>.log, pid to $RUN_DIR/<name>.pid
  # (stop.sh only stops a pid whose command still contains $RUN_DIR/<name>.match, when present)
  local name="$1"; shift
  set -m
  if [ "$DETACH" = 1 ]; then
    nohup "$@" >"$LOG_DIR/$name.log" 2>&1 </dev/null &
  else
    "$@" >"$LOG_DIR/$name.log" 2>&1 </dev/null &
  fi
  local pid=$!
  set +m
  printf '%s\n' "$pid" >"$RUN_DIR/$name.pid"
  PIDS+=("$pid")
  LAST_PID="$pid"
}

# Waits until `curl $2` answers 2xx, while process $3 lives; $1 names it, $4 is the timeout (s).
wait_ready() {
  local name="$1" url="$2" pid="$3" timeout="$4"
  local deadline=$((SECONDS + timeout))
  until curl -fsS -o /dev/null --max-time 2 "$url" 2>/dev/null; do
    if ! kill -0 "$pid" 2>/dev/null; then
      tail -n 30 "$LOG_DIR/$name.log" >&2
      fail "$name exited during start-up (log: $LOG_DIR/$name.log)"
    fi
    [ "$SECONDS" -lt "$deadline" ] || fail "$name did not answer $url within $timeout s (log: $LOG_DIR/$name.log)"
    sleep 0.2
  done
}

# Next rewrites web/next-env.d.ts on every build and dev start to import the route types of the build directory it
# uses (<dir>/types, or <dir>/dev/types for next dev). A stack's own directory (.next-<port>) is deleted with the
# stack, so point the file back at .next/types, what `next build` and `pnpm typecheck` (next typegen) write and editors
# expect. A temporary file and a rename: other stacks may be building right now.
restore_next_env() { # [app dir] [build dir name]; default: the site
  local dir="${1:-$WEB_DIR}" dist="${2:-$DIST_DIR}"
  local file="$dir/next-env.d.ts" pattern
  [ "$dist" != .next ] && [ -f "$file" ] || return 0
  pattern="\./${dist//./\\.}/"
  grep -q "$pattern" "$file" 2>/dev/null || return 0
  sed -e "s#${pattern}dev/types/#./.next/types/#g" -e "s#$pattern#./.next/#g" "$file" >"$file.$$.tmp" && mv -f "$file.$$.tmp" "$file"
}

# Waits until the HTTP server on $2 answers at all (any status: a page that fails to render is the app's problem,
# not the stack's), while process $3 lives; $1 names it, $4 is the timeout (s). Warns when the answer is a 5xx.
wait_http() {
  local name="$1" url="$2" pid="$3" timeout="$4" code
  local deadline=$((SECONDS + timeout))
  while :; do
    code="$(curl -sS -o /dev/null -w '%{http_code}' --max-time 30 "$url" 2>/dev/null || true)"
    case "$code" in ''|000) ;; *) break ;; esac
    if ! kill -0 "$pid" 2>/dev/null; then
      tail -n 30 "$LOG_DIR/$name.log" >&2
      fail "$name exited during start-up (log: $LOG_DIR/$name.log)"
    fi
    [ "$SECONDS" -lt "$deadline" ] || fail "$name did not answer $url within $timeout s (log: $LOG_DIR/$name.log)"
    sleep 0.3
  done
  case "$code" in 5*) warn "$name answers $url with HTTP $code; see $LOG_DIR/$name.log" ;; esac
}

rm -f "$RUN_DIR/testkit.json"
# --apps=stand-in: the testkit also stands in for the Silicon Apps API (testkit/src/mock-silicon-apps.ts).
stand_in=()
[ "$APPS_MODE" = stand-in ] && stand_in=(MOCK_SILICON_APPS_PORT="$APPS_API_PORT")
say "starting the testkit (mock-oidc :$MOCK_OIDC_PORT, mock-messaging :$MOCK_MESSAGING_PORT, fake apps :$FAKE_APPS_PORT, mock Iris :$MOCK_IRIS_PORT$( [ "$APPS_MODE" = stand-in ] && echo ", stand-in Silicon Apps :$APPS_API_PORT"))"
launch testkit env -u MOCK_SILICON_APPS_PORT \
  ACCOUNTS_URL="$TESTKIT_ACCOUNTS_URL" ACCOUNTS_PUBLIC_URL="$PUBLIC_URL" \
  MOCK_OIDC_PORT="$MOCK_OIDC_PORT" MOCK_MESSAGING_PORT="$MOCK_MESSAGING_PORT" FAKE_APPS_PORT="$FAKE_APPS_PORT" \
  MOCK_IRIS_PORT="$MOCK_IRIS_PORT" ${stand_in[@]+"${stand_in[@]}"} \
  TESTKIT_LOG=1 \
  "$ROOT/testkit/node_modules/.bin/tsx" "$ROOT/testkit/src/start.ts" --ready-file "$RUN_DIR/testkit.json"
TESTKIT_PID="$LAST_PID"

deadline=$((SECONDS + 60))
until [ -s "$RUN_DIR/testkit.json" ]; do
  if ! kill -0 "$TESTKIT_PID" 2>/dev/null; then
    tail -n 30 "$LOG_DIR/testkit.log" >&2
    fail "the testkit exited during start-up (log: $LOG_DIR/testkit.log)"
  fi
  [ "$SECONDS" -lt "$deadline" ] || fail "the testkit did not become ready within 60 s (log: $LOG_DIR/testkit.log)"
  sleep 0.2
done

# --- 5. accounts-api ------------------------------------------------------------------------------
# The ACCOUNTS_* values that point the service at the mocks come from the testkit itself; the
# explicit values below (topology, database) win because they come later in the file.
ENV_FILE="$RUN_DIR/accounts-api.env"
(
  cd "$ROOT/testkit"
  MOCK_OIDC_PORT="$MOCK_OIDC_PORT" MOCK_MESSAGING_PORT="$MOCK_MESSAGING_PORT" MOCK_IRIS_PORT="$MOCK_IRIS_PORT" \
    ./node_modules/.bin/tsx src/print-env.ts --format shell --api-port "$API_PORT" --public-url "$PUBLIC_URL"
) >"$ENV_FILE.tmp" || fail "could not compute the testkit environment (testkit/src/print-env.ts)"
{
  cat "$ENV_FILE.tmp"
  for kv in \
    "ACCOUNTS_ENVIRONMENT=development" \
    "ACCOUNTS_DATABASE_URL=$DB_URL" \
    "ACCOUNTS_BIND_ADDR=127.0.0.1:$API_PORT" \
    "ACCOUNTS_PUBLIC_URL=$PUBLIC_URL" \
    "SILICON_ACCOUNTS_BACKEND_URL=$BACKEND_URL" \
    "ACCOUNTS_SITE_KEY=$SITE_KEY" \
    "ACCOUNTS_EXTRA_ALLOWED_ORIGINS=$EXTRA_ORIGINS" \
    "SILICON_DEVELOPERS_URL=$DEVELOPER_URL" \
    "ACCOUNTS_TRUST_FORWARDED_FOR=$TRUST_FORWARDED_FOR" \
    "ACCOUNTS_IRIS_BASE_URL=$IRIS_URL" \
    "ACCOUNTS_DELIVERY=providers" \
    "ACCOUNTS_EXPOSE_DEV_OUTBOX=true" \
    "ACCOUNTS_WORKER_ENABLED=true"; do
    printf 'export %s=%q\n' "${kv%%=*}" "${kv#*=}"
  done
  if [ "$APPS_MODE" = on ]; then printf 'export %s=%q\n' ACCOUNTS_INTERNAL_TOKEN "$APPS_INTERNAL_TOKEN"; fi
} >"$ENV_FILE"
rm -f "$ENV_FILE.tmp"

say "starting accounts-api on $API_URL (public URL $PUBLIC_URL)"
launch accounts-api bash -c 'set -a; . "$1"; set +a; exec "$2"' accounts-api "$ENV_FILE" "$BIN/accounts-api"
API_PID="$LAST_PID"
wait_ready accounts-api "$API_URL/readyz" "$API_PID" 60

# --- 6. the public origin -------------------------------------------------------------------------
FRONT_PID=""
FRONT_NAME=""
case "$WEB_MODE" in
  next)
    command -v pnpm >/dev/null 2>&1 || fail "pnpm is not installed" "install Node >= 24 and pnpm (corepack enable), then run this again"
    if [ ! -e "$WEB_DIR/node_modules/.bin/next" ]; then
      say "installing the site's dependencies (pnpm -C $(rel "$WEB_DIR") install)"
      install_flags=()
      [ -f "$WEB_DIR/pnpm-lock.yaml" ] && install_flags=(--frozen-lockfile)
      pnpm -C "$WEB_DIR" install ${install_flags[@]+"${install_flags[@]}"} >"$LOG_DIR/web-install.log" 2>&1 \
        || { tail -n 20 "$LOG_DIR/web-install.log" >&2; fail "pnpm install in web/ failed (log: $LOG_DIR/web-install.log)"; }
    fi
    # ACCOUNTS_IRIS_BASE_URL: the site's CSP lets pages show the mock Iris's photos (web/proxy.ts).
    web_env=(PORT="$ACCOUNTS_PORT" SILICON_ACCOUNTS_BACKEND_URL="$BACKEND_URL" SILICON_ACCOUNTS_URL="$PUBLIC_URL" SILICON_DEVELOPERS_URL="$DEVELOPER_URL" ACCOUNTS_IRIS_BASE_URL="$IRIS_URL" NEXT_DIST_DIR="$DIST_DIR" NEXT_TELEMETRY_DISABLED=1)
    printf '%s\n' "$WEB_DIR" >"$RUN_DIR/web.match"
    printf '%s\n' "$WEB_DIR/$DIST_DIR" >"$RUN_DIR/web.dist"
    if [ "$PROD" = 1 ]; then
      say "building the site for production into $(rel "$WEB_DIR")/$DIST_DIR (pnpm -C $(rel "$WEB_DIR") build; log: $(rel "$LOG_DIR")/web-build.log)"
      build_status=0
      take_build_slot
      env "${web_env[@]}" NODE_ENV=production pnpm -C "$WEB_DIR" build >"$LOG_DIR/web-build.log" 2>&1 || build_status=$?
      release_build_slot
      restore_next_env
      [ "$build_status" = 0 ] || { tail -n 40 "$LOG_DIR/web-build.log" >&2; fail "pnpm -C web build failed (log: $LOG_DIR/web-build.log)"; }
      # output: "standalone" (web/next.config.ts): production runs <build dir>/standalone/server.js with the static
      # assets and public/ copied beside it, so that is what runs here too (`next start` only warns that it is not meant
      # for it). A site without a standalone build falls back to `next start`.
      standalone="$WEB_DIR/$DIST_DIR/standalone"
      if [ -f "$standalone/server.js" ]; then
        rm -rf "$standalone/$DIST_DIR/static" "$standalone/public"
        mkdir -p "$standalone/$DIST_DIR"
        cp -R "$WEB_DIR/$DIST_DIR/static" "$standalone/$DIST_DIR/static"
        [ -d "$WEB_DIR/public" ] && cp -R "$WEB_DIR/public" "$standalone/public"
        say "starting the site (the standalone production server, $(rel "$standalone")/server.js) on $FRONT_URL"
        # The server renames its process to "next-server (vX)", so that is what stop.sh must find at this pid.
        printf '%s\n' "next-server" >"$RUN_DIR/web.match"
        # HOSTNAME is the address it binds (an inherited machine name would bind only that interface).
        launch web env "${web_env[@]}" NODE_ENV=production HOSTNAME=0.0.0.0 node "$standalone/server.js"
      else
        say "starting the site (next start) on $FRONT_URL"
        launch web env "${web_env[@]}" NODE_ENV=production pnpm -C "$WEB_DIR" start
      fi
      FRONT_PID="$LAST_PID"
      FRONT_NAME=web
      wait_ready web "$FRONT_URL/.well-known/openid-configuration" "$FRONT_PID" 120
    else
      say "starting the site (next dev, build directory $(rel "$WEB_DIR")/$DIST_DIR) on $FRONT_URL"
      launch web env "${web_env[@]}" pnpm -C "$WEB_DIR" dev
      FRONT_PID="$LAST_PID"
      FRONT_NAME=web
      wait_ready web "$FRONT_URL/.well-known/openid-configuration" "$FRONT_PID" 180
      restore_next_env
    fi
    ;;
  proxy)
    say "starting the site's stand-in (scripts/dev-proxy.mjs) on $FRONT_URL, redirecting to $BACKEND_URL"
    launch proxy node "$ROOT/scripts/dev-proxy.mjs" --port "$ACCOUNTS_PORT" --public "$PUBLIC_URL" --backend "$BACKEND_URL"
    FRONT_PID="$LAST_PID"
    FRONT_NAME=proxy
    wait_ready proxy "$FRONT_URL/.well-known/openid-configuration" "$FRONT_PID" 30
    ;;
esac

# --- 7. the Silicon Apps API (--apps=on) ----------------------------------------------------------
# The sibling silicon-apps checkout's apps-server, trusting this stack's accounts site: it verifies the developer
# platform's tokens with the public URL's JWKS and issuer, and creates apps through accounts-api's private routes with
# the shared ACCOUNTS_INTERNAL_TOKEN. Its own secrets (an Apps app secret, runners, mail, telemetry) stay unset.
APPS_PID=""
if [ "$APPS_MODE" = on ]; then
  APPS_DATA_DIR="$ROOT/.dev/apps/$ACCOUNTS_PORT"
  mkdir -p "$APPS_DATA_DIR"
  printf '%s\n' "apps-server" >"$RUN_DIR/apps.match"
  say "starting the Silicon Apps API ($(rel "$APPS_SERVER_BIN")) on $SILICON_APPS_BACKEND_URL (trusts $BACKEND_URL; data $(rel "$APPS_DATA_DIR"))"
  launch apps env -u APPS_ACCOUNTS_APP_SECRET -u APPS_RUNNER_URL -u APPS_RUNNER_TOKEN -u APPS_MAIL_URL -u APPS_MAIL_TOKEN \
    -u APPS_TELEMETRY_URL -u APPS_TELEMETRY_TABLE_KEY \
    APPS_BIND="127.0.0.1:$APPS_API_PORT" SILICON_APPS_BACKEND_URL="$SILICON_APPS_BACKEND_URL" APPS_ALLOWED_ORIGINS="$DEVELOPER_URL" \
    APPS_DATA_DIR="$APPS_DATA_DIR" APPS_DEV_AUTH=0 SILICON_ACCOUNTS_BACKEND_URL="$BACKEND_URL" \
    APPS_ACCOUNTS_SERVICE_TOKEN="$APPS_INTERNAL_TOKEN" APPS_IMPORT_ACCOUNTS=0 APPS_TELEMETRY_ENABLED=false \
    "$APPS_SERVER_BIN"
  APPS_PID="$LAST_PID"
  wait_http apps "$SILICON_APPS_BACKEND_URL/v1/apps" "$APPS_PID" 60
fi

# --- 8. the developer platform --------------------------------------------------------------------
# silicon-developers (Next.js): the browser only talks to it; its Next server signs Carbons in through the account site's
# hosted pages (first-party app `developer`, PKCE) and calls accounts-api server to server with their tokens.
DEV_PID=""
if [ "$START_DEVELOPER" = 1 ]; then
  command -v pnpm >/dev/null 2>&1 || fail "pnpm is not installed" "install Node >= 24 and pnpm (corepack enable), then run this again"
  if [ ! -e "$DEVELOPER_DIR/node_modules/.bin/next" ]; then
    say "installing the developer platform's dependencies (pnpm -C $(rel "$DEVELOPER_DIR") install)"
    install_flags=()
    [ -f "$DEVELOPER_DIR/pnpm-lock.yaml" ] && install_flags=(--frozen-lockfile)
    pnpm -C "$DEVELOPER_DIR" install ${install_flags[@]+"${install_flags[@]}"} >"$LOG_DIR/developer-install.log" 2>&1 \
      || { tail -n 20 "$LOG_DIR/developer-install.log" >&2; fail "pnpm install in $(rel "$DEVELOPER_DIR") failed (log: $LOG_DIR/developer-install.log)"; }
  fi
  # DEVELOPER_SESSION_SECRET seals the developer platform's session cookies; a production build refuses to run
  # without one, so every local stack gets its own (local only, never a real secret).
  dev_env=(PORT="$DEVELOPER_PORT" SILICON_ACCOUNTS_BACKEND_URL="$BACKEND_URL" SILICON_ACCOUNTS_URL="$PUBLIC_URL"
    SILICON_DEVELOPERS_URL="$DEVELOPER_URL" ACCOUNTS_IRIS_BASE_URL="$IRIS_URL" ACCOUNTS_SITE_KEY="$SITE_KEY"
    DEVELOPER_SESSION_SECRET="${DEVELOPER_SESSION_SECRET:-local-stack-$ACCOUNTS_PORT-developer-session-secret-not-for-production}"
    SILICON_APPS_BACKEND_URL="$SILICON_APPS_BACKEND_URL" NEXT_DIST_DIR="$DEVELOPER_DIST_DIR" NEXT_TELEMETRY_DISABLED=1)
  printf '%s\n' "$DEVELOPER_DIR" >"$RUN_DIR/developer.match"
  printf '%s\n' "$DEVELOPER_DIR/$DEVELOPER_DIST_DIR" >"$RUN_DIR/developer.dist"
  if [ "$PROD" = 1 ]; then
    say "building the developer platform for production into $(rel "$DEVELOPER_DIR")/$DEVELOPER_DIST_DIR (log: $(rel "$LOG_DIR")/developer-build.log)"
    build_status=0
    take_build_slot
    env "${dev_env[@]}" NODE_ENV=production pnpm -C "$DEVELOPER_DIR" build >"$LOG_DIR/developer-build.log" 2>&1 || build_status=$?
    release_build_slot
    restore_next_env "$DEVELOPER_DIR" "$DEVELOPER_DIST_DIR"
    [ "$build_status" = 0 ] || { tail -n 40 "$LOG_DIR/developer-build.log" >&2; fail "pnpm -C $(rel "$DEVELOPER_DIR") build failed (log: $LOG_DIR/developer-build.log)"; }
    standalone="$DEVELOPER_DIR/$DEVELOPER_DIST_DIR/standalone"
    if [ -f "$standalone/server.js" ]; then
      rm -rf "$standalone/$DEVELOPER_DIST_DIR/static" "$standalone/public"
      mkdir -p "$standalone/$DEVELOPER_DIST_DIR"
      cp -R "$DEVELOPER_DIR/$DEVELOPER_DIST_DIR/static" "$standalone/$DEVELOPER_DIST_DIR/static"
      [ -d "$DEVELOPER_DIR/public" ] && cp -R "$DEVELOPER_DIR/public" "$standalone/public"
      say "starting the developer platform (standalone production server) on $DEVELOPER_FRONT_URL"
      printf '%s\n' "next-server" >"$RUN_DIR/developer.match"
      launch developer env "${dev_env[@]}" NODE_ENV=production HOSTNAME=0.0.0.0 node "$standalone/server.js"
    else
      say "starting the developer platform (next start) on $DEVELOPER_FRONT_URL"
      launch developer env "${dev_env[@]}" NODE_ENV=production pnpm -C "$DEVELOPER_DIR" start
    fi
    DEV_PID="$LAST_PID"
    wait_http developer "$DEVELOPER_FRONT_URL/" "$DEV_PID" 120
  else
    say "starting the developer platform (next dev, build directory $(rel "$DEVELOPER_DIR")/$DEVELOPER_DIST_DIR) on $DEVELOPER_FRONT_URL"
    launch developer env "${dev_env[@]}" pnpm -C "$DEVELOPER_DIR" dev
    DEV_PID="$LAST_PID"
    wait_http developer "$DEVELOPER_FRONT_URL/" "$DEV_PID" 180
    restore_next_env "$DEVELOPER_DIR" "$DEVELOPER_DIST_DIR"
  fi
fi

# Up: from here on a detached stack stays up even if printing the summary fails (closed pipe).
started=1
case "$WEB_MODE" in
  next) site_line="$PUBLIC_URL   (Next.js $( [ "$PROD" = 1 ] && echo 'production build' || echo 'dev server'))" ;;
  proxy) site_line="$PUBLIC_URL   (scripts/dev-proxy.mjs: the callbacks' redirects and /.well-known, no pages)" ;;
  external) site_line="$PUBLIC_URL   (not started: PORT=$ACCOUNTS_PORT SILICON_ACCOUNTS_BACKEND_URL=$BACKEND_URL pnpm -C $(rel "$WEB_DIR") dev)" ;;
  none) site_line="$PUBLIC_URL   (API only: no site; this is accounts-api itself)" ;;
esac
if [ "$APPS_MODE" = on ]; then
  apps_line="$SILICON_APPS_BACKEND_URL   (silicon-apps apps-server, trusts this stack's accounts-api; log apps.log)"
elif [ "$APPS_MODE" = stand-in ]; then
  apps_line="$SILICON_APPS_BACKEND_URL   (the testkit's stand-in: no apps, creates none; --apps=on runs the real one)"
elif [ "$START_DEVELOPER" = 1 ]; then
  apps_line="$SILICON_APPS_BACKEND_URL   (not started here; it must trust $BACKEND_URL, or it refuses this stack's tokens)"
else
  apps_line="not used (no developer platform)"
fi
if [ "$START_DEVELOPER" = 1 ]; then
  developer_line="$DEVELOPER_URL   (Next.js $( [ "$PROD" = 1 ] && echo 'production build' || echo 'dev server'), build $(rel "$DEVELOPER_DIR")/$DEVELOPER_DIST_DIR; signs in as the app 'developer')"
else
  developer_line="not started (--developer=on, or $(rel "$DEVELOPER_DIR") with a Next.js app next to --web=next); accounts-api expects it at $DEVELOPER_URL"
fi
cat <<EOF

Silicon Accounts dev stack is up
  public URL (site)    $site_line
  developer platform   $developer_line
  Silicon Apps API     $apps_line
  accounts-api         $BACKEND_URL   (where pages and programs call; readiness: /readyz, dev outbox: /v1/dev/outbox)
  fake apps            http://127.0.0.1:$FAKE_APPS_PORT/
  mock Google/Apple    http://127.0.0.1:$MOCK_OIDC_PORT   (/_requests, /_identities)
  mock email/SMS       http://127.0.0.1:$MOCK_MESSAGING_PORT/_messages
  profile photos       $IRIS_URL   ($( [ "$IRIS_URL" = "http://127.0.0.1:$MOCK_IRIS_PORT" ] && echo 'mock Iris' || echo 'ACCOUNTS_IRIS_BASE_URL'))
  database             $DB_URL
  logs                 $(rel "$LOG_DIR")/ (accounts-api.log, testkit.log$( [ -n "$FRONT_NAME" ] && echo ", $FRONT_NAME.log")$( [ "$START_DEVELOPER" = 1 ] && echo ", developer.log")$( [ "$APPS_MODE" = on ] && echo ", apps.log"), migrate.log, seed.log)$( [ "$WEB_MODE" = next ] && printf '\n  site build           %s/%s' "$(rel "$WEB_DIR")" "$DIST_DIR")
  CLI                  $(rel "$BIN")/silicon-accounts --accounts-backend-url $BACKEND_URL --help
EOF

if [ "$DETACH" = 1 ]; then
  echo "  stop                 $([ "$ACCOUNTS_PORT" = 8590 ] || echo "ACCOUNTS_PORT=$ACCOUNTS_PORT ")scripts/stop.sh"
  exit 0
fi
echo "  Ctrl-C stops everything"

# Foreground: stay until Ctrl-C, or stop everything when one of the services exits on its own.
alive_all() {
  kill -0 "$API_PID" 2>/dev/null && kill -0 "$TESTKIT_PID" 2>/dev/null \
    && { [ -z "$FRONT_PID" ] || kill -0 "$FRONT_PID" 2>/dev/null; } \
    && { [ -z "$DEV_PID" ] || kill -0 "$DEV_PID" 2>/dev/null; } \
    && { [ -z "$APPS_PID" ] || kill -0 "$APPS_PID" 2>/dev/null; }
}
while alive_all; do
  sleep 1
done
if ! kill -0 "$API_PID" 2>/dev/null; then dead=accounts-api
elif ! kill -0 "$TESTKIT_PID" 2>/dev/null; then dead=testkit
elif [ -n "$DEV_PID" ] && ! kill -0 "$DEV_PID" 2>/dev/null; then dead=developer
elif [ -n "$APPS_PID" ] && ! kill -0 "$APPS_PID" 2>/dev/null; then dead=apps
else dead="$FRONT_NAME"; fi
say "$dead exited on its own; last lines of $(rel "$LOG_DIR")/$dead.log:"
tail -n 20 "$LOG_DIR/$dead.log" >&2 || true
exit 1
