// Svelte actions (use:longpress) shared by components.
import type { Action } from "svelte/action";

/**
 * Fires `cb` after a ~500ms touch hold without moving; also on right click
 * (contextmenu). Suppresses the click that follows a long press.
 */
export const longpress: Action<HTMLElement, (x: number, y: number) => void> = (node, cb) => {
  let handler = cb;
  let t: ReturnType<typeof setTimeout> | undefined;
  let sx = 0, sy = 0;
  let fired = false;

  const start = (e: TouchEvent) => {
    fired = false;
    const p = e.touches[0];
    sx = p.clientX; sy = p.clientY;
    t = setTimeout(() => {
      fired = true;
      navigator.vibrate?.(10);
      handler(sx, sy);
    }, 500);
  };
  const move = (e: TouchEvent) => {
    const p = e.touches[0];
    if (Math.abs(p.clientX - sx) > 8 || Math.abs(p.clientY - sy) > 8) clearTimeout(t);
  };
  const end = () => clearTimeout(t);
  const click = (e: MouseEvent) => {
    if (fired) { e.preventDefault(); e.stopPropagation(); fired = false; }
  };
  const ctx = (e: MouseEvent) => {
    e.preventDefault();
    if (fired) return; // touch long-press already handled it
    handler(e.clientX, e.clientY);
  };

  node.addEventListener("touchstart", start, { passive: true });
  node.addEventListener("touchmove", move, { passive: true });
  node.addEventListener("touchend", end);
  node.addEventListener("touchcancel", end);
  node.addEventListener("click", click, true);
  node.addEventListener("contextmenu", ctx);
  return {
    update(n) { handler = n; },
    destroy() {
      clearTimeout(t);
      node.removeEventListener("touchstart", start);
      node.removeEventListener("touchmove", move);
      node.removeEventListener("touchend", end);
      node.removeEventListener("touchcancel", end);
      node.removeEventListener("click", click, true);
      node.removeEventListener("contextmenu", ctx);
    },
  };
};
