// Sync with paired devices runs when the user asks for it (syncNow), never on a timer
// or after each change. startSync() only listens for another device syncing with this
// one, so what's on screen can refresh.
import { type UnlistenFn } from "@tauri-apps/api/event";
import { api, onP2pSynced, type P2pSyncReport } from "./api";
import { dataVersion } from "./nav.svelte";
import { toast } from "./ui.svelte";

/** Devices that said they removed this one drop off the list during a sync: say why. */
export function reportRemoved(r: P2pSyncReport | null | undefined) {
  const removed = (r?.removed_by ?? []).map((n) => n || "A device");
  if (!removed.length) return;
  const who = new Intl.ListFormat("en", { type: "conjunction" }).format(removed);
  toast(`${who} removed this device. Pair again to sync with ${removed.length === 1 ? "it" : "them"}.`, "info", { timeout: 8000 });
}

let running: Promise<P2pSyncReport | null> | null = null;
const unlisteners: UnlistenFn[] = [];
const listeners = new Set<() => void>();

/** Subscribe to "a sync finished" (on this device or started by another). Returns unsubscribe. */
export function onSyncDone(fn: () => void): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

/**
 * Sync with every paired device now (coalesces with one in flight). Resolves to the
 * report, or null if this device has no paired device (never paired, or it removed them
 * all). Unreachable devices aren't an error: each one's last error shows under
 * Settings → Devices. Bumps dataVersion.n when anything arrived.
 */
export function syncNow(): Promise<P2pSyncReport | null> {
  if (running) return running;
  running = (async () => {
    try {
      const r = await api.p2pSyncNow();
      if (r && r.pulled + r.downloaded > 0) dataVersion.n++;
      return r;
    } finally {
      running = null;
      listeners.forEach((f) => f());
    }
  })();
  return running;
}

/** Listen for another device syncing with this one (or pairing finishing). */
export function startSync() {
  stopSync();
  onP2pSynced((r) => {
    // A pull another device asked for can find that it removed this one, too.
    reportRemoved(r);
    dataVersion.n++;
    listeners.forEach((f) => f());
  }).then((u) => unlisteners.push(u));
}

export function stopSync() {
  unlisteners.splice(0).forEach((u) => u());
}
