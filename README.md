# Lectern

An all-in-one reader — **RSS feeds, EPUBs and PDFs** — for desktop, Android and iOS,
synced across devices through a tiny self-hosted server.

```
app/            Tauri v2 app
  src/          Svelte 5 + TypeScript UI (feeds, library, readers, settings)
  src-tauri/    Rust core: SQLite store, feed fetching/parsing, library files, sync client
sync-server/    Self-hostable sync server (axum + SQLite + content-addressed blob store)
proto/          Wire types shared by app and server
scripts/        env.sh (toolchain env), android.sh (build/install/dev)
docs/           building.md, ios.md
```

## Features
- **RSS/Atom/JSON Feed** reader: folders, unread/starred, search, website feed auto-discovery,
  OPML import/export, sanitized reader view, keyboard shortcuts (j/k/s/m/o/r).
- **Library drawer**: every PDF and EPUB with covers, progress, "Continue reading", filters/sort.
- **PDF viewer** (pdf.js): lazy continuous scroll, zoom/pinch, outline, jump to page, dark pages.
- **EPUB reader** (epub.js): paginated or scrolled, TOC, fonts/size/spacing, light/sepia/dark.
- **Sync**: feeds, read/starred state, library metadata + covers, reading position, and the
  book files themselves. Last-writer-wins per record; works offline and catches up later.

## Quick start
```sh
# sync server (anywhere reachable by your phones — see docs/building.md for systemd/Docker/TLS)
LECTERN_TOKEN=$(openssl rand -hex 24) cargo run --release -p lectern-sync-server

# desktop (Arch needs: sudo pacman -S webkit2gtk-4.1 libappindicator-gtk3 librsvg)
cd app && npm install && npm run tauri dev

# Android
scripts/android.sh build && scripts/android.sh install
```
Then in the app: **Settings → Sync** → server URL + token, on every device.

iOS must be built on a Mac — see `docs/ios.md`.
