# Releasing Lectern

Releases are built and published by [`.github/workflows/release.yml`](../.github/workflows/release.yml)
when a `vX.Y.Z` tag is pushed. It publishes a GitHub Release with:

- `Lectern_<version>_universal.dmg`: macOS app (Apple Silicon + Intel), ad-hoc signed, not notarized
- `Lectern_<version>_iOS_unsigned.ipa`: unsigned iOS app for sideloading with AltStore or Sideloadly
- `Lectern_<version>_amd64.deb`, `Lectern-<version>-1.x86_64.rpm`, `Lectern_<version>_amd64.AppImage`:
  Linux x86_64, built on Ubuntu 22.04 so they run on glibc 2.35 and later
- `Lectern_<version>_android.apk`: Android app (arm64 + armv7 in one file), signed with the release key
- `SHA256SUMS.txt`: checksums of all of them

and `docs/releases/<version>.md` as the release text.

## Branch model

Each minor release line has a branch `release/X.Y.0`, created from `main` and then
protected like `main`; nothing is pushed to it directly afterwards. Changes reach it only
by pull request (fixes land on `main` first where possible and are cherry-picked into
the release branch by PR). Tags are created on the release branch: `vX.Y.0` first, then
patch releases `vX.Y.1`, `vX.Y.2`, … from the same branch. The workflow refuses a tag
whose commit isn't on some `release/*` branch.

Expected protection (repository rulesets):

- **Branches `refs/heads/release/*`:** restrict deletion, block force pushes, require a
  pull request, and require the status checks `lint`, `test`, `p2p`, `browser`,
  `secrets`, `workflows` and `deps-policy`. Restricting deletion also stops the
  repository's "automatically delete head branches" setting from deleting the release
  branch after a merge-back PR into `main`.
- **Tags `refs/tags/v*`:** block updates and deletion, so a published release's tag can't
  be moved. (Creation stays allowed for maintainers.)

## Where the version lives

| File | Field | Checked by preflight |
|------|-------|----------------------|
| `apps/client/src-tauri/tauri.conf.json` | `version` (the source of truth; the tag must be `v` + this) | yes |
| `apps/client/src-tauri/Cargo.toml` | `[package] version` | yes |
| `apps/client/package.json` | `version` | yes |
| `apps/client/src-tauri/gen/apple/project.yml` | `CFBundleShortVersionString` | yes |
| `Cargo.lock` | the `lectern` package entry | no, but the builds use `--locked`, so a stale lock fails them |
| `apps/client/src-tauri/gen/apple/project.yml` | `CFBundleVersion` | no; keep it equal |
| `apps/client/src-tauri/gen/apple/lectern_iOS/Info.plist` | `CFBundleShortVersionString`, `CFBundleVersion` | no; `tauri ios build` rewrites these from `tauri.conf.json`, so this only keeps the checked-in file tidy |

The iOS job also checks the version inside the built `.ipa`, and the macOS job the one
inside the `.dmg`.

## Steps

1. **Create and push the release branch** (first release of a minor line only), then
   apply the protection above if the ruleset doesn't already cover it:

   ```sh
   git fetch origin
   git switch -c release/X.Y.0 origin/main
   git push -u origin release/X.Y.0
   ```

   For a patch release, skip this; the branch already exists.
2. **Bump the version and write the notes** on a topic branch from the release branch,
   and open a PR into `release/X.Y.0`:
   - every file in the table above (run `cargo check -p lectern` after editing
     `Cargo.toml` so `Cargo.lock` follows);
   - `docs/releases/X.Y.Z.md`: what's new, how to install each build, known limitations.
     Copy the previous release's file as a starting point. It becomes the release body
     (Markdown, no top-level title; the release is titled "Lectern X.Y.Z"). Keep it to
     short bullet points, one or two lines each, not paragraphs; link to the docs or an
     earlier release for detail.
3. **Dry run** on the release branch once the PR is merged. It builds as a release would,
   checks the files and prints the checksums in the job summary, but publishes nothing:

   ```sh
   gh workflow run release.yml --ref release/X.Y.0               # every platform
   # or just one (instead of the line above, not as well): -f targets=macos | ios | linux | android
   # gh workflow run release.yml --ref release/X.Y.0 -f targets=linux
   sleep 5   # the new run takes a few seconds to appear
   gh run list --workflow release.yml --event workflow_dispatch --branch release/X.Y.0 --limit 1
   gh run watch <run-id>
   ```

   Check that the run `gh run list` shows is the one you just started (its time) before
   watching it. The builds are kept as workflow artifacts for 5 days; fetch them with
   `gh run download <run-id>` and try them before tagging. A dry run never signs the
   Android `.apk` (it comes out as `Lectern_<version>_android_unsigned.apk`, which Android
   won't install; sign it locally with `apksigner` to try it). The `targets` input only
   exists for dry runs; a tag always builds everything.
4. **Tag and push** from the release branch:

   ```sh
   git switch release/X.Y.0 && git pull --ff-only
   git tag -a vX.Y.Z -m "Lectern X.Y.Z"
   git push origin vX.Y.Z
   ```

   The workflow checks that the tag is exactly `v` + the version in `tauri.conf.json` and
   that the commit is on a `release/*` branch, builds every platform, signs the `.apk`
   and creates the release. If a job fails after the release was created, re-run the workflow: it
   replaces the release's files and completes the release (not a draft, with the title
   and notes from the tagged commit) instead of failing.
5. **Merge back:** open a PR from the release branch into `main` if it has changes `main`
   doesn't (the version bump, the notes, cherry-picks).

## What the workflow runs

