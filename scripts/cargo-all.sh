#!/usr/bin/env bash
# Run one cargo subcommand in every Cargo workspace in the repo:
#   scripts/cargo-all.sh clippy --workspace --all-targets --locked -- -D warnings
# The server has its own workspace and lockfile (see the note in Cargo.toml). Each
# workspace runs even if an earlier one fails, so you see every failure at once.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
sub=$1; shift
status=0
for manifest in Cargo.toml crates/server/Cargo.toml; do
  echo "--- cargo $sub ($manifest)"
  cargo "$sub" --manifest-path "$manifest" "$@" || status=1
done
exit $status
