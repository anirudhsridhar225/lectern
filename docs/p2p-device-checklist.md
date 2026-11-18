# P2P on real devices: checklist

What the automated tests can't cover: a real phone, a real Wi-Fi network and the camera.
Run this before merging `p2p` into `main`. You need the desktop app and an Android phone on
the **same Wi-Fi** (not a guest network: those usually block devices from reaching each other).

## Build and install

```sh
source scripts/env.sh
mise run dev                                   # desktop app
cd apps/client && pnpm tauri android build --debug --apk --target aarch64
adb install -r src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
```

Start from a fresh phone install (or **Settings → Apps → Lectern → Clear storage**).

## 1. Pair by comparing codes
- [ ] Desktop: import a PDF or EPUB, read a few pages.
- [ ] Desktop: **Settings → Devices → Pair a device**.
- [ ] Phone: **Settings → Devices → Join a device**. The desktop shows up under Nearby within a few seconds.
- [ ] Tap it. Both screens show the **same 6-digit code**.
- [ ] Tap **Codes match** on both. Both say "Paired with …".
- [ ] Phone library: the book is there with the desktop's reading position, and opens without a download wait.

If Nearby stays empty: check both are on the same network, and try step 2 instead.
Some routers block multicast (mDNS), which only affects Nearby.

## 2. Pair by QR code (camera)
- [ ] Remove the paired device on both sides (**Remove**), then **Pair a device** on the desktop.
- [ ] Phone: **Join a device → Use a QR code or pairing key instead → Scan the QR code**. Allow the camera.
- [ ] It pairs straight after scanning.
- [ ] Deny the camera once: the error says you can paste the key instead.

## 3. Nothing syncs until you ask
- [ ] Desktop: read further. Phone: add a feed.
- [ ] Wait a minute. Neither device changes.
- [ ] Phone: **Sync now**. The phone shows the desktop's new position, **and** the desktop shows the new feed (one tap updates both).
- [ ] Desktop: import a second book, then **Sync now** on the desktop. The phone gets the book and its file.

## 4. Out of reach
- [ ] Quit Lectern on the desktop, then **Sync now** on the phone: it says the device was out of reach, and the row shows why.
- [ ] Phone: **Settings → What syncs → Book files: When opened**. Import a new book on the desktop, **Sync now** on the phone, then quit the desktop app and open that book on the phone: the error says the file is on another device and to try again on the same Wi-Fi.

## 5. Identity survives restarts
- [ ] Force-stop the phone app and reopen it. It's still paired, and **Sync now** works.
- [ ] Reboot the phone. Same.

## 6. Upgrading from a build with accounts (optional)
- [ ] On a phone that was signed in to a sync server, install this build. Settings has no Sync server section, and the app doesn't ask to sign in.
