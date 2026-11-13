# Clear RustSec advisories: rusqlite + quick-xml (#10)

Status: **approved 2026-11-13, implemented** (see "Outcome" at the end) · worktree `../lectern-deps-security` (branch `deps-security`)

## Problem
`cargo deny` flags three advisories in the client crate. `deny.toml` (PR #12) ignores
them for now.

| Advisory | Crate | Fixed in |
|---|---|---|
| RUSTSEC-2026-0459 (bundled SQLite CVE) | libsqlite3-sys 0.30.1 via rusqlite 0.32 | libsqlite3-sys ≥ 0.39 → rusqlite ≥ 0.41 |
| RUSTSEC-2026-0194 / -0195 (quadratic dup-attr check, unbounded `NsReader` alloc) | quick-xml 0.37.5 (direct dep) | quick-xml ≥ 0.41 |

## What the spike found
I tried the upgrades in this worktree, then reverted them.

1. **quick-xml is easy.** Pin `0.41`, the version feed-rs 2.4 uses. (Tauri's plist
   still brings in 0.42, so we go from three copies to two.) One line changes: feed-rs turns on quick-xml's `encoding`
   feature, which removes `Attribute::unescape_value`. The OPML import
   (`feeds.rs:560`) switches to
   `a.decoded_and_normalized_value(XmlVersion::Implicit1_0, reader.decoder())`.
2. **rusqlite is blocked by the server, not by our code.** Only one package per
   lockfile may declare `links = "sqlite3"`. sqlx's sqlite driver still takes part in
   resolution even though the server only uses Postgres (cargo#7880). It needs
   libsqlite3-sys `^0.30.1` (sqlx 0.8.6) or `<0.38` (sqlx 0.9.0). Every patched
   libsqlite3-sys is ≥ 0.39, so **no sqlx release can share a lockfile with a patched
   rusqlite.**
3. **With the server in its own workspace, it all works:**
   - rusqlite 0.42 compiles with **no code changes**, and clippy `-D warnings` is clean.
   - The server builds alone, and its lockfile contains no libsqlite3-sys at all.
   - `cargo deny check advisories` passes in both workspaces with the three ignores
     removed.

## Options for the sqlite conflict
- **A. Split `crates/server` into its own Cargo workspace and lockfile (recommended).**
  The P2P plan retires the server anyway, so this is a small, reversible split along
  a line that's already planned. Proto stays shared through a path dependency.
- B. Wait for an sqlx release that allows libsqlite3-sys ≥ 0.39. There's no date, and
  the advisory stays ignored meanwhile.
- C. Drop `bundled` and link the system SQLite. libsqlite3-sys is still flagged by
  version, and this breaks Windows, mobile and reproducible builds.
- D. Move the server off sqlx. Too much work for a component that's being retired.

## Plan (option A)
1. **Tests first, on the current versions**, so the upgrade has something to prove
   against. The client crate has zero tests today.
   - Move the OPML parsing out of `import_opml` into a pure
     `parse_opml(&str) -> Result<Vec<OpmlFeed>>`. Test it on:
     - nested folders
     - `text` fallback
     - self-closing outlines
     - entities (`&amp;`)
     - malformed XML (should return an error)
     - duplicate attributes (should be rejected or ignored, without hanging)
   - DB tests on a temp dir:
     - `db::open` is idempotent
     - each module round-trips: feeds, library, sync dirty flags
   - Commit a fixture DB written by the current rusqlite 0.32 (SQLite 3.46). The new
     code must open it and read the data back, which checks on-disk compatibility
     across the bundled SQLite jump.
2. **Split the workspace:**
   - root `members = ["apps/client/src-tauri", "crates/proto"]`, `exclude = ["crates/server"]`
   - `crates/server` gets `[workspace]` plus its own `[workspace.dependencies]` and `Cargo.lock`
   - proto stays in the root workspace; the server uses it via path
3. **Bump:** rusqlite `0.42` (bundled), quick-xml `0.41`, plus the one-line OPML change.
4. **Update everything that assumes one workspace:**
   - `scripts/pipeline.sh`: fmt, clippy and test run against both manifests; e2e builds the server with `--manifest-path crates/server/Cargo.toml`
   - `lefthook.yml`: pre-commit fmt and clippy cover both workspaces
   - `mise.toml`: dev, test, lint and fmt tasks
   - `.github/workflows/ci.yml` (#13): lint and test steps run per workspace; `rust-cache` gets both `workspaces`
   - `.github/workflows/audit.yml` + `deny.toml` (#12): cargo-deny runs per manifest; **remove the three ignores**
   - `.github/dependabot.yml`: add the `/crates/server` cargo directory
   - `deploy/Dockerfile` (+ dockerignore): build from `crates/server` directly, which retires the `sed members` hack
   - `.gitignore`: `crates/server/target`
5. **Verify end to end:**
   - full `scripts/pipeline.sh`, including browser e2e against the separately built server
   - `cargo deny check` in both workspaces, with no ignores
   - `docker build -f deploy/Dockerfile .`
   - GitHub CI green on the branch
   - manual desktop smoke test (`pnpm tauri dev`): open the existing library DB, import an OPML file, refresh feeds, sign in and sync

## Ordering
This touches `ci.yml` (#13) and `audit.yml`/`deny.toml` (#12). The cleanest path is to
merge #11–#13 first and branch from `main`. If you don't want to wait, I'll stack it
on `ci-audit` and fold the `ci.yml` changes in after #13 merges.

## Risks
- Two lockfiles: the same crate can resolve to different versions on the client and
  server sides, and the build is cold twice in CI (mitigated by rust-cache with two
  workspaces). Acceptable until the server is retired.
- Ten rusqlite releases of behaviour changes that the compiler can't see. The fixture
  DB and round-trip tests are the guard.
- Changing how attribute values are decoded could change titles with odd whitespace,
  since `normalized_value` follows XML attribute normalization. The OPML tests pin the
  expected output.

## Outcome
- Three commits: baseline tests (passing on the old versions), workspace split (no
  version changes), version bump.
- rusqlite 0.32 → 0.42 (libsqlite3-sys 0.30.1 → 0.40.0, bundled SQLite 3.46.0 →
  3.54.1): no code changes. quick-xml 0.37 → 0.41: one call site changed.
- One intended behaviour change: OPML attribute values now get XML whitespace
  normalization (tab/newline → space). There's a test for it.
- `cargo deny check` passes in both workspaces with `ignore = []`, and `pnpm audit`
  is clean.
- Tests: 19 client tests, including the rusqlite-0.32 fixture DB and LWW sync; server
  tests unchanged and passing.
