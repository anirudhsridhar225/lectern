#!/usr/bin/env bash
# Browser e2e: the client's Devices / sync UI in headless Chromium against a fake
# Rust core (devices-ui.mjs).
#
# The single entry point for both scripts/pipeline.sh (stage "browser e2e") and
# the `browser` job in .github/workflows/e2e.yml, so the two can't drift.
#
# Needs: the client build (`pnpm -C apps/client build`), Node 22+, and Chrome or
# Chromium. Env (all optional):
#   LECTERN_E2E_CHROMIUM  browser binary (default: chromium)
#   LECTERN_E2E_SHOTS     screenshot dir (default: devices-ui makes its own temp dir)
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

chrome=${LECTERN_E2E_CHROMIUM:-chromium}
command -v "$chrome" >/dev/null || { echo "$chrome not on PATH (LECTERN_E2E_CHROMIUM picks another browser)"; exit 1; }

# A hard timeout: the CDP helpers wait for page loads without one.
timeout 120 node scripts/e2e/devices-ui.mjs
