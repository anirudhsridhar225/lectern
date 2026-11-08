# Building Lectern

Repository layout:

| Path              | What                                                  |
|-------------------|-------------------------------------------------------|
| `app/`            | Tauri v2 app (Svelte frontend in `app/src`)           |
| `app/src-tauri/`  | Rust core (`lectern` crate, lib `lectern_lib`)        |
| `app/src-tauri/gen/android/` | Generated Android Studio / Gradle project  |
| `sync-server/`    | Self-hostable sync server (`lectern-sync-server`)     |
| `proto/`          | Wire types shared by app and server                   |
| `scripts/`        | `env.sh` (toolchain env), `android.sh` (build helper) |

## Prerequisites

- Rust (stable) through rustup
- Node.js 20+ and npm (`cd app && npm install`)
- **Desktop (Linux):** WebKitGTK and related libraries. On Arch:

  ```sh
  sudo pacman -S --needed webkit2gtk-4.1 libappindicator-gtk3 librsvg base-devel curl wget file openssl
  ```

  Debian/Ubuntu: `libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev build-essential`.
  Without these, `cargo check -p lectern` on the host fails in the build
  scripts of `webkit2gtk-sys` / `javascriptcore-rs-sys`. That is expected on a
  machine without them; the Android target still builds.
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
cd app
npm install
npm run tauri dev       # Vite dev server on :1420 plus the native window, with hot reload
npm run tauri build     # release bundles in target/release/bundle/ (deb, rpm, AppImage)
```

The Cargo workspace root is the repository root, so build output goes to
`./target`, not to `app/src-tauri/target`.

## Android

The project in `app/src-tauri/gen/android` comes from `npx tauri android init`.
Regenerate it only if you have to: `rm -rf app/src-tauri/gen/android && npx tauri android init`.
Rerunning init drops any manual edits.

```sh
source scripts/env.sh
cd app

# Debug APK for 64-bit ARM phones
npx tauri android build --debug --apk --target aarch64
#   -> app/src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk

# Install on a phone with USB debugging enabled
adb devices
adb install -r src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk

# Live-reload development on a device or emulator
npx tauri android dev            # add --open to open Android Studio instead

# Release APK / AAB (all ABIs unless you pass --target)
npx tauri android build --apk --target aarch64
npx tauri android build --aab
```

`scripts/android.sh build|install|dev|release` wraps the same commands.

**Release signing:** release APKs are unsigned until you add signing. Create a
keystore (`keytool -genkey -v -keystore ~/lectern-release.jks -keyalg RSA -keysize 2048 -validity 10000 -alias lectern`),
write `app/src-tauri/gen/android/keystore.properties` (`storeFile`,
`storePassword`, `keyAlias`, `password`), and add a `signingConfigs.release`
block that reads it to `gen/android/app/build.gradle.kts`, as described in
the Tauri "Android code signing" guide. Do not commit the keystore.

**Logs:** `adb logcat | grep -iE 'lectern|RustStdoutStderr|chromium'`. To
inspect the WebView, open `chrome://inspect` in desktop Chrome (debug builds only).

**Cleartext HTTP:** the manifest allows cleartext only in debug builds
(`usesCleartextTraffic`). Feed fetching and sync run in Rust (reqwest +
rustls), which this policy does not cover, so an `http://` sync server still
works in release builds. The policy does apply to the WebView, so `http://`
images inside articles will not load in release builds unless the reader
proxies or rewrites them.

## Sync server

The server is a single binary. It keeps a SQLite database and a
content-addressed blob store in one data directory.

| Env var         | Default         | Meaning                                         |
|-----------------|-----------------|-------------------------------------------------|
| `LECTERN_TOKEN` | (required)      | Shared secret, at least 16 chars; apps send it as `Authorization: Bearer …` |
| `LECTERN_DATA`  | `./sync-data`   | Data dir (`lectern.db`, `blobs/`)               |
| `LECTERN_ADDR`  | `0.0.0.0:8787`  | Listen address                                  |
| `RUST_LOG`      | `info,tower_http=info` | Log filter                               |

API: `GET /health`, `POST /sync` (JSON `{since, changes:[Record]}` returns
`{cursor, changes}`, last-writer-wins on `(updated_at, device_id)`), and
`PUT/GET/HEAD /blobs/{sha256-hex}`. PUT bodies must hash to the path.

### Run it directly

```sh
cargo build --release -p lectern-sync-server
LECTERN_TOKEN="$(openssl rand -hex 24)" LECTERN_DATA=/var/lib/lectern \
  ./target/release/lectern-sync-server
curl http://localhost:8787/health   # -> ok
```

### systemd

`/etc/systemd/system/lectern-sync.service`:

```ini
[Unit]
Description=Lectern sync server
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=/usr/local/bin/lectern-sync-server
Environment=LECTERN_DATA=/var/lib/lectern
Environment=LECTERN_ADDR=127.0.0.1:8787
# Holds LECTERN_TOKEN=...  (chmod 600)
EnvironmentFile=/etc/lectern-sync.env
DynamicUser=yes
StateDirectory=lectern
Restart=on-failure
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes

[Install]
WantedBy=multi-user.target
```

```sh
sudo install -m755 target/release/lectern-sync-server /usr/local/bin/
echo "LECTERN_TOKEN=$(openssl rand -hex 24)" | sudo tee /etc/lectern-sync.env >/dev/null
sudo chmod 600 /etc/lectern-sync.env
sudo systemctl daemon-reload && sudo systemctl enable --now lectern-sync
```

For a user-level service without root, put the unit in
`~/.config/systemd/user/`, drop `DynamicUser`/`StateDirectory`, set
`LECTERN_DATA=%h/.local/share/lectern-sync`, then run
`systemctl --user enable --now lectern-sync` and `loginctl enable-linger $USER`.

### Docker

```sh
# from the repository root
docker build -f sync-server/Dockerfile -t lectern-sync .
docker run -d --name lectern-sync --restart unless-stopped \
  -p 8787:8787 -e LECTERN_TOKEN="$(openssl rand -hex 24)" \
  -v lectern-data:/data lectern-sync
```

`sync-server/Dockerfile.dockerignore` keeps the build context down to `Cargo.*`, `proto/` and `sync-server/`.

### TLS / exposure

The server speaks plain HTTP. The token travels in a header, so put it
behind HTTPS before exposing it beyond your LAN. Options: Caddy
(`lectern.example.com { reverse_proxy 127.0.0.1:8787 }`), or Tailscale
(`tailscale serve --bg 8787` gives you `https://<host>.<tailnet>.ts.net`).
Uploads of books can be large: the server accepts bodies up to 1 GiB, so
raise any proxy limits to match (nginx: `client_max_body_size 1g;`).

### Pointing the app at it

In the app's sync settings, enter:

- **Server URL:** e.g. `https://lectern.example.com` or `http://192.168.1.10:8787` (no trailing slash needed)
- **Token:** the same value as `LECTERN_TOKEN`

The app stores both in its local database (`set_sync_config`) and syncs
feeds, read/star state, library metadata, reading progress and book files.
Changing the server URL resets the local sync cursor, so the next sync is a
full one.
