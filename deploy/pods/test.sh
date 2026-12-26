#!/usr/bin/env bash
# All backend tests against a finished image. Ends with 0 only if every one of them passed.
#
#   deploy/pods/test.sh IMAGE
#
# 1. two-copies.sh IMAGE: two copies that work as one, the move to a new Postgres with a dump, and
#    encrypted and checked database connections.
# 2. two-copies.sh IMAGE api: every call of the API (api_test.py).
set -euo pipefail
image="${1:?Say which image: deploy/pods/test.sh IMAGE}"
cd "$(dirname "$0")/../.."
docker image inspect "$image" >/dev/null

log="$(mktemp)"
trap 'rm -f "$log"' EXIT
deploy/pods/two-copies.sh "$image" 2>&1 | tee "$log"
passed="$(grep -c '^  ok  ' "$log" || true)"
if [ "$passed" -lt 40 ] || ! grep -q '^two copies: everything passed$' "$log"; then
  echo "only $passed checks ran, so this proves nothing"
  exit 1
fi
echo "$passed checks passed"

deploy/pods/two-copies.sh "$image" api 2>&1 | tee "$log"
if ! grep -q '^API test: everything passed$' "$log"; then
  echo "the API test did not finish"
  exit 1
fi
