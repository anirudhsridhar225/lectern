#!/usr/bin/env bash
# Local test pipeline: the same stages CI will run once it exists.
#
#   scripts/pipeline.sh            lint + build + tests + browser e2e
#   scripts/pipeline.sh --quick    lint + build + tests (no browser e2e)
#
# Needs Docker (Postgres + Mailpit for the server tests) and, for the e2e stage,
# chromium on PATH. Starts the compose stack if it isn't running and leaves it up.
# The e2e stage builds and starts its own server on a free port (see e2e()).
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
quick=0
[[ "${1:-}" == "--quick" ]] && quick=1

# Load .env (DATABASE_URL etc.) when not run through mise.
if [[ -z "${DATABASE_URL:-}" ]]; then
  env_file=.env
  [[ -f $env_file ]] || env_file=.env.example
  set -a; source "$env_file"; set +a
fi

failed=()
stage() {
  local name=$1; shift
  printf '\n\033[1m==> %s\033[0m\n' "$name"
  local t0=$SECONDS
  if "$@"; then
    printf '\033[32m✓ %s (%ss)\033[0m\n' "$name" $((SECONDS - t0))
  else
    printf '\033[31m✗ %s (%ss)\033[0m\n' "$name" $((SECONDS - t0))
    failed+=("$name")
  fi
}

ensure_stack() {
  command -v docker >/dev/null || { echo "docker not found: server tests need Postgres"; return 1; }
  docker compose up -d --wait
}

server_pid="" work=""
cleanup() {
  [[ -n $server_pid ]] && kill "$server_pid" 2>/dev/null
  [[ -n $work ]] && rm -rf "$work"
  return 0
}
trap cleanup EXIT

# Browser e2e against a server built from *this* checkout, on a free port, with a
# throwaway data dir, so it never tests (or disturbs) a dev server on :8787.
e2e() {
  command -v chromium >/dev/null || { echo "chromium not on PATH"; return 1; }
  # Client UI against a fake core: needs only the frontend build (stage above).
  timeout 120 node scripts/e2e/devices-ui.mjs || return 1
  local server=crates/server/Cargo.toml
  cargo build -q --locked --manifest-path $server || return 1
  local port url bin
  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
  url="http://localhost:$port"
  bin="$(cargo metadata --format-version 1 --no-deps --manifest-path $server | jq -r .target_directory)/debug/lectern-server"
  work=$(mktemp -d -t lectern-e2e-XXXXXX)
  LECTERN_ADDR="127.0.0.1:$port" LECTERN_PUBLIC_URL="$url" LECTERN_DATA="$work/data" \
    "$bin" >"$work/server.log" 2>&1 &
  server_pid=$!
  for _ in $(seq 60); do
    curl -fsS "$url/health" >/dev/null 2>&1 && break
    sleep 0.5
  done
  curl -fsS "$url/health" >/dev/null || { echo "server did not start:"; cat "$work/server.log"; return 1; }

  export LECTERN_E2E_URL=$url
  # Each script gets a hard timeout: the CDP helpers wait for page loads without one.
  timeout 180 node scripts/e2e/hosted-pages.mjs || { tail -40 "$work/server.log"; return 1; }
  # Auth routes allow bursts of 20 refilling at 1/s per IP; hosted-pages drains the
  # bucket, so let it refill rather than weakening the production limiter.
  sleep 21
  timeout 180 node scripts/e2e/passkeys.mjs || { tail -40 "$work/server.log"; return 1; }
}

stage "install deps"    pnpm install --frozen-lockfile --prefer-offline
stage "rustfmt"         scripts/cargo-all.sh fmt --all --check
stage "clippy"          scripts/cargo-all.sh clippy --workspace --all-targets --locked -- -D warnings
stage "svelte-check"    pnpm -C apps/client check
stage "frontend build"  pnpm -C apps/client build
stage "site check"      pnpm -C apps/site check
stage "site build"      pnpm -C apps/site build
stage "dev stack"       ensure_stack
stage "rust tests"      scripts/cargo-all.sh test --workspace --locked
if ((quick == 0)); then stage "browser e2e" e2e; fi

echo
if ((${#failed[@]})); then
  printf '\033[31mPIPELINE FAILED:\033[0m %s\n' "${failed[*]}"
  exit 1
fi
printf '\033[32mPIPELINE PASSED\033[0m\n'
