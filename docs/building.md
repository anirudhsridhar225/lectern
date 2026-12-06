# Building Lectern

Repository layout:

| Path                                  | What                                                   |
|---------------------------------------|--------------------------------------------------------|
| `apps/client/`                        | Tauri v2 app (Svelte frontend in `apps/client/src`)    |
| `apps/client/src-tauri/`              | Rust core (`lectern` crate, lib `lectern_lib`)         |
| `apps/client/src-tauri/gen/android/`  | Generated Android Studio / Gradle project              |
| `crates/server/`                      | Multi-user sync + auth server (`lectern-server`)       |
| `crates/proto/`                       | Wire types shared by app and server                    |
| `deploy/`                             | Server Dockerfile and production compose example       |
| `scripts/`                            | `env.sh` (toolchain env), `android.sh` (build helper)  |

## Prerequisites

- Rust (stable) through rustup
- Node.js 22.18+ and pnpm (`pnpm install` at the repo root; `mise install` provides pnpm)
- **Desktop (Linux):** WebKitGTK and related libraries. On Arch:

  ```sh
  sudo pacman -S --needed webkit2gtk-4.1 libappindicator-gtk3 librsvg base-devel curl wget file openssl
  ```

  Debian/Ubuntu: `libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev build-essential`.
  Without these, `cargo check -p lectern` on the host fails in the build
  scripts of `webkit2gtk-sys` / `javascriptcore-rs-sys`. That is expected on a
  machine without them; the Android target still builds.
- **Desktop (macOS):** the Xcode Command Line Tools (`xcode-select --install`) are enough;
  full Xcode is only needed for iOS. If Xcode is installed but its license was never
  accepted, every compiler call fails with "You have not agreed to the Xcode license
  agreements". Either accept it (`sudo xcodebuild -license accept`) or build with
  `DEVELOPER_DIR=/Library/Developer/CommandLineTools`.
- **Android:** JDK 17, Android SDK (platform-tools, `platforms;android-37.0`,
  `build-tools;37.0.0`), NDK `27.2.12479018`, and the Rust targets:

  ```sh
  rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android
  sdkmanager "platform-tools" "platforms;android-37.0" "build-tools;37.0.0" "ndk;27.2.12479018"
  ```

  The generated Gradle project uses `compileSdk = targetSdk = 37` and
  `minSdk = 24` (Android 7.0). `minSdk` comes from `bundle.android.minSdkVersion`
  in `tauri.conf.json`.
- **iOS:** see [ios.md](ios.md). It needs a Mac.

Publishing a release (macOS, iOS, Linux and Android builds made in CI): see [releasing.md](releasing.md).

### Environment

On this machine everything is installed user-local. Source the env file in
every shell you build from:

```sh
source scripts/env.sh   # JAVA_HOME, ANDROID_HOME, NDK_HOME, PATH (cargo, adb, sdkmanager)
```

It finds the JDK under `~/.local/jdk/jdk-17*`, the SDK under `~/Android/Sdk`,
and the newest NDK under `$ANDROID_HOME/ndk/`. Variables you have already
exported are kept.

## Desktop

```sh
cd apps/client
pnpm install
pnpm tauri dev       # Vite dev server on :1420 plus the native window, with hot reload
pnpm tauri build     # release bundles in target/release/bundle/ (deb, rpm, AppImage)
```

### macOS

```sh
cd apps/client
pnpm tauri build --bundles app,dmg
#   -> target/release/bundle/macos/Lectern.app
#   -> target/release/bundle/dmg/Lectern_<version>_aarch64.dmg
open ../../target/release/bundle/macos/Lectern.app
```

This builds for the Mac you are on (Apple Silicon: `aarch64`). For a universal app run
`rustup target add x86_64-apple-darwin` once and pass `--target universal-apple-darwin`;
the bundles then land in `target/universal-apple-darwin/release/bundle/`.

**Signing:** `bundle.macOS.signingIdentity` is `"-"` (ad-hoc), so the app runs on the Mac
that built it without an Apple Developer account. A copy sent to another Mac is
quarantined by Gatekeeper: the recipient has to right-click → Open, or run
`xattr -dr com.apple.quarantine Lectern.app`. To distribute it properly, set
`APPLE_SIGNING_IDENTITY` to a Developer ID Application certificate and the notarization
variables (`APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID`); they override the config.

**Keychain:** the device's sync key lives in the login keychain. An ad-hoc signature
changes with every build, so after a rebuild macOS asks once for permission to read the
existing item.

