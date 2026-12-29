#!/usr/bin/env bash
# Local Accounts frontend with the production API. Signed-out pages only: the pages call
# backend.accounts.teamofsilicons.com, which is another site than localhost, so the browser sends no session cookie.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PORT=9100
export SILICON_ACCOUNTS_BACKEND_URL=https://backend.accounts.teamofsilicons.com
export SILICON_ACCOUNTS_URL=http://localhost:9100
export NEXT_DIST_DIR=.next-live-9100
exec pnpm -C "$ROOT/web" dev --hostname localhost
