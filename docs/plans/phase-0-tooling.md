# Phase 0: tooling guardrails (progress)

Worktree `../lectern-tooling`, branch `tooling-guardrails` (from `restructure-monorepo`).
Parent plan: `docs/plans/p2p-local-first.md` on branch `p2p-local-first` (`../lectern-p2p`).
Paused 2026-11-10, to be picked up later.

## Done
- **Commit `2657f14`**: formatting only. Adds `rustfmt.toml` (`max_width = 120`, which
  matched the existing style with the least churn) and applies `cargo fmt`.
- **Uncommitted, written and syntax-checked:**
  - `lefthook.yml`
    - pre-commit (parallel, runs only when matching files are staged): rustfmt check,
      clippy `-D warnings`, svelte-check
    - post-commit: `scripts/hooks/post-commit.sh` runs the pipeline in the background
    - pre-push: `scripts/pipeline.sh` (blocking)
  - Root `package.json` gets `lefthook` as a devDependency plus a `prepare: lefthook
    install` script. The hooks are already installed in the shared `.git/hooks`.
  - `scripts/pipeline.sh` stages:
    1. install deps
    2. rustfmt
    3. clippy
    4. svelte-check
    5. frontend build
    6. dev stack
    7. rust tests
    8. browser e2e

    `--quick` skips e2e.
  - `scripts/hooks/post-commit.sh`: runs in the background, a newer commit cancels the
    older run, logs go to `<git-dir>/lectern-pipeline/<sha>.log` (+ `latest.log`), and
    `notify-send` reports the result.
  - `mise.toml` tasks: `lint` (fmt + clippy + svelte-check), `fmt`, `test` (no longer
    excludes the client crate), `pipeline`, `pipeline:quick`, `pipeline:log`.
  - `compose.yaml`: `name: lectern`, so all worktrees share one Postgres/Mailpit stack
    instead of colliding on :5432.
  - `scripts/e2e/*.mjs`: the base URL comes from `LECTERN_E2E_URL` (default
    `http://localhost:8787`).
- **GitHub board:** https://github.com/users/anirudhsridhar225/projects/1 (linked to
  the repo). Issues #2–#9 are labelled `ci`, all in Todo; #5–#8 are also labelled
  `blocked:infra`.

## First pipeline run (before fixes): failures and fixes applied
| Stage | Cause | Fix (in place, not yet re-verified) |
|---|---|---|
| svelte-check, frontend build | the new worktree had no `apps/client/node_modules` | added "install deps" stage (`pnpm install --frozen-lockfile`) |
| dev stack | compose project named after the directory → second stack on the same ports | `name: lectern` in `compose.yaml` |
| browser e2e (hung 11 min) | `passkeys.mjs` ran right after `hosted-pages.mjs`, hit the auth rate limiter (burst 20, refill 1/s) and got 429; the CDP helpers wait for a page load with no timeout | 21 s pause between the scripts, `timeout 180` per script |
| (latent) | e2e tested whatever server was on :8787 (the dev server from the main checkout) | pipeline now builds and starts its own server from the worktree on a free port with a temp `LECTERN_DATA` |

rustfmt, clippy and rust tests passed. `hosted-pages.mjs` passes when run alone.

## Verification (2026-11-13)
- `scripts/pipeline.sh` passed on every stage. Browser e2e took 44 s; the first run hung for 11 min.
- pre-commit: a commit that added a clippy warning (`&Vec<i32>` param) was blocked; rustfmt and clippy both failed.
- Worktrees without `lefthook.yml` (main checkout, `../lectern-p2p`): the hooks print
  "No config files ... found" and exit 0, so they don't block anything.
- Caveat: the installed hooks fall back to an absolute lefthook path in
  `lectern-tooling/node_modules`. After this branch merges and the worktree is
  removed, run `pnpm install` on main to reinstall the hooks from there.

## Next steps
1. Open the PR into `restructure-monorepo` (or `main` after PR #1 merges).
2. Rebase `p2p-local-first` onto it, then start P2P phase 1.
