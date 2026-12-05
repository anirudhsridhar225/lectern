#!/usr/bin/env bash
# Local test pipeline: the checks CI runs (.github/workflows/ci.yml lint + test,
# e2e.yml browser), in one script.
#
#   scripts/pipeline.sh            lint + build + tests + browser e2e
#   scripts/pipeline.sh --quick    lint + build + tests (no browser e2e)
#
# The e2e stage needs chromium on PATH (scripts/e2e/run.sh).
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
quick=0
[[ "${1:-}" == "--quick" ]] && quick=1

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

stage "install deps"    pnpm install --frozen-lockfile --prefer-offline
stage "rustfmt"         cargo fmt --all --check
stage "clippy"          cargo clippy --workspace --all-targets --locked -- -D warnings
stage "svelte-check"    pnpm -C apps/client check
stage "client tests"    pnpm -C apps/client test
stage "frontend build"  pnpm -C apps/client build
stage "site check"      pnpm -C apps/site check
stage "site build"      pnpm -C apps/site build
stage "rust tests"      cargo test --workspace --locked
if ((quick == 0)); then stage "browser e2e" scripts/e2e/run.sh; fi

echo
if ((${#failed[@]})); then
  printf '\033[31mPIPELINE FAILED:\033[0m %s\n' "${failed[*]}"
  exit 1
fi
printf '\033[32mPIPELINE PASSED\033[0m\n'
