# Building Lectern for iOS

`tauri ios init` / `tauri ios build` need macOS with Xcode, so the iOS project
(`apps/client/src-tauri/gen/apple`) is **not** checked in from the Linux machine. Run
the steps below once on a Mac.

The relevant config already in `apps/client/src-tauri/tauri.conf.json`:

- `identifier`: `app.lectern.reader` (becomes the bundle ID)
- `bundle.iOS.minimumSystemVersion`: `"14.0"`
- iOS icons are already generated in `apps/client/src-tauri/icons/ios/`

## 1. One-time Mac setup

```sh
# Xcode from the App Store, then:
xcode-select --install                      # command line tools
sudo xcode-select -s /Applications/Xcode.app
sudo xcodebuild -license accept
xcodebuild -runFirstLaunch

# Rust + iOS targets
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios

# CocoaPods is not needed for Tauri v2; Node 20+ is.
brew install node
```

## 2. Signing team

Find your Apple Developer Team ID (Xcode > Settings > Accounts, or
developer.apple.com > Membership; a free personal team works for running on
your own device). Add it to `apps/client/src-tauri/tauri.conf.json`:

```json
"bundle": {
  "iOS": {
    "minimumSystemVersion": "14.0",
    "developmentTeam": "ABCDE12345"
  }
}
```

(Alternatively export `APPLE_DEVELOPMENT_TEAM=ABCDE12345` instead of editing
the file.)

## 3. Generate the Xcode project

```sh
cd apps/client
pnpm install
pnpm tauri ios init
```

This creates `apps/client/src-tauri/gen/apple/` (Xcode project + `project.yml`).
Commit it if you want CI builds.

## 4. Run / build

```sh
# Simulator (pick one from `xcrun simctl list devices`)
pnpm tauri ios dev
pnpm tauri ios dev "iPhone 16"

# A physical device connected by USB (must be in Developer Mode).
# The dev server must be reachable from the phone, so Tauri uses your LAN IP:
pnpm tauri ios dev --host

# Release build (.ipa in src-tauri/gen/apple/build/arm64/)
pnpm tauri ios build
pnpm tauri ios build --export-method app-store-connect   # for TestFlight
```

To open the project in Xcode instead: `pnpm tauri ios dev --open`.

## Notes

- **Networking:** feed fetching and sync run in Rust (reqwest + rustls over
  raw sockets), so App Transport Security does not affect them; an `http://`
  sync server works, but prefer `https://` since the token is sent in a header.
  ATS *does* apply to the WKWebView, so `http://` images inside articles may
  not load. If that matters, add `NSAppTransportSecurity` >
  `NSAllowsArbitraryLoadsInWebContent = true` to
  `gen/apple/lectern_iOS/Info.plist`.
- **Files:** EPUB/PDF imports use the dialog plugin's document picker. If you
  want imported books visible in the Files app, add
  `UIFileSharingEnabled` and `LSSupportsOpeningDocumentsInPlace` (both `true`)
  to `Info.plist`.
- **Icon alpha:** the App Store rejects icons with transparency. The source
  icon has rounded transparent corners; if App Store validation complains,
  regenerate with an opaque background:
  `pnpm tauri icon src-tauri/icons/source.png --ios-color '#fbf3e4'`.

## Pairing on the local network

Pairing ("Join a device" → pick a device → compare codes) and LAN sync find
devices with mDNS (`_irohv1._udp`). `src-tauri/Info.ios.plist` adds the local
network and camera usage strings and the Bonjour service, and the Tauri CLI
merges it into the generated `Info.plist`.

**Untested on iOS:** iroh's mDNS uses its own multicast UDP sockets. Since
iOS 14, apps need Apple's `com.apple.developer.networking.multicast`
entitlement for that, and Apple has to approve the request. Without it, Nearby stays empty on
iPhone. The QR code and the pairing key still work, because they carry the
address.

## Sign-in redirect

Signing in returns to the app through the `lectern://auth/callback` deep link
(`plugins.deep-link` in `tauri.conf.json`). `tauri ios init` adds the
`lectern` URL scheme to the generated `Info.plist`; if you created the Xcode
project before that config existed, re-run `pnpm tauri ios init` or add the
scheme under the target's **Info → URL Types**.
