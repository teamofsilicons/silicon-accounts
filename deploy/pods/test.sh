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
failed=0

# Both always run, so that one try shows everything that is wrong.
deploy/pods/two-copies.sh "$image" 2>&1 | tee "$log" || failed=1
passed="$(grep -c '^  ok  ' "$log" || true)"
if [ "$passed" -lt 50 ] || ! grep -q '^two copies: everything passed$' "$log"; then
  echo "two copies: not finished, $passed checks passed"
  failed=1
fi

deploy/pods/two-copies.sh "$image" api 2>&1 | tee "$log" || failed=1
if ! grep -q '^API test: everything passed$' "$log"; then
  echo "the API test did not pass"
  failed=1
fi

[ "$failed" = 0 ] && echo "all backend tests passed"
exit "$failed"
