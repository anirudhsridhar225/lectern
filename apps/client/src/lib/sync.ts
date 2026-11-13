// Background sync orchestration. Call startSync() once at app start; call
// scheduleSync() after any local change that should be pushed (debounced 3s).
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { api, hooks, onAuthChanged, onP2pSynced, type AuthEvent, type SyncResult } from "./api";
import { confirmDialog, toast } from "./ui.svelte";
import { errMsg } from "./util";
import { dataVersion } from "./nav.svelte";

const INTERVAL = 5 * 60_000;
const DEBOUNCE = 3_000;

let timer: ReturnType<typeof setTimeout> | undefined;
let loop: ReturnType<typeof setInterval> | undefined;
let running: Promise<SyncResult | null> | null = null;
let configured: boolean | null = null;
const unlisteners: UnlistenFn[] = [];
const listeners = new Set<() => void>();

/** Forget the cached "is sync on" answer (call after signing in or out). */
export function invalidateSyncConfig() {
  configured = null;
}

/** Sync runs only while signed in to a server. */
export async function isSyncConfigured(): Promise<boolean> {
  if (configured === null) {
    try {
      configured = (await api.getAccount()).signed_in;
    } catch {
      configured = false;
    }
  }
  return configured;
}

/** Subscribe to "a sync attempt finished" (success or failure). Returns unsubscribe. */
export function onSyncDone(fn: () => void): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

/**
 * Sync right now (coalesces with an in-flight sync): with the server if signed in, and
 * with paired devices if any. Resolves to the server result (null when not signed in).
 * Rejects on a server error; P2P errors are recorded per device (Settings → Devices).
 * Bumps dataVersion.n when anything arrived.
 */
export function syncNow(): Promise<SyncResult | null> {
  if (running) return running;
  running = (async () => {
    try {
      let server: SyncResult | null = null;
      let serverError: unknown = null;
      if (await isSyncConfigured()) {
        try {
          server = await api.syncNow();
        } catch (e) {
          serverError = e;
        }
      }
      const p2p = await api.p2pSyncNow().catch(() => null);
      if ((server?.pulled ?? 0) + (p2p?.pulled ?? 0) + (p2p?.downloaded ?? 0) > 0) dataVersion.n++;
      if (serverError) throw serverError;
      return server;
    } finally {
      running = null;
      listeners.forEach((f) => f());
    }
  })();
  return running;
}

/** Debounced sync after a local change. Errors are swallowed (shown in Settings). */
export function scheduleSync(delay = DEBOUNCE) {
  clearTimeout(timer);
  timer = setTimeout(() => {
    if (running) {
      // A sync is in flight and may have missed this change: go again after it.
      running.finally(() => scheduleSync(0));
      return;
    }
    syncNow().catch(() => {});
  }, delay);
}

/** Start periodic sync (every 5 min, and when the app becomes visible again). */
export function startSync() {
  stopSync();
  hooks.onLocalChange = () => scheduleSync();
  loop = setInterval(() => syncNow().catch(() => {}), INTERVAL);
  document.addEventListener("visibilitychange", onVisible);
  // Rust asks for a sync after sign-in; sign-in/out changes whether sync runs at all.
  listen("sync-requested", () => scheduleSync(0)).then((u) => unlisteners.push(u));
  // Paired devices pushed changes (or book files arrived) in the background.
  onP2pSynced(() => {
    dataVersion.n++;
    listeners.forEach((f) => f());
  }).then((u) => unlisteners.push(u));
  onAuthChanged(onAuth).then((u) => unlisteners.push(u));
}

export function stopSync() {
  unlisteners.splice(0).forEach((u) => u());
  clearInterval(loop);
  clearTimeout(timer);
  document.removeEventListener("visibilitychange", onVisible);
}

/** Sign-in results arrive from the browser redirect, whatever screen is open. */
async function onAuth(e: AuthEvent) {
  invalidateSyncConfig();
  if (e.status === "signed-in") {
    toast(e.email ? `Signed in as ${e.email}` : "Signed in", "success");
  } else if (e.status === "error") {
    toast(e.message, "error");
  } else if (e.status === "confirm-switch") {
    const ok = await confirmDialog({
      title: "Switch accounts?",
      message:
        `This device has feeds, books and reading progress from a different account. ` +
        `Signing in${e.email ? ` as ${e.email}` : ""} removes them from this device (they stay in the other account).`,
      confirmLabel: "Remove and continue",
      danger: true,
    });
    try {
      await api.confirmAccountSwitch(ok);
    } catch (err) {
      toast(`Couldn't switch accounts: ${errMsg(err)}`, "error");
    }
  }
}

let lastVisibleSync = 0;
function onVisible() {
  if (document.visibilityState === "hidden") {
    // App going to background (mobile): push pending progress right away.
    scheduleSync(0);
    return;
  }
  if (Date.now() - lastVisibleSync < 60_000) return;
  lastVisibleSync = Date.now();
  scheduleSync(500);
}
