# Lectern

An all-in-one reader — **RSS feeds, EPUBs and PDFs** — for desktop, Android and iOS.
Everything lives on your device. Pair your devices and sync them directly over the same
Wi-Fi whenever you choose: no account, no server.

```
apps/client/      Tauri v2 app
  src/            Svelte 5 + TypeScript UI (feeds, library, readers, settings)
  src-tauri/      Rust core: SQLite store, feed fetching/parsing, library files, P2P sync (iroh)
apps/site/        Landing page (static Vite + Svelte; `mise run dev:site`, deploy apps/site/dist)
crates/proto/     Wire types (records, P2P protocols)
crates/server/    The old sync + accounts server. The app no longer uses it; it's being removed.
deploy/           Server Dockerfile and production compose example (goes with the server)
scripts/          env.sh (toolchain env), android.sh (build/install/dev)
docs/             building.md, ios.md
```

## Features
- **RSS/Atom/JSON Feed** reader: folders, unread/starred, search, website feed auto-discovery,
  OPML import/export, sanitized reader view, keyboard shortcuts (j/k/s/m/o/r).
- **Library drawer**: every PDF and EPUB with covers, progress, "Continue reading", filters/sort.
- **PDF viewer** (pdf.js): lazy continuous scroll, zoom/pinch, outline, jump to page, dark pages.
- **EPUB reader** (epub.js): paginated or scrolled, TOC, fonts/size/spacing, light/sepia/dark.
- **Device-to-device sync** on the same Wi-Fi or LAN: feeds, read/starred state, library
  metadata + covers, reading position, and the book files themselves. Pair by comparing a
  6-digit code (or a QR code), then tap **Sync now** when you want both devices up to date.
  Nothing syncs on its own. Choose per device what syncs, and keep any feed or book on
  one device only. Last-writer-wins per record; works offline.

## Quick start
```sh
mise install && pnpm install
mise run dev            # desktop app (Arch needs: sudo pacman -S webkit2gtk-4.1 libappindicator-gtk3 librsvg)

# Android
scripts/android.sh build && scripts/android.sh install
```
To sync two devices: **Settings → Devices → Pair a device** on one, **Join a device** on the
other, and check that both show the same code. See `docs/building.md` for building.

iOS must be built on a Mac — see `docs/ios.md`.
