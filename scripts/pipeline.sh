#!/usr/bin/env bash
# Local test pipeline: the checks CI runs (.github/workflows/ci.yml lint + test,
# e2e.yml browser), in one script.
#
#   scripts/pipeline.sh            lint + build + tests + browser e2e
#   scripts/pipeline.sh --quick    lint + build + tests (no browser e2e)
#
# Needs Docker (Postgres + Mailpit for the server tests) and, for the e2e stage,
# chromium on PATH. Starts the compose stack if it isn't running and leaves it up.
# The e2e stage builds and starts its own server on a free port (scripts/e2e/run.sh).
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

stage "install deps"    pnpm install --frozen-lockfile --prefer-offline
stage "rustfmt"         scripts/cargo-all.sh fmt --all --check
stage "clippy"          scripts/cargo-all.sh clippy --workspace --all-targets --locked -- -D warnings
stage "svelte-check"    pnpm -C apps/client check
stage "client tests"    pnpm -C apps/client test
stage "frontend build"  pnpm -C apps/client build
stage "site check"      pnpm -C apps/site check
stage "site build"      pnpm -C apps/site build
stage "dev stack"       ensure_stack
stage "rust tests"      scripts/cargo-all.sh test --workspace --locked
if ((quick == 0)); then stage "browser e2e" scripts/e2e/run.sh; fi

echo
if ((${#failed[@]})); then
  printf '\033[31mPIPELINE FAILED:\033[0m %s\n' "${failed[*]}"
  exit 1
fi
printf '\033[32mPIPELINE PASSED\033[0m\n'
