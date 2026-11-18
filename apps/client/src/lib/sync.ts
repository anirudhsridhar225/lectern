// Sync runs when the user asks for it (syncNow), never on a timer or after each change.
// startSync() only listens for results: another device syncing with this one, sign-in.
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { api, onAuthChanged, onP2pSynced, type AuthEvent, type SyncResult } from "./api";
import { confirmDialog, toast } from "./ui.svelte";
import { errMsg } from "./util";
import { dataVersion } from "./nav.svelte";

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

/** Listen for sync results that arrive without the user asking on this device. */
export function startSync() {
  stopSync();
  // Rust asks for a sync right after sign-in.
  listen("sync-requested", () => syncNow().catch(() => {})).then((u) => unlisteners.push(u));
  // A paired device synced with this one (or files arrived): refresh what's on screen.
  onP2pSynced(() => {
    dataVersion.n++;
    listeners.forEach((f) => f());
  }).then((u) => unlisteners.push(u));
  onAuthChanged(onAuth).then((u) => unlisteners.push(u));
}

export function stopSync() {
  unlisteners.splice(0).forEach((u) => u());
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
