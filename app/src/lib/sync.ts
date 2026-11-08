// Background sync orchestration. Call startSync() once at app start; call
// scheduleSync() after any local change that should be pushed (debounced 3s).
import { api, hooks, type SyncResult } from "./api";
import { dataVersion } from "./nav.svelte";

const INTERVAL = 5 * 60_000;
const DEBOUNCE = 3_000;

let timer: ReturnType<typeof setTimeout> | undefined;
let loop: ReturnType<typeof setInterval> | undefined;
let running: Promise<SyncResult | null> | null = null;
let configured: boolean | null = null;
const listeners = new Set<() => void>();

/** Forget the cached "is sync configured" answer (call after changing settings). */
export function invalidateSyncConfig() {
  configured = null;
}

export async function isSyncConfigured(): Promise<boolean> {
  if (configured === null) {
    try {
      configured = !!(await api.getSyncConfig()).server_url;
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
 * Sync right now (coalesces with an in-flight sync). Resolves null when sync is not
 * configured. Rejects on error. Bumps dataVersion.n when records were pulled.
 */
export function syncNow(): Promise<SyncResult | null> {
  if (running) return running;
  running = (async () => {
    try {
      if (!(await isSyncConfigured())) return null;
      const r = await api.syncNow();
      if (r.pulled > 0) dataVersion.n++;
      return r;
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
}

export function stopSync() {
  clearInterval(loop);
  clearTimeout(timer);
  document.removeEventListener("visibilitychange", onVisible);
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