**Local network:** `src-tauri/Info.plist` is merged into the app's `Info.plist` and adds
the local-network usage string and the Bonjour service. macOS asks on first pairing or
sync; if it was denied, re-enable it in System Settings → Privacy & Security → Local Network.

The Cargo workspace root is the repository root, so build output goes to
`./target`, not to `apps/client/src-tauri/target`.

## Android

The project in `apps/client/src-tauri/gen/android` comes from `pnpm tauri android init`.
Regenerate it only if you have to: `rm -rf apps/client/src-tauri/gen/android && pnpm tauri android init`.
Rerunning init drops any manual edits.

```sh
source scripts/env.sh
cd apps/client

# Debug APK for 64-bit ARM phones
pnpm tauri android build --debug --apk --target aarch64
#   -> apps/client/src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk

# Install on a phone with USB debugging enabled
adb devices
adb install -r src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk

# Live-reload development on a device or emulator
pnpm tauri android dev            # add --open to open Android Studio instead

# Release APK / AAB (all ABIs unless you pass --target)
pnpm tauri android build --apk --target aarch64
pnpm tauri android build --aab
```

`scripts/android.sh build|install|dev|release` wraps the same commands.

**Release signing:** `gen/android/app/build.gradle.kts` signs release builds with the key
named in `apps/client/src-tauri/gen/android/keystore.properties`. That file is gitignored;
without it a release build still works and its APK is left unsigned
(`app-<abi>-release-unsigned.apk`), which Android refuses to install. To sign with the
release key (`lectern-release.jks`, alias `my-key-alias`; see "Android signing key" in
[releasing.md](releasing.md)), point this file at it:

```properties
# apps/client/src-tauri/gen/android/keystore.properties
storeFile=/absolute/path/to/lectern-release.jks
storePassword=<keystore password>
keyAlias=my-key-alias
password=<key password>
```

`storeFile` must be an absolute path (`~` is not expanded). Signed APKs are named
`app-<abi>-release.apk`. Never commit the keystore or the passwords, and keep a backup:
updates only install over a copy signed with the same key.

**Logs:** `adb logcat | grep -iE 'lectern|RustStdoutStderr|chromium'`. To
inspect the WebView, open `chrome://inspect` in desktop Chrome (debug builds only).

**Cleartext HTTP:** the manifest allows cleartext only in debug builds
(`usesCleartextTraffic`). Feed fetching and sync run in Rust (reqwest +
rustls), which this policy does not cover. The policy does apply to the WebView, so `http://`
images inside articles will not load in release builds unless the reader
proxies or rewrites them.

## Server (being removed)

The app no longer has accounts or talks to a server: devices sync with each
other directly (see `docs/plans/p2p-local-first.md`). `crates/server` stays
until its own removal PR; until then the notes below still describe it.

`crates/server` (`lectern-server`) is one binary: accounts and sign-in, the
OAuth endpoints older app builds signed in through, record sync, and book-file
storage. It needs Postgres and a data directory for book files.

It is a separate Cargo workspace with its own `Cargo.lock`. Its sqlx dependency
pins a `libsqlite3-sys` range that can't share a lockfile with the app's rusqlite.
Build it with `--manifest-path crates/server/Cargo.toml`, or use
`scripts/cargo-all.sh <cmd>` to run a cargo command in both workspaces.

### How sign-in worked (older app builds)

The app was an OAuth 2.0 public client (authorization code + PKCE, RFC 8252).
**Settings → Account & sync → Sign in** opens `{server}/oauth/authorize` in the
system browser. The server's own pages handle email + password, passkeys,
Google and Apple, then redirect back to the app with a one-time code:

- desktop: `http://127.0.0.1:{random port}/callback` (a listener the app opens for the sign-in)
- Android / iOS: `lectern://auth/callback` (deep link)

The app trades the code for a 15-minute access token and a refresh token that
rotates on every use. Each signed-in device is a session the user can sign out
from **Settings → Devices** or that a password reset revokes. Sign-in happens
in the browser rather than in the app because Google and Apple refuse
embedded webviews and passkeys are bound to the server's domain.

### Local development

```sh
cp .env.example .env     # mise loads it
mise run db:up           # Postgres on :5432, Mailpit on http://localhost:8025
mise run dev:server      # http://localhost:8787
mise run dev             # desktop app; set the server URL to http://localhost:8787
```

Emails (verification, password reset) show up in Mailpit. Without
`LECTERN_SMTP_URL` the server prints them to its log instead.

`mise run test` runs the Rust tests, including the server's integration tests,
which create a throwaway database per test from `DATABASE_URL`.

