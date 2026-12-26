#!/usr/bin/env bash
# Starts two copies of the image next to each other on one empty Postgres and checks that they work
# as one service (two_copies.py has the checks). Needs Docker and Python 3, nothing else.
#
#   deploy/pods/two-copies.sh                          builds the image and tests it
#   IMAGE=silicon-accounts:mine deploy/pods/two-copies.sh   tests an image that is already built
#   deploy/pods/two-copies.sh start                    only: it migrates, starts and answers
#   KEEP=1 deploy/pods/two-copies.sh                   leaves everything running to look around
#
# Every secret is made here, for this run only. Containers and the network are removed at the end,
# also after a failure.
set -euo pipefail
cd "$(dirname "$0")/../.."

run="tos-accounts-$$"
net="$run"
image="${IMAGE:-tos-accounts:two-copies}"
postgres="${POSTGRES_IMAGE:-postgres:16}"

cleanup() {
  status=$?
  if [ "$status" -ne 0 ]; then
    for c in "$run-1" "$run-2"; do
      echo "--- last lines of $c"
      docker logs --tail 40 "$c" 2>&1 || true
    done
  fi
  if [ -n "${KEEP:-}" ]; then
    echo "left running (KEEP): network $net, containers $run-*"
  else
    docker rm -fv "$run-1" "$run-2" "$run-db" "$run-hook" >/dev/null 2>&1 || true
    docker network rm "$net" >/dev/null 2>&1 || true
  fi
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

if [ -z "${IMAGE:-}" ]; then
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
export ACCOUNTS_DATABASE_URL="postgres://postgres:$TOS_DB_PASSWORD@$run-db:5432/accounts"
export ACCOUNTS_TOKEN_PEPPER ACCOUNTS_ENCRYPTION_KEYRING ACCOUNTS_JWT_PRIVATE_KEY
ACCOUNTS_TOKEN_PEPPER="$(secret)"
ACCOUNTS_ENCRYPTION_KEYRING="{\"1\":\"$(secret)\"}"
ACCOUNTS_JWT_PRIVATE_KEY="$(secret)"
export ACCOUNTS_ENCRYPTION_CURRENT_VERSION=1
export ACCOUNTS_JWT_KEY_ID=two-copies
export ACCOUNTS_INTERNAL_TOKEN="$TOS_APPS_TOKEN"
export ACCOUNTS_DELIVERY=local
export ACCOUNTS_EXPOSE_DEV_OUTBOX=true
export ACCOUNTS_WEBHOOK_ALLOW_PRIVATE=true
export ACCOUNTS_TRUST_FORWARDED_FOR=true
export ACCOUNTS_LOG_FILTER=info
settings=()
for name in ACCOUNTS_ENVIRONMENT ACCOUNTS_PUBLIC_URL SILICON_ACCOUNTS_BACKEND_URL \
  ACCOUNTS_DATABASE_URL ACCOUNTS_TOKEN_PEPPER ACCOUNTS_ENCRYPTION_KEYRING \
  ACCOUNTS_ENCRYPTION_CURRENT_VERSION ACCOUNTS_JWT_PRIVATE_KEY ACCOUNTS_JWT_KEY_ID \
  ACCOUNTS_INTERNAL_TOKEN ACCOUNTS_DELIVERY ACCOUNTS_EXPOSE_DEV_OUTBOX \
  ACCOUNTS_WEBHOOK_ALLOW_PRIVATE ACCOUNTS_TRUST_FORWARDED_FOR ACCOUNTS_LOG_FILTER; do
  settings+=(-e "$name")
done
# A pod: read-only disk, no rights, no administrator, little memory, empty /tmp.
pod=(--network "$net" --read-only --tmpfs /tmp:size=16m --cap-drop ALL
  --security-opt no-new-privileges --memory 256m --cpus 1 "${settings[@]}")

docker network create "$net" >/dev/null
docker run -d --name "$run-db" --network "$net" -e POSTGRES_PASSWORD -e POSTGRES_DB=accounts \
  "$postgres" >/dev/null
docker run -d --name "$run-hook" --network "$net" -p 127.0.0.1::8080 \
  -v "$PWD/deploy/pods/webhook_receiver.py:/receiver.py:ro" python:3-alpine \
  python3 -u /receiver.py >/dev/null
for _ in $(seq 60); do
  docker exec "$run-db" pg_isready -q -h 127.0.0.1 -U postgres -d accounts && break
  sleep 1
done

echo "migrate, twice"
docker run --rm "${pod[@]}" "$image" migrate
docker run --rm "${pod[@]}" "$image" migrate | tee /dev/stderr | grep -q "nothing to apply"

start_copy() { # number
  docker run -d --name "$run-$1" "${pod[@]}" -p 127.0.0.1::8080 "$image" serve >/dev/null
}
start_copy 1
start_copy 2

if [ "${1:-}" = start ]; then
  python3 deploy/pods/two_copies.py --run "$run" start
  exit 0
fi
python3 deploy/pods/two_copies.py --run "$run" part1

echo "both copies start again with nothing kept"
docker rm -fv "$run-1" "$run-2" >/dev/null
start_copy 1
start_copy 2
python3 deploy/pods/two_copies.py --run "$run" part2
echo "two copies: everything passed"
