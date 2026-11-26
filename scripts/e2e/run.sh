#!/usr/bin/env bash
# Browser e2e: the three scripts in this directory, the last two against a
# lectern-server built from *this* checkout on a free port with a throwaway data
# dir, so it never tests (or disturbs) a dev server on :8787.
#
# The single entry point for both scripts/pipeline.sh (stage "browser e2e") and
# the `browser` job in .github/workflows/e2e.yml, so the two can't drift.
#
# Needs: Postgres + Mailpit on their default ports (`docker compose up -d`),
# the client build (`pnpm -C apps/client build`), Node 22+, jq, and Chrome or
# Chromium. Env (all optional):
#   LECTERN_E2E_CHROMIUM  browser binary (default: chromium)
#   LECTERN_E2E_SHOTS     screenshot dir (default: devices-ui makes its own temp
#                         dir; hosted-pages writes to the system temp dir)
#   LECTERN_E2E_LOG       keep the server log at this path (default: deleted on exit)
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

# Load .env (DATABASE_URL etc.) when not run through mise or the pipeline.
if [[ -z "${DATABASE_URL:-}" ]]; then
  env_file=.env
  [[ -f $env_file ]] || env_file=.env.example
  set -a; source "$env_file"; set +a
fi

chrome=${LECTERN_E2E_CHROMIUM:-chromium}
command -v "$chrome" >/dev/null || { echo "$chrome not on PATH (LECTERN_E2E_CHROMIUM picks another browser)"; exit 1; }

server_pid=""
work=$(mktemp -d -t lectern-e2e-XXXXXX)
log=${LECTERN_E2E_LOG:-$work/server.log}
mkdir -p "$(dirname "$log")"
cleanup() {
  [[ -n $server_pid ]] && kill "$server_pid" 2>/dev/null
  rm -rf "$work"
  return 0
}
trap cleanup EXIT

# Each script gets a hard timeout: the CDP helpers wait for page loads without one.
# Client UI against a fake core: needs only the frontend build.
timeout 120 node scripts/e2e/devices-ui.mjs

server=crates/server/Cargo.toml
cargo build -q --locked --manifest-path $server
port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
url="http://localhost:$port"
bin="$(cargo metadata --format-version 1 --no-deps --manifest-path $server | jq -r .target_directory)/debug/lectern-server"
LECTERN_ADDR="127.0.0.1:$port" LECTERN_PUBLIC_URL="$url" LECTERN_DATA="$work/data" \
  "$bin" >"$log" 2>&1 &
server_pid=$!
for _ in $(seq 60); do
  curl -fsS "$url/health" >/dev/null 2>&1 && break
  sleep 0.5
done
curl -fsS "$url/health" >/dev/null || { echo "server did not start:"; cat "$log"; exit 1; }

export LECTERN_E2E_URL=$url
timeout 180 node scripts/e2e/hosted-pages.mjs || { tail -40 "$log"; exit 1; }
# Auth routes allow bursts of 20 refilling at 1/s per IP; hosted-pages drains the
# bucket, so let it refill rather than weakening the production limiter.
sleep 21
timeout 180 node scripts/e2e/passkeys.mjs || { tail -40 "$log"; exit 1; }
