# Building Lectern for iOS

`tauri ios init` / `tauri ios build` need macOS with Xcode. The generated Xcode project
is checked in at `apps/client/src-tauri/gen/apple` (like the Android one), so on a Mac
that is already set up you can skip to step 2.

The relevant config already in `apps/client/src-tauri/tauri.conf.json`:

- `identifier`: `app.lectern.reader` (becomes the bundle ID)
- `bundle.iOS.minimumSystemVersion`: `"15.0"` (Xcode 27 no longer builds for anything older)
- `bundle.iOS.frameworks`: `["SystemConfiguration"]`. iroh's network-interface code needs
  it; without it the link step fails with undefined `_SCDynamicStore…` / `_SCNetwork…` symbols
- iOS icons are already generated in `apps/client/src-tauri/icons/ios/`

## 1. One-time Mac setup

```sh
# Xcode from the App Store, then:
xcode-select --install                      # command line tools
sudo xcode-select -s /Applications/Xcode.app
sudo xcodebuild -license accept
xcodebuild -runFirstLaunch

# The simulator runtime matching Xcode's SDK (several GB). Without it every build,
# including device builds, stops with "Xcode Simulator SDK … is not installed".
xcodebuild -downloadPlatform iOS

# Rust + iOS targets
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios

# Node 22.18+, and the tools the Tauri CLI shells out to
brew install node xcodegen libimobiledevice cocoapods
```

## 2. Signing team

Find your Apple Developer Team ID (Xcode > Settings > Accounts, or
developer.apple.com > Membership; a free personal team works for running on
your own device). Add it to `apps/client/src-tauri/tauri.conf.json`:

```json
"bundle": {
  "iOS": {
    "minimumSystemVersion": "15.0",
    "frameworks": ["SystemConfiguration"],
    "developmentTeam": "ABCDE12345"
  }
}
```

(Alternatively export `APPLE_DEVELOPMENT_TEAM=ABCDE12345` instead of editing
the file.)

Simulator builds need no team and no Apple account.

## 3. The Xcode project

`apps/client/src-tauri/gen/apple/` (Xcode project + `project.yml`) is checked in.
`pnpm tauri ios init` does **not** overwrite an existing project, so after changing
`bundle.iOS` in `tauri.conf.json` (minimum version, frameworks, team) regenerate it:

```sh
cd apps/client
pnpm install
rm -rf src-tauri/gen/apple && pnpm tauri ios init
```

## 4. Run / build

```sh
# Simulator build, no signing (.app in src-tauri/gen/apple/build/arm64-sim/)
pnpm tauri ios build --debug --target aarch64-sim
xcrun simctl boot "iPhone 17"
xcrun simctl install booted src-tauri/gen/apple/build/arm64-sim/Lectern.app
xcrun simctl launch booted app.lectern.reader

# Simulator with hot reload (pick one from `xcrun simctl list devices`)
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

- **`libc` is pinned to 0.2.189 for iOS** (`src-tauri/Cargo.toml`). netdev 0.46, which
  iroh pulls in through netwatch 0.19, uses `libc::in6_ifreq` on every Apple target, and
  libc 0.2.190+ only defines it on macOS. Remove the pin when iroh moves to a netwatch
  that uses netdev 0.47.

- **Networking:** feed fetching and sync run in Rust (reqwest, and iroh for
  sync, over raw sockets), so App Transport Security does not affect them.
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
