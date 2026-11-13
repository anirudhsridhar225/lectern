// Typed wrappers around the Rust commands (apps/client/src-tauri/src/*.rs).
// THIS FILE IS THE CONTRACT between the UI and the Rust core. Do not rename
// commands or fields without changing the Rust side too.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

// ---------- RSS ----------
export interface Feed {
  id: string;
  url: string;
  title: string;
  site_url: string;
  folder: string; // "" = no folder
  unread: number;
  last_fetched: number; // ms epoch
  last_error: string | null;
  scope: SyncScope;
}

export interface ArticleSummary {
  id: string;
  feed_id: string;
  feed_title: string;
  title: string;
  link: string;
  author: string;
  snippet: string; // plain text, <=220 chars
  image: string; // may be ""
  published: number; // ms epoch
  read: boolean;
  starred: boolean;
}

export interface Article {
  id: string;
  feed_id: string;
  feed_title: string;
  site_url: string;
  title: string;
  link: string;
  author: string;
  content: string; // UNSANITIZED HTML — always run through DOMPurify
  image: string;
  published: number;
  read: boolean;
  starred: boolean;
}

export interface ArticleQuery {
  feed_id?: string;
  folder?: string;
  unread_only?: boolean;
  starred_only?: boolean;
  search?: string;
  limit?: number; // default 60
  offset?: number;
}

export interface RefreshResult {
  feeds: number;
  new_articles: number;
  errors: string[];
}

/** Called after any local mutation that should be synced (set by lib/sync.ts). */
export const hooks = { onLocalChange: () => {} };
const changed = <T>(p: Promise<T>) => p.then((v) => (hooks.onLocalChange(), v));

/** Linux only can report unavailable: no Secret Service keyring is running. */
export interface SecretStoreStatus {
  available: boolean;
  detail: string;
  os: string;
}

export const api = {
  secretStoreStatus: () => invoke<SecretStoreStatus>("secret_store_status"),
  listFeeds: () => invoke<Feed[]>("list_feeds"),
  feedCounts: () => invoke<{ all_unread: number; starred: number }>("feed_counts"),
  /** Accepts a feed URL or a website URL (auto-discovers the feed). Returns feed id. */
  addFeed: (url: string, folder?: string) => invoke<string>("add_feed", { url, folder }),
  updateFeed: (id: string, title?: string, folder?: string) =>
    invoke<void>("update_feed", { id, title, folder }),
  removeFeed: (id: string) => invoke<void>("remove_feed", { id }),
  refreshFeeds: (feedId?: string) => invoke<RefreshResult>("refresh_feeds", { feedId }),
  listArticles: (query: ArticleQuery) => invoke<ArticleSummary[]>("list_articles", { query }),
  getArticle: (id: string) => invoke<Article>("get_article", { id }),
  setArticleState: (id: string, s: { read?: boolean; starred?: boolean }) =>
    invoke<void>("set_article_state", { id, read: s.read, starred: s.starred }),
  markAllRead: (feedId?: string, folder?: string) =>
    invoke<number>("mark_all_read", { feedId, folder }),
  importOpml: (opml: string) => invoke<number>("import_opml", { opml }),
  exportOpml: () => invoke<string>("export_opml"),

  // ---------- Library ----------
  listBooks: () => invoke<Book[]>("list_books"),
  /** `path` is whatever the dialog plugin returned (file path, or content:// URI on Android). */
  importBook: (path: string) => changed(invoke<Book>("import_book", { path })),
  /** Raw file bytes. Downloads from the sync server first if not on this device. */
  bookFile: async (id: string) => new Uint8Array(await invoke<ArrayBuffer>("book_file", { id })),
  /** Set title/author/cover (cover = data: URL of a small JPEG, ~300px wide). */
  updateBookMeta: (id: string, meta: { title?: string; author?: string; cover?: string }) =>
    changed(invoke<void>("update_book_meta", { id, title: meta.title, author: meta.author, cover: meta.cover })),
  /** progress 0..1; location = page number (PDF, as string) or EPUB CFI. */
  updateBookProgress: (id: string, progress: number, location: string) =>
    changed(invoke<void>("update_book_progress", { id, progress, location })),
  deleteBook: (id: string) => changed(invoke<void>("delete_book", { id })),

  // ---------- Account + sync ----------
  getAccount: () => invoke<AccountInfo>("get_account"),
  setServerUrl: (serverUrl: string) => invoke<void>("set_server_url", { serverUrl }),
  /** Opens the browser; the outcome arrives as an `auth-changed` event (see onAuthChanged). */
  signIn: () => invoke<void>("sign_in"),
  signOut: () => invoke<void>("sign_out"),
  confirmAccountSwitch: (accept: boolean) => invoke<void>("confirm_account_switch", { accept }),
  listSessions: () => invoke<SessionInfo[]>("list_sessions"),
  revokeSession: (id: string) => invoke<void>("revoke_session", { id }),
  openAccountPage: (page?: "delete") => invoke<void>("open_account_page", { page }),
  syncNow: () => invoke<SyncResult>("sync_now"),
};

export type AuthEvent =
  | { status: "signed-in"; email: string | null }
  | { status: "signed-out" }
  | { status: "confirm-switch"; email: string | null }
  | { status: "error"; message: string };

export function onAuthChanged(fn: (e: AuthEvent) => void): Promise<UnlistenFn> {
  return listen<AuthEvent>("auth-changed", (e) => fn(e.payload));
}

export interface Book {
  id: string; // sha256 of the file
  kind: "pdf" | "epub";
  title: string;
  author: string;
  file_name: string;
  size: number;
  added_at: number;
  cover: string; // data: URL or ""
  progress: number; // 0..1
  location: string; // "" if never opened
  last_opened: number; // 0 if never
  local: boolean; // file present on this device
  scope: SyncScope;
}

/** "local" = Keep on this device only (never sent to other devices). */
export type SyncScope = "synced" | "local";

export interface Me {
  id: string;
  email: string | null;
  display_name: string;
}

export interface AccountInfo {
  server_url: string; // "" = not configured
  signed_in: boolean;
  /** The account this device last synced with (kept after signing out). */
  user: Me | null;
  last_sync: number; // ms epoch, 0 = never
  last_error: string | null;
}

export interface SessionInfo {
  id: string;
  device_name: string;
  created_at: number; // ms epoch
  last_used_at: number;
  current: boolean;
}

export interface SyncResult {
  pushed: number;
  pulled: number;
  uploaded: number;
}
