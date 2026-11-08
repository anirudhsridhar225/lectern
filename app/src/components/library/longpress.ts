// Svelte action: long-press on touch/pen, right-click on mouse. Calls `cb` with the
// pointer position. Suppresses the click that would otherwise follow a long-press.
export type PressPoint = { x: number; y: number };

export function longpress(node: HTMLElement, cb: (p: PressPoint) => void) {
  let handler = cb;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let sx = 0;
  let sy = 0;
  let fired = false;

  const clear = () => {
    if (timer) clearTimeout(timer);
    timer = undefined;
  };
  const down = (e: PointerEvent) => {
    if (e.pointerType === "mouse") return;
    fired = false;
    sx = e.clientX;
    sy = e.clientY;
    clear();
    timer = setTimeout(() => {
      timer = undefined;
      fired = true;
      try { navigator.vibrate?.(8); } catch { /* not supported */ }
      handler({ x: sx, y: sy });
    }, 460);
  };
  const move = (e: PointerEvent) => {
    if (timer && Math.hypot(e.clientX - sx, e.clientY - sy) > 10) clear();
  };
  const click = (e: MouseEvent) => {
    if (fired) {
      e.preventDefault();
      e.stopImmediatePropagation();
      fired = false;
    }
  };
  const ctx = (e: MouseEvent) => {
    e.preventDefault();
    // Android fires contextmenu on long-press too: don't open twice.
    if (!fired) handler({ x: e.clientX, y: e.clientY });
    if (timer) { clear(); fired = true; }
  };

  node.addEventListener("pointerdown", down);
  node.addEventListener("pointermove", move);
  node.addEventListener("pointerup", clear);
  node.addEventListener("pointercancel", clear);
  node.addEventListener("pointerleave", clear);
  node.addEventListener("click", click, true);
  node.addEventListener("contextmenu", ctx);
  return {
    update(next: (p: PressPoint) => void) { handler = next; },
    destroy() {
      clear();
      node.removeEventListener("pointerdown", down);
      node.removeEventListener("pointermove", move);
      node.removeEventListener("pointerup", clear);
      node.removeEventListener("pointercancel", clear);
      node.removeEventListener("pointerleave", clear);
      node.removeEventListener("click", click, true);
      node.removeEventListener("contextmenu", ctx);
    },
  };
}
