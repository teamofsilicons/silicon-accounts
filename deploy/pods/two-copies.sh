#!/usr/bin/env bash
# Starts two copies of the image next to each other on one empty Postgres and checks that they work
# as one service (two_copies.py has the checks). Needs Docker and Python 3, nothing else.
#
#   deploy/pods/two-copies.sh               builds the image and tests it
#   deploy/pods/two-copies.sh IMAGE         tests an image that is already built
#   deploy/pods/two-copies.sh IMAGE start   only: it migrates, starts and answers
#   deploy/pods/two-copies.sh IMAGE api     every call of the API instead (api_test.py)
#   KEEP=1 deploy/pods/two-copies.sh        leaves everything running to look around
#
# Every secret is made here, for this run only. Containers and the network are removed at the end,
# also after a failure.
set -euo pipefail
cd "$(dirname "$0")/../.."

run="tos-accounts-$$"
net="$run"
given="${1:-${IMAGE:-}}"
image="${given:-tos-accounts:two-copies}"
postgres="${POSTGRES_IMAGE:-postgres:18-alpine}"
live_postgres="${LIVE_POSTGRES_IMAGE:-postgres:16}"   # what the data moves away from

dump="$(mktemp)"
# Certificates for one step, in this folder because Docker on a Mac can't see every other one.
certificates="$(mktemp -d "$PWD/deploy/pods/.certificates.XXXXXX")"

