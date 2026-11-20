// Global UI helpers: toasts, confirmation dialogs and responsive breakpoint.

export type ToastKind = "info" | "success" | "error";
export interface Toast {
  id: number;
  kind: ToastKind;
  message: string;
  action?: { label: string; run: () => void };
}

export const toasts = $state<Toast[]>([]);
let nextId = 1;

export function toast(
  message: string,
  kind: ToastKind = "info",
  opts: { timeout?: number; action?: Toast["action"] } = {},
) {
  const id = nextId++;
  toasts.push({ id, kind, message, action: opts.action });
  // Errors stay long enough to read a couple of lines; the close button dismisses sooner.
  const timeout = opts.timeout ?? (kind === "error" ? 12000 : 3200);
  setTimeout(() => dismissToast(id), timeout);
  return id;
}

export function dismissToast(id: number) {
  const i = toasts.findIndex((t) => t.id === id);
  if (i >= 0) toasts.splice(i, 1);
}

// ---- confirm() ----
export interface ConfirmRequest {
  title: string;
  message?: string;
  confirmLabel?: string;
  danger?: boolean;
  resolve: (ok: boolean) => void;
}
export const confirmState = $state({ req: null as ConfirmRequest | null });

/** Promise-based confirm dialog (rendered by <Overlays/> in App). */
export function confirmDialog(opts: Omit<ConfirmRequest, "resolve">): Promise<boolean> {
  return new Promise((resolve) => {
    confirmState.req?.resolve(false);
    confirmState.req = { ...opts, resolve };
  });
}

// ---- responsive ----
const mq = window.matchMedia("(min-width: 900px)");
export const media = $state({ desktop: mq.matches });

/** How many dialogs are on screen, counting one that is still animating closed. */
export const modals = $state({ open: 0 });
mq.addEventListener("change", (e) => (media.desktop = e.matches));
