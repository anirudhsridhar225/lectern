# Building Lectern

Repository layout:

| Path                                  | What                                                   |
|---------------------------------------|--------------------------------------------------------|
| `apps/client/`                        | Tauri v2 app (Svelte frontend in `apps/client/src`)    |
| `apps/client/src-tauri/`              | Rust core (`lectern` crate, lib `lectern_lib`)         |
| `apps/client/src-tauri/gen/android/`  | Generated Android Studio / Gradle project              |
| `crates/proto/`                       | Wire types devices exchange when they sync             |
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

Publishing a release (the macOS `.dmg` and iOS `.ipa` built in CI): see [releasing.md](releasing.md).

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

**Release signing:** release APKs are unsigned until you add signing. Create a
keystore (`keytool -genkey -v -keystore ~/lectern-release.jks -keyalg RSA -keysize 2048 -validity 10000 -alias lectern`),
write `apps/client/src-tauri/gen/android/keystore.properties` (`storeFile`,
`storePassword`, `keyAlias`, `password`), and add a `signingConfigs.release`
block that reads it to `gen/android/app/build.gradle.kts`, as described in
the Tauri "Android code signing" guide. Do not commit the keystore.

**Logs:** `adb logcat | grep -iE 'lectern|RustStdoutStderr|chromium'`. To
inspect the WebView, open `chrome://inspect` in desktop Chrome (debug builds only).

**Cleartext HTTP:** the manifest allows cleartext only in debug builds
(`usesCleartextTraffic`). Feed fetching and sync run in Rust (reqwest +
rustls), which this policy does not cover. The policy does apply to the WebView, so `http://`
images inside articles will not load in release builds unless the reader
proxies or rewrites them.
