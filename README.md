# Lectern

An all-in-one reader — **RSS feeds, EPUBs and PDFs** — for desktop, Android and iOS,
synced across devices through a self-hostable, multi-user server.

```
apps/client/      Tauri v2 app
  src/            Svelte 5 + TypeScript UI (feeds, library, readers, settings)
  src-tauri/      Rust core: SQLite store, feed fetching/parsing, library files, sign-in + sync client
apps/site/        Landing page (static Vite + Svelte; `mise run dev:site`, deploy apps/site/dist)
crates/server/    Sync + accounts server (axum + Postgres + content-addressed blob store)
crates/proto/     Wire types shared by app and server
deploy/           Server Dockerfile and production compose example
scripts/          env.sh (toolchain env), android.sh (build/install/dev)
docs/             building.md, ios.md
```

## Features
- **RSS/Atom/JSON Feed** reader: folders, unread/starred, search, website feed auto-discovery,
  OPML import/export, sanitized reader view, keyboard shortcuts (j/k/s/m/o/r).
- **Library drawer**: every PDF and EPUB with covers, progress, "Continue reading", filters/sort.
- **PDF viewer** (pdf.js): lazy continuous scroll, zoom/pinch, outline, jump to page, dark pages.
- **EPUB reader** (epub.js): paginated or scrolled, TOC, fonts/size/spacing, light/sepia/dark.
- **Sync**: feeds, read/starred state, library metadata + covers, reading position, and the
  book files themselves. Last-writer-wins per record; works offline and catches up later.
- **Accounts**: email + password, passkeys, Google and Apple sign-in; per-device sessions
  you can sign out remotely.

## Quick start
```sh
mise install && pnpm install
cp .env.example .env
mise run db:up          # Postgres + Mailpit (needs Docker)
mise run dev:server     # server on http://localhost:8787
mise run dev            # desktop app (Arch needs: sudo pacman -S webkit2gtk-4.1 libappindicator-gtk3 librsvg)

# Android
scripts/android.sh build && scripts/android.sh install
```
Then in the app: **Settings → Account & sync** → server URL → **Sign in**.
See `docs/building.md` for server configuration, Google/Apple setup and deployment.

iOS must be built on a Mac — see `docs/ios.md`.