| Job | Runner | On |
|-----|--------|----|
| `preflight`: versions agree, notes exist, tag matches and is on `release/*`; decides what to build | `ubuntu-latest` | tag, dispatch, PRs that change `release.yml` |
| `macos`: `tauri build --target universal-apple-darwin --bundles dmg`, checks the signature and both architectures | `xcode-27` (Xcode 27.2) | tag, dispatch (`targets=all` or `macos`) |
| `ios`: `tauri ios build --no-sign`, checks the `.ipa` layout, version and arm64 binary | `xcode-27` (Xcode 27.2) | tag, dispatch (`targets=all` or `ios`) |
| `linux`: `tauri build --bundles deb,rpm,appimage`, checks versions and the glibc it needs, installs the `.deb` and starts it and the AppImage on a virtual display | `ubuntu-22.04` | tag, dispatch (`targets=all` or `linux`) |
| `android`: `tauri android build --apk` for arm64 + armv7, checks the id, version, ABIs and alignment; no secrets, leaves the `.apk` unsigned | `ubuntu-latest` | tag, dispatch (`targets=all` or `android`) |
| `android-sign`: signs that `.apk` with `apksigner` and checks the certificate; the only job that sees the signing key (environment `release`) | `ubuntu-latest` | tag |
| `checksums`: `SHA256SUMS.txt` of whatever was built, and the job summary | `ubuntu-latest` | tag, dispatch |
| `publish`: `gh release create`, or upload + edit on a re-run (the only job with write access; needs every build) | `ubuntu-latest` | tag |

**Cost:** the repository is private, so macOS runner minutes count 10x against the
Actions quota. A release (or a full dry run) builds from cold: the first dry run took about
10 minutes for the macOS job and 4 for the iOS job, so roughly 140 quota minutes. The
Linux and Android jobs run on Linux runners at the normal rate. Use `-f targets=…` when
you only need to check one platform, and don't dispatch it casually. On pull requests that change the workflow only
`preflight` runs.

There are no build caches in this workflow on purpose: release files should come from
clean, reproducible builds, and restoring a cache another run wrote is a cache-poisoning
risk in a workflow that publishes.

`xcode-27` is GitHub's macOS 27 image with Xcode 27 (a public preview at the time of
writing). If it is retired or misbehaves, `macos-26` with
`DEVELOPER_DIR=/Applications/Xcode_26.6.app/Contents/Developer` is the fallback; update
`runs-on` and `DEVELOPER_DIR` in both macOS jobs, and `.github/actionlint.yaml`.

## Android signing key

The `.apk` is signed with the release key (`lectern-release.jks`, alias `my-key-alias`). Android
only installs an update over a copy signed with the same key, so the key can never be
replaced: keep the keystore and its passwords backed up outside this repository, and
never commit them.

CI gets the key from the GitHub **environment** `release`, whose deployment rule allows
only `v*` tags, so a branch or pull request can't reach it even by editing the workflow.
Its secrets:

| Secret | Value |
|--------|-------|
| `ANDROID_KEYSTORE_BASE64` | `base64 -w0 lectern-release.jks` |
| `ANDROID_KEYSTORE_PASSWORD` | the keystore password |
| `ANDROID_KEY_ALIAS` | `my-key-alias` |
| `ANDROID_KEY_PASSWORD` | the key password |

`android-sign` refuses to continue if a secret is missing or if the signed `.apk` doesn't
carry the certificate in `ANDROID_CERT_SHA256` (the release certificate's SHA-256, set in
the workflow). Only that job has the secrets: the `android` job, which runs the build and
its dependencies, produces an unsigned `.apk` and never sees the key.

To sign a local build with the same key, see "Release signing" in [building.md](building.md).

## Adding signing and notarization later

Nothing here needs Apple credentials today. The Apple secrets belong in the same `release` environment as the Android key. When there is a paid Apple Developer account:

**Where the secrets go.** Put them in a protected GitHub **environment** (for example
`release`) whose deployment rules allow only `v*` tags, not in repository secrets, and add
`environment: release` to the jobs that sign. A pull request from a branch of this
repository that edits `release.yml` runs the *edited* workflow, so an `if:` guard in the
file can be removed by the same PR; the environment's tag rule is enforced by GitHub
outside the file and keeps the secrets out of such runs. Dry runs from a branch then
can't sign; that's intended.

**macOS (Developer ID + notarization).** Uncomment the env block in the `macos` job.
`tauri build` reads `APPLE_CERTIFICATE` (base64 `.p12` of a "Developer ID Application"
certificate), `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, and for
notarization either `APPLE_ID` + `APPLE_PASSWORD` (an app-specific password) +
`APPLE_TEAM_ID`, or an App Store Connect API key (`APPLE_API_KEY`, `APPLE_API_ISSUER`,
`APPLE_API_KEY_PATH`). These override the ad-hoc `signingIdentity` in `tauri.conf.json`.
Then change the `Signature=adhoc` check in the verify step to `codesign --verify` plus
`spctl -a -vv`, and drop the Gatekeeper steps from the release notes.

**iOS (TestFlight / App Store).** Set `APPLE_DEVELOPMENT_TEAM` and an App Store Connect API
key (`APPLE_API_KEY`, `APPLE_API_ISSUER`, `APPLE_API_KEY_PATH` pointing at the `.p8`
written from a secret) in the `ios` job, remove `--no-sign`, and pass
`--export-method app-store-connect` (or `release-testing`). Uploading to App Store
Connect would be a separate step (`xcrun altool` or Transporter). The `.ipa` then isn't
meant for sideloading, so rename it and update the notes.