To sign in from an Android device or emulator, the server URL has to be
reachable from it (e.g. `http://10.0.2.2:8787` in the emulator, and set
`LECTERN_PUBLIC_URL` to the same value).

### Configuration

| Env var                         | Default         | Meaning |
|---------------------------------|-----------------|---------|
| `DATABASE_URL`                  | (required)      | `postgres://user:pass@host/db`; migrations run on startup |
| `LECTERN_PUBLIC_URL`            | (required)      | Public base URL, e.g. `https://lectern.example.com`. Used in email links, OAuth redirect URIs and as the passkey domain |
| `LECTERN_SECRET`                | (required)      | 32+ random characters (`openssl rand -hex 32`). Signs access tokens and encrypts browser cookies. Changing it signs every device out |
| `LECTERN_DATA`                  | `./sync-data`   | Data dir; book files go in `blobs/` |
| `LECTERN_ADDR`                  | `0.0.0.0:8787`  | Listen address |
| `LECTERN_ALLOW_SIGNUPS`         | `true`          | `false` closes registration (existing users can still sign in) |
| `LECTERN_BEHIND_PROXY`          | `false`         | Trust `X-Forwarded-For` for rate limiting. Set it only behind a reverse proxy |
| `LECTERN_SMTP_URL`, `LECTERN_SMTP_FROM` | (unset) | e.g. `smtps://user:pass@smtp.example.com` and `Lectern <no-reply@example.com>`. Required in production: email + password accounts need verification and reset emails |
| `LECTERN_GOOGLE_CLIENT_ID`, `LECTERN_GOOGLE_CLIENT_SECRET` | (unset) | Enables "Continue with Google" |
| `LECTERN_APPLE_SERVICES_ID`, `LECTERN_APPLE_TEAM_ID`, `LECTERN_APPLE_KEY_ID`, `LECTERN_APPLE_PRIVATE_KEY` (or `_FILE`) | (unset) | Enables "Continue with Apple" |

### Google sign-in

1. Google Cloud console → APIs & Services → Credentials → **Create OAuth client ID** → type **Web application**.
2. Authorized redirect URI: `{LECTERN_PUBLIC_URL}/auth/google/callback`.
3. Put the client ID and secret in `LECTERN_GOOGLE_CLIENT_ID` / `_SECRET`.
4. Configure the OAuth consent screen (scopes: `openid`, `email`, `profile`).

### Apple sign-in

Needs a paid Apple Developer account.

1. Certificates, Identifiers & Profiles → Identifiers → **Services IDs** → create one
   (e.g. `com.example.lectern.web`); that is `LECTERN_APPLE_SERVICES_ID`.
2. Enable **Sign in with Apple** on it. Domain: your server's host. Return URL:
   `{LECTERN_PUBLIC_URL}/auth/apple/callback`.
3. Keys → create a key with **Sign in with Apple**, download the `.p8` file.
   Its Key ID is `LECTERN_APPLE_KEY_ID`; your Team ID is `LECTERN_APPLE_TEAM_ID`;
   point `LECTERN_APPLE_PRIVATE_KEY_FILE` at the `.p8`.

Apple only returns the user's name and email on the very first sign-in.

### Passkeys

Nothing to configure: the passkey domain is the host of `LECTERN_PUBLIC_URL`.
Users add passkeys from their account page (**Settings → Manage account**).
Browsers require HTTPS for passkeys (plain `http://localhost` is allowed for development).

### Accounts and data

- Each user's records and book files are private to them. Files are stored once
  on disk by SHA-256; a user can only download a file they uploaded.
- Signing in with Google or Apple links to an existing account when both sides
  have a verified email address; otherwise it creates a new account.
- Users delete their account (and its data and orphaned book files) from the
  account page.
- Signing in on a device that last synced a *different* account asks before
  removing that account's local data.

### Production with Docker

```sh
cp deploy/.env.prod.example deploy/.env.prod   # fill it in
docker compose -f deploy/compose.prod.yaml --env-file deploy/.env.prod up -d
```

This runs the server and Postgres, with the server on `127.0.0.1:8787`. Put a
TLS reverse proxy in front, for example Caddy:

```
lectern.example.com {
    reverse_proxy 127.0.0.1:8787
}
```

Back up the Postgres volume and the `blobs` volume together.

### Without Docker

```sh
cargo build --release --locked --manifest-path crates/server/Cargo.toml
DATABASE_URL=… LECTERN_PUBLIC_URL=… LECTERN_SECRET=… ./crates/server/target/release/lectern-server
```

A systemd unit only needs `ExecStart=/usr/local/bin/lectern-server`, an
`EnvironmentFile=` with the variables above, and `Restart=on-failure`.
