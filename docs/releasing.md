# Releasing Lectern

Releases are built and published by [`.github/workflows/release.yml`](../.github/workflows/release.yml)
when a `vX.Y.Z` tag is pushed. It publishes a GitHub Release with:

- `Lectern_<version>_universal.dmg`: macOS app (Apple Silicon + Intel), ad-hoc signed, not notarized
- `Lectern_<version>_iOS_unsigned.ipa`: unsigned iOS app for sideloading with AltStore or Sideloadly
- `SHA256SUMS.txt`: checksums of both

and `docs/releases/<version>.md` as the release text.

## Branch model

Each release has a branch `release/X.Y.Z`, cut from `main`. Protect it like `main`
(no direct pushes; changes go in by pull request). Fixes found while preparing the
release land on `main` first where possible and are cherry-picked into the release
branch by PR. The tag `vX.Y.Z` is created on the release branch; the workflow refuses
a tag whose commit isn't on a `release/*` branch.

## Steps

1. **Cut the branch:** `git switch -c release/X.Y.Z origin/main`.
2. **Set the version** in all four places (the workflow fails if they disagree):
   - `apps/client/src-tauri/tauri.conf.json` (`version`, the source of truth)
   - `apps/client/src-tauri/Cargo.toml` (`[package] version`; then run `cargo check -p lectern`
     so `Cargo.lock` follows, since the builds use `--locked`)
   - `apps/client/package.json` (`version`)
   - `apps/client/src-tauri/gen/apple/project.yml` (`CFBundleShortVersionString`, and
     `CFBundleVersion` to match). Also update the same two keys in
     `gen/apple/lectern_iOS/Info.plist` so the checked-in project agrees.
3. **Write the release notes** in `docs/releases/X.Y.Z.md`: what's new, how to install each
   build, known limitations. Copy the previous release's file as a starting point. The
   file is the release body, so it's Markdown that GitHub renders; no top-level title
   (the release is titled "Lectern X.Y.Z").
4. **Open a PR into `release/X.Y.Z`** with those changes and merge it.
5. **Dry run** on the release branch. It builds everything exactly as a release would,
   checks the files, and prints the checksums in the job summary, but publishes nothing:

   ```sh
   gh workflow run release.yml --ref release/X.Y.Z
   gh run watch "$(gh run list --workflow release.yml --limit 1 --json databaseId --jq '.[0].databaseId')"
   ```

   The `.dmg` and `.ipa` are kept as workflow artifacts for 5 days; download them with
   `gh run download <run-id>` and try them before tagging.
6. **Tag and push** from the release branch:

   ```sh
   git switch release/X.Y.Z && git pull --ff-only
   git tag -a vX.Y.Z -m "Lectern X.Y.Z"
   git push origin vX.Y.Z
   ```

   The workflow checks that the tag is exactly `v` + the version in `tauri.conf.json` and
   that the commit is on a `release/*` branch, builds, and creates the release. If a job
   fails after the release was created, re-running the workflow replaces the release's
   files instead of failing.
7. **Merge back:** open a PR from `release/X.Y.Z` into `main` if the branch has changes
   `main` doesn't (the version bump, the notes, cherry-picks).

## What the workflow runs

| Job | Runner | On |
|-----|--------|----|
| `preflight`: versions agree, notes exist, tag matches and is on `release/*` | `ubuntu-latest` | tag, dispatch, PRs that change `release.yml` |
| `macos`: `tauri build --target universal-apple-darwin --bundles dmg`, checks the signature and both architectures | `xcode-27` (Xcode 27.2) | tag, dispatch |
| `ios`: `tauri ios build --no-sign`, checks the `.ipa` layout, version and arm64 binary | `xcode-27` (Xcode 27.2) | tag, dispatch |
| `checksums`: `SHA256SUMS.txt` and the job summary | `ubuntu-latest` | tag, dispatch |
| `publish`: `gh release create` (the only job with write access) | `ubuntu-latest` | tag |

**Cost:** the repository is private, so macOS runner minutes count 10x against the
Actions quota. A release (or a dry run) is two cold macOS release builds with LTO, so
expect it to take tens of minutes per job. Don't dispatch it casually. On pull requests
that change the workflow only `preflight` runs.

There is no Rust build cache in this workflow on purpose: tag runs can't use caches from
other branches, and release files should come from clean builds.

`xcode-27` is GitHub's macOS 27 image with Xcode 27 (a public preview at the time of
writing). If it is retired or misbehaves, `macos-26` with
`DEVELOPER_DIR=/Applications/Xcode_26.6.app/Contents/Developer` is the fallback; update
`runs-on` and `DEVELOPER_DIR` in both macOS jobs, and `.github/actionlint.yaml`.

## Adding signing and notarization later

Nothing here needs Apple credentials today. When there is a paid Apple Developer account:

**macOS (Developer ID + notarization).** Add repository secrets and uncomment the env block
in the `macos` job. `tauri build` reads `APPLE_CERTIFICATE` (base64 `.p12` of a
"Developer ID Application" certificate), `APPLE_CERTIFICATE_PASSWORD`,
`APPLE_SIGNING_IDENTITY`, and for notarization either `APPLE_ID` + `APPLE_PASSWORD` (an
app-specific password) + `APPLE_TEAM_ID`, or an App Store Connect API key
(`APPLE_API_KEY`, `APPLE_API_ISSUER`, `APPLE_API_KEY_PATH`). These override the ad-hoc
`signingIdentity` in `tauri.conf.json`. Then change the `Signature=adhoc` check in the
verify step to `codesign --verify` plus `spctl -a -vv`, and drop the Gatekeeper steps
from the release notes.

**iOS (TestFlight / App Store).** Set `APPLE_DEVELOPMENT_TEAM` and an App Store Connect API
key (`APPLE_API_KEY`, `APPLE_API_ISSUER`, `APPLE_API_KEY_PATH` pointing at the `.p8`
written from a secret) in the `ios` job, remove `--no-sign`, and pass
`--export-method app-store-connect` (or `release-testing`). Uploading to App Store
Connect would be a separate step (`xcrun altool` or the Transporter). The `.ipa` then
isn't meant for sideloading, so rename it and update the notes.

The secrets must only be exposed to the jobs that need them, and only on tag pushes
(guard the steps with `if: needs.preflight.outputs.publish == 'true'` or use a protected
GitHub environment), never on `pull_request`.