cleanup() {
  status=$?
  rm -rf "$dump" "$certificates"
  if [ "$status" -ne 0 ]; then
    for c in "$run-1" "$run-2"; do
      echo "--- last lines of $c"
      docker logs --tail 40 "$c" 2>&1 || true
    done
  fi
  if [ -n "${KEEP:-}" ]; then
    echo "left running (KEEP): network $net, containers $run-*"
  else
    docker rm -fv "$run-1" "$run-2" "$run-db" "$run-old" "$run-new" "$run-hook" >/dev/null 2>&1 || true
    docker network rm "$net" >/dev/null 2>&1 || true
  fi
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

if [ -z "$given" ]; then
  echo "building $image"
  docker build -q -t "$image" . >/dev/null
fi
echo "image: $image, $(docker image inspect -f '{{.Architecture}}, {{.Size}} bytes' "$image")"

secret() { openssl rand -base64 32 | tr '+/' '-_' | tr -d '='; }
export TOS_DB_PASSWORD TOS_APPS_TOKEN
TOS_DB_PASSWORD="$(openssl rand -hex 24)"
TOS_APPS_TOKEN="$(openssl rand -hex 24)"

# What both copies get. `-e NAME` without a value takes it from this shell, so no secret is on a
# command line. deploy/pods/README.md explains every setting.
export POSTGRES_PASSWORD="$TOS_DB_PASSWORD"
export ACCOUNTS_ENVIRONMENT=test
export ACCOUNTS_PUBLIC_URL=http://localhost:8590
export SILICON_ACCOUNTS_BACKEND_URL=http://accounts.test:8080
export ACCOUNTS_TOKEN_PEPPER ACCOUNTS_ENCRYPTION_KEYRING ACCOUNTS_JWT_PRIVATE_KEY
ACCOUNTS_TOKEN_PEPPER="$(secret)"
ACCOUNTS_ENCRYPTION_KEYRING="{\"1\":\"$(secret)\"}"
ACCOUNTS_JWT_PRIVATE_KEY="$(secret)"
export ACCOUNTS_ENCRYPTION_CURRENT_VERSION=1
export ACCOUNTS_JWT_KEY_ID=two-copies
export ACCOUNTS_INTERNAL_TOKEN="$TOS_APPS_TOKEN"
export ACCOUNTS_INTERFACES_INTERNAL_TOKEN
ACCOUNTS_INTERFACES_INTERNAL_TOKEN="$(openssl rand -hex 24)"
export ACCOUNTS_PROFILE_DIRECTORY_APP_IDS=directory-app
# Other services: webhook_receiver.py answers for them.
export SILICON_TING_BACKEND_URL="http://$run-hook:8080"
export SILICON_ORGANIZATIONS_BACKEND_URL="http://$run-hook:8080/organizations"
# Google and Apple too. Their keys are made for this run.
export ACCOUNTS_GOOGLE_CLIENT_ID=google-example-only ACCOUNTS_GOOGLE_CLIENT_SECRET
ACCOUNTS_GOOGLE_CLIENT_SECRET="$(secret)"
export ACCOUNTS_GOOGLE_AUTH_URL="http://$run-hook:8080/google/authorize"
export ACCOUNTS_GOOGLE_TOKEN_URL="http://$run-hook:8080/google/token"
export ACCOUNTS_GOOGLE_JWKS_URL="http://$run-hook:8080/google/jwks"
export ACCOUNTS_GOOGLE_ISSUERS="http://$run-hook:8080/google"
export ACCOUNTS_APPLE_SERVICES_ID=apple.example.only ACCOUNTS_APPLE_TEAM_ID=EXAMPLETEAM
export ACCOUNTS_APPLE_KEY_ID=EXAMPLEKEY ACCOUNTS_APPLE_PRIVATE_KEY
ACCOUNTS_APPLE_PRIVATE_KEY="$(openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256)"
export ACCOUNTS_APPLE_AUTH_URL="http://$run-hook:8080/apple/authorize"
export ACCOUNTS_APPLE_TOKEN_URL="http://$run-hook:8080/apple/token"
export ACCOUNTS_APPLE_JWKS_URL="http://$run-hook:8080/apple/jwks"
export ACCOUNTS_APPLE_ISSUER="http://$run-hook:8080/apple"
export ACCOUNTS_DELIVERY=local
export ACCOUNTS_EXPOSE_DEV_OUTBOX=true
export ACCOUNTS_WEBHOOK_ALLOW_PRIVATE=true
export ACCOUNTS_LOG_FILTER=info
names=(ACCOUNTS_ENVIRONMENT ACCOUNTS_PUBLIC_URL SILICON_ACCOUNTS_BACKEND_URL \
  ACCOUNTS_DATABASE_URL ACCOUNTS_TOKEN_PEPPER ACCOUNTS_ENCRYPTION_KEYRING \
  ACCOUNTS_ENCRYPTION_CURRENT_VERSION ACCOUNTS_JWT_PRIVATE_KEY ACCOUNTS_JWT_KEY_ID \
  ACCOUNTS_PROFILE_DIRECTORY_APP_IDS ACCOUNTS_INTERNAL_TOKEN ACCOUNTS_INTERFACES_INTERNAL_TOKEN SILICON_TING_BACKEND_URL \
  SILICON_ORGANIZATIONS_BACKEND_URL ACCOUNTS_DELIVERY ACCOUNTS_EXPOSE_DEV_OUTBOX \
  ACCOUNTS_WEBHOOK_ALLOW_PRIVATE TRUSTED_PROXY_NETWORKS ACCOUNTS_LOG_FILTER \
  ACCOUNTS_GOOGLE_CLIENT_ID ACCOUNTS_GOOGLE_CLIENT_SECRET ACCOUNTS_GOOGLE_AUTH_URL \
  ACCOUNTS_GOOGLE_TOKEN_URL ACCOUNTS_GOOGLE_JWKS_URL ACCOUNTS_GOOGLE_ISSUERS \
  ACCOUNTS_APPLE_SERVICES_ID ACCOUNTS_APPLE_TEAM_ID ACCOUNTS_APPLE_KEY_ID ACCOUNTS_APPLE_PRIVATE_KEY \
  ACCOUNTS_APPLE_AUTH_URL ACCOUNTS_APPLE_TOKEN_URL ACCOUNTS_APPLE_JWKS_URL ACCOUNTS_APPLE_ISSUER)
settings=()
for name in "${names[@]}"; do settings+=(-e "$name"); done
# A pod: read-only disk, no rights, no administrator, little memory, empty /tmp.
limits=(--network "$net" --read-only --tmpfs /tmp:size=16m --cap-drop ALL
  --security-opt no-new-privileges --memory 256m --cpus 1)
pod=("${limits[@]}" "${settings[@]}")

docker network create "$net" >/dev/null
# This script is the load balancer: its requests come from the network's own address.
TRUSTED_PROXY_NETWORKS="$(docker network inspect -f '{{range .IPAM.Config}}{{.Gateway}} {{end}}' "$net" | xargs | tr ' ' ',')"
export TRUSTED_PROXY_NETWORKS
start_database() { # name, image, then how to start it when not as usual
  local name="$1" image="$2"
  shift 2
  docker run -d --name "$name" --network "$net" -e POSTGRES_PASSWORD -e POSTGRES_DB=accounts \
    -v "$certificates:/certificates:ro" "$image" "$@" >/dev/null
  for _ in $(seq 60); do
    docker exec "$name" pg_isready -q -h 127.0.0.1 -U postgres -d accounts && return
    sleep 1
  done
  docker logs --tail 20 "$name"
  return 1
}
use_database() { # name, then what comes after the address
  export TOS_DB="$1"
  export ACCOUNTS_DATABASE_URL="postgres://postgres:$TOS_DB_PASSWORD@$1:5432/accounts${2:-}"
}
start_database "$run-db" "$postgres"
use_database "$run-db"
docker run -d --name "$run-hook" --network "$net" -p 127.0.0.1::8080 \
  -v "$PWD/deploy/pods/webhook_receiver.py:/receiver.py:ro" python:3-alpine \
  python3 -u /receiver.py >/dev/null

echo "migrate, twice"
docker run --rm "${pod[@]}" "$image" migrate
docker run --rm "${pod[@]}" "$image" migrate | tee /dev/stderr | grep -q "nothing to apply"

start_copy() { # number
  docker run -d --name "$run-$1" "${pod[@]}" -p 127.0.0.1::8080 "$image" serve >/dev/null
}
start_copy 1
start_copy 2

if [ "${2:-}" = start ]; then
  python3 deploy/pods/two_copies.py --run "$run" start
  exit 0
fi
if [ "${2:-}" = api ]; then
  python3 deploy/pods/api_test.py --run "$run"
  # The most each copy ever used, from the kernel. Docker on a Mac doesn't show it.
  for c in "$run-1" "$run-2"; do
    peak="/sys/fs/cgroup/system.slice/docker-$(docker inspect -f '{{.Id}}' "$c").scope/memory.peak"
    [ -r "$peak" ] || { echo "  most memory of $c: not known here"; continue; }
    most="$(($(<"$peak") / 1048576))"
    if [ "$most" -ge 192 ]; then
      echo "  FAILED  $c used $most of its 256 MiB"
      exit 1
    fi
    echo "  ok  $c never used more than $most of its 256 MiB"
  done
  exit 0
fi
python3 deploy/pods/two_copies.py --run "$run" part1

echo "both copies start again with nothing kept"
docker rm -fv "$run-1" "$run-2" >/dev/null
start_copy 1
start_copy 2
python3 deploy/pods/two_copies.py --run "$run" part2

docker rm -fv "$run-1" "$run-2" >/dev/null
start_copy 1
python3 deploy/pods/two_copies.py --run "$run" alone

echo "6. the data moves from $live_postgres to $postgres, with checked and encrypted connections"
docker rm -fv "$run-1" "$run-2" "$run-db" >/dev/null
start_database "$run-old" "$live_postgres"
use_database "$run-old"
docker run --rm "${pod[@]}" "$image" migrate >/dev/null
start_copy 1
start_copy 2
python3 deploy/pods/two_copies.py --run "$run" before-move
docker rm -fv "$run-1" "$run-2" >/dev/null
# As the data is before this version: up to migration 0046, with everything a server wrote.
docker exec -i "$run-old" psql -q -v ON_ERROR_STOP=1 -U postgres -d accounts <<'SQL'
drop index webhook_events_subscription_era_idx, webhook_events_silicon_era_idx, webhook_events_era_idx;
alter table webhook_events drop column feed_era;
drop table webhook_feed;
delete from _sqlx_migrations where version >= 47;
SQL
count_rows() { # name: how many rows each table has
  docker exec -i "$1" psql -v ON_ERROR_STOP=1 -At -F ' ' -U postgres -d accounts <<'SQL'
select format('select %L, count(*) from %I', tablename, tablename) from pg_tables
where schemaname = 'public' and tablename not in ('_sqlx_migrations', 'webhook_feed') order by tablename \gexec
SQL
}
rows="$(count_rows "$run-old")"
docker exec "$run-old" pg_dump -U postgres -Fc accounts >"$dump"

# Two certificate authorities, both made for this run: the database's own, and a stranger's.
for ca in ours stranger; do
  openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=$ca" \
    -keyout "$certificates/$ca.key" -out "$certificates/$ca.pem" 2>/dev/null
done
openssl req -newkey rsa:2048 -nodes -subj "/CN=$run-new" \
  -keyout "$certificates/server.key" -out "$certificates/server.csr" 2>/dev/null
echo "subjectAltName=DNS:$run-new" >"$certificates/names"
openssl x509 -req -days 2 -in "$certificates/server.csr" -extfile "$certificates/names" \
  -CA "$certificates/ours.pem" -CAkey "$certificates/ours.key" -set_serial 1 \
  -out "$certificates/server.pem" 2>/dev/null
chmod 755 "$certificates"
chmod 644 "$certificates"/*.pem
start_database "$run-new" "$postgres" bash -c '
  install -o postgres -m 600 /certificates/server.key /tmp/server.key
  exec docker-entrypoint.sh postgres -c ssl=on -c ssl_cert_file=/certificates/server.pem \
    -c ssl_key_file=/tmp/server.key'
docker exec -i "$run-new" pg_restore -U postgres -d accounts --no-owner --exit-on-error <"$dump"

use_database "$run-new" "?sslmode=verify-full&sslrootcert=/certificates/rds.pem"
refused() { # command
  local said
  if said="$(docker run --rm "${pod[@]}" -v "$certificates/stranger.pem:/certificates/rds.pem:ro" "$image" "$1" 2>&1)"; then
    echo "  FAILED  $1 accepted a database with a stranger's certificate"
    return 1
  fi
  if ! grep -qi certificate <<<"$said" || grep -q "$TOS_DB_PASSWORD" <<<"$said"; then
    echo "  FAILED  what $1 said about the certificate: ${said//$TOS_DB_PASSWORD/(the password)}"
    return 1
  fi
  echo "  ok  $1 refuses it: $(grep -i -m 1 certificate <<<"$said")"
}
refused migrate
refused serve
pod+=(-v "$certificates/ours.pem:/certificates/rds.pem:ro")
docker run --rm "${pod[@]}" "$image" migrate | tee /dev/stderr | grep -q "event feeds go on in era 1"
if ! diff <(echo "$rows") <(count_rows "$run-new"); then
  echo "  FAILED  the tables don't have as many rows as before the move"
  exit 1
fi
for table in accounts apps browser_sessions refresh_tokens webhook_events; do
  grep -E "^$table [1-9]" <<<"$rows" || { echo "  FAILED  $table was empty before the move"; exit 1; }
done | xargs echo "  ok  every table has as many rows as before the move:"
start_copy 1
start_copy 2
python3 deploy/pods/two_copies.py --run "$run" after-move

echo "7. production mode: the names in deploy/pod.yaml with made-up values, and nothing else"
docker rm -fv "$run-1" "$run-2" >/dev/null
docker exec "$run-new" createdb -U postgres production
pod_names() { # sections of deploy/pod.yaml
  awk -v wanted=" $* " '/^[a-z_]+:/ { on = index(wanted, " " $1 " ") }
    on && /^  / && match($0, /[A-Z][A-Z0-9_]+/) { print substr($0, RSTART, RLENGTH) }' deploy/pod.yaml
}
development() { # name: its published value, which production must refuse
  sed -n "s/^$1=//p" .env.example | tr -d "'"
}
(
  unset "${names[@]}"
  export ACCOUNTS_ENVIRONMENT=production ACCOUNTS_DELIVERY=providers ACCOUNTS_COOKIE_SECURE=true
  export ACCOUNTS_PUBLIC_URL=https://accounts.example
  export SILICON_ACCOUNTS_BACKEND_URL=https://backend.accounts.example
  export SILICON_ORGANIZATIONS_URL=https://organizations.example
  export SILICON_ORGANIZATIONS_BACKEND_URL=https://backend.organizations.example
  export SILICON_TING_BACKEND_URL=https://backend.ting.example
  export SILICON_INTERFACES_BACKEND_URL=https://backend.interfaces.example
  export SILICON_APPS_URL=https://apps.example SILICON_DEVELOPERS_URL=https://developers.example
  export ACCOUNTS_DOCS_URL=https://docs.example ACCOUNTS_IRIS_BASE_URL=https://iris.example
  export ACCOUNTS_IP_TIMEZONE_HEADERS=x-visitor-time-zone ACCOUNTS_EXTRA_ALLOWED_ORIGINS=https://www.accounts.example
  export ACCOUNTS_POSTMARK_FROM=accounts@mail.example ACCOUNTS_REPORT_RECIPIENTS=reports@mail.example
  export ACCOUNTS_PROFILE_DIRECTORY_APP_IDS=directory-app ACCOUNTS_LOG_FILTER=info
  export ACCOUNTS_DATABASE_MAX_CONNECTIONS=5 ACCOUNTS_SERVER_THREADS=2
  export ACCOUNTS_JWT_KEY_ID=made-up ACCOUNTS_ENCRYPTION_CURRENT_VERSION=1
  export ACCOUNTS_TWILIO_VERIFY_SERVICE_SID=made-up-verify ACCOUNTS_TWILIO_MESSAGING_SERVICE_SID=made-up-messaging
  export ACCOUNTS_TWILIO_FROM=+15555550100 ACCOUNTS_TWILIO_ACCOUNT_SID=made-up-account
  export ACCOUNTS_GOOGLE_CLIENT_ID=google-example-only
  export ACCOUNTS_APPLE_SERVICES_ID=apple.example.only ACCOUNTS_APPLE_TEAM_ID=EXAMPLETEAM ACCOUNTS_APPLE_KEY_ID=EXAMPLEKEY
  # Should it ever send something, the stand-in gets it.
  export ACCOUNTS_POSTMARK_API_URL="http://$run-hook:8080/postmark" ACCOUNTS_TWILIO_API_URL="http://$run-hook:8080/twilio"
  export ACCOUNTS_TWILIO_VERIFY_API_URL="http://$run-hook:8080/twilio-verify"
  export ACCOUNTS_DATABASE_URL="postgres://postgres:$TOS_DB_PASSWORD@$run-new:5432/production?sslmode=verify-full&sslrootcert=/certificates/rds.pem"
  for name in ACCOUNTS_TOKEN_PEPPER ACCOUNTS_JWT_PRIVATE_KEY ACCOUNTS_SITE_KEY ACCOUNTS_INTERNAL_TOKEN \
    ACCOUNTS_INTERFACES_INTERNAL_TOKEN ACCOUNTS_POSTMARK_SERVER_TOKEN ACCOUNTS_TWILIO_AUTH_TOKEN ACCOUNTS_GOOGLE_CLIENT_SECRET; do
    export "$name=$(secret)"
  done
  export ACCOUNTS_ENCRYPTION_KEYRING ACCOUNTS_APPLE_PRIVATE_KEY
  ACCOUNTS_ENCRYPTION_KEYRING="{\"1\":\"$(secret)\"}"
  ACCOUNTS_APPLE_PRIVATE_KEY="$(openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256)"

  optional="$(pod_names optional:)"
  all=(-v "$certificates/ours.pem:/certificates/rds.pem:ro")
  needed=("${all[@]}") unnamed=("${all[@]}") without_four=("${all[@]}")
  four=" ACCOUNTS_SITE_KEY ACCOUNTS_INTERNAL_TOKEN ACCOUNTS_INTERFACES_INTERNAL_TOKEN ACCOUNTS_JWT_KEY_ID "
  for name in $(pod_names env: secrets:); do
    if [ -z "${!name:-}" ]; then
      echo "  FAILED  deploy/pod.yaml names $name; give it a made-up value here"
      exit 1
    fi
    all+=(-e "$name")
    [ "$name" = ACCOUNTS_ENVIRONMENT ] || unnamed+=(-e "$name")
    [[ "$four" = *" $name "* ]] || without_four+=(-e "$name")
    grep -qx "$name" <<<"$optional" || needed+=(-e "$name")
  done
  docker run --rm "${limits[@]}" "${needed[@]}" "$image" migrate
  docker run -d --name "$run-1" "${limits[@]}" "${needed[@]}" -p 127.0.0.1::8080 "$image" serve >/dev/null
  docker run -d --name "$run-2" "${limits[@]}" "${all[@]}" -p 127.0.0.1::8080 "$image" serve >/dev/null
  python3 deploy/pods/two_copies.py --run "$run" production

  docker rm -fv "$run-2" >/dev/null
  docker run -d --name "$run-2" "${limits[@]}" "${without_four[@]}" -p 127.0.0.1::8080 "$image" serve >/dev/null
  address="$(docker port "$run-2" 8080/tcp | head -1)"
  for _ in $(seq 60); do
    curl -fsS "http://$address/readyz" >/dev/null 2>&1 && break
    sleep 0.5
  done
  curl -fsS "http://$address/readyz" >/dev/null
  for name in $four; do
    warned="$(docker logs "$run-2" 2>&1 | grep -c "$name is not set: " || true)"
    named="$(docker logs "$run-1" 2>&1 | grep -c "$name is not set: " || true)"
    if [ "$warned $named" != "1 0" ]; then
      echo "  FAILED  $warned warnings without $name, $named with it"
      exit 1
    fi
  done
  echo "  ok  without$four it starts, and warns once about each"

  mode=production flags=("${all[@]}")
  refuses() { # name, a value only development may have, and "secret" when the value must not be shown
    docker rm -fv "$run-2" >/dev/null
    env "$1=$2" docker run -d --name "$run-2" "${limits[@]}" "${flags[@]}" "$image" serve >/dev/null
    local state said
    for _ in $(seq 40); do
      state="$(docker inspect -f '{{.State.Status}} {{.State.ExitCode}}' "$run-2")"
      [[ "$state" = exited* ]] && break
      sleep 0.25
    done
    said="$(docker logs "$run-2" 2>&1)"
    if [ "$state" = "exited 0" ] || [[ "$state" != exited* ]] || ! grep -q "$1" <<<"$said"; then
      echo "  FAILED  $mode, with the development value of $1: $state"
      return 1
    fi
    if [ "${3:-}" = secret ] && grep -qF -- "$2" <<<"$said"; then
      echo "  FAILED  it shows the value of $1"
      return 1
    fi
    echo "  ok  $mode: it doesn't start with the development value of $1"
  }
  for name in ACCOUNTS_TOKEN_PEPPER ACCOUNTS_ENCRYPTION_KEYRING ACCOUNTS_JWT_PRIVATE_KEY; do
    refuses "$name" "$(development "$name")" secret
  done
  refuses ACCOUNTS_DELIVERY local
  refuses ACCOUNTS_COOKIE_SECURE false
  refuses ACCOUNTS_PUBLIC_URL http://localhost:8590
  refuses SILICON_ACCOUNTS_BACKEND_URL http://localhost:8589
  # The image itself says production, so a lost setting doesn't switch the checks off.
  mode="without ACCOUNTS_ENVIRONMENT" flags=("${unnamed[@]}")
  refuses ACCOUNTS_TOKEN_PEPPER "$(development ACCOUNTS_TOKEN_PEPPER)" secret
  refuses ACCOUNTS_DELIVERY local
)
echo "two copies: everything passed"
