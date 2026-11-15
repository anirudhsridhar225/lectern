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

  // ---------- Devices (P2P) ----------
  p2pStatus: () => invoke<DevicesStatus>("p2p_status"),
  /** Starts P2P if needed. The ticket is single-use and expires at `expires_at`. */
  p2pCreateInvite: () => invoke<Invite>("p2p_create_invite"),
  /** Join the device that showed `ticket`. Resolves to its name. */
  p2pPair: (ticket: string) => invoke<string>("p2p_pair", { ticket }),
  /** Null while P2P isn't running (never paired). */
  p2pSyncNow: () => invoke<P2pSyncReport | null>("p2p_sync_now"),
  p2pRevoke: (nodeId: string) => invoke<void>("p2p_revoke", { nodeId }),
  p2pSetDeviceName: (name: string) => invoke<void>("p2p_set_device_name", { name }),
  p2pSetNet: (net: NetConfig) => invoke<void>("p2p_set_net", { net }),
  /** While "Pair a device" is open: accept code pairing and show up under Nearby elsewhere. */
  p2pSetPairingOpen: (open: boolean) => invoke<void>("p2p_set_pairing_open", { open }),
  /** Devices on this network with "Pair a device" open. Starts P2P if needed. */
  p2pNearby: () => invoke<NearbyDevice[]>("p2p_nearby"),
  /** Start pairing with a nearby device; resolves to the code to compare. The outcome
   *  arrives as a `p2p-pair` event (see onPairEvent). */
  p2pPairNearby: (nodeId: string) => invoke<CodeSession>("p2p_pair_nearby", { nodeId }),
  /** The user's answer to "do both screens show the same code?". */
  p2pPairDecide: (session: number, accept: boolean) => invoke<boolean>("p2p_pair_decide", { session, accept }),

  // ---------- What syncs ----------
  getSyncSettings: () => invoke<SyncSettings>("get_sync_settings"),
  setSyncCategory: (kind: SyncCategory, enabled: boolean) => invoke<void>("set_sync_category", { kind, enabled }),
  setDefaultScope: (scope: SyncScope) => invoke<void>("set_default_scope", { scope }),
  setDownloadPolicy: (policy: DownloadPolicy) => invoke<void>("set_download_policy", { policy }),
  /** "Keep on this device only" (local) or sync it (synced). */
  setScope: (kind: "feed" | "book", id: string, scope: SyncScope) =>
    changed(invoke<void>("set_scope", { kind, id, scope })),
  /** Delete this device's copy of the file; refused if it might be the last copy. */
  removeDownload: (id: string) => invoke<void>("remove_download", { id }),
};

export interface PeerInfo {
  node_id: string;
  name: string;
  added_at: number;
  last_seen: number; // ms, 0 = never synced
  last_error: string;
  path: "" | "lan" | "direct" | "relay";
}

export interface NetConfig {
  /** Find devices on the local network (mDNS). */
  lan: boolean;
  internet: { mode: "public" } | { mode: "custom"; url: string } | { mode: "off" };
}

export interface DevicesStatus {
  node_id: string | null; // null until P2P has started on this device
  name: string;
  net: NetConfig;
  peers: PeerInfo[];
}

export interface Invite {
  ticket: string;
  expires_at: number;
  qr_svg: string;
}

export interface NearbyDevice {
  node_id: string;
  name: string;
}

export interface CodeSession {
  session: number;
  name: string;
  code: string; // "123 456"
}

export type PairEvent =
  /** Ask the user whether `code` matches the other device (host: someone picked this device). */
  | { type: "code"; session: number; name: string; code: string; host: boolean }
  | { type: "done"; session: number; name: string; error: string | null };

export function onPairEvent(fn: (e: PairEvent) => void): Promise<UnlistenFn> {
  return listen<PairEvent>("p2p-pair", (e) => fn(e.payload));
}

export interface P2pSyncReport {
  pulled: number;
  peers_ok: number;
  peers_failed: number;
  downloaded: number;
}

export type SyncCategory = "feed" | "article_state" | "book" | "book_progress";
export type DownloadPolicy = "auto" | "on_open" | "never";

export interface SyncSettings {
  categories: [SyncCategory, boolean][];
  default_scope: SyncScope;
  download_policy: DownloadPolicy;
}

/** P2P pulled changes or downloaded files in the background. */
export function onP2pSynced(fn: (r: P2pSyncReport) => void): Promise<UnlistenFn> {
  return listen<P2pSyncReport>("p2p-synced", (e) => fn(e.payload));
}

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
