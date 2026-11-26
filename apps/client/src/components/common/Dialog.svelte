<script lang="ts">
  import { tick, untrack, type Snippet } from "svelte";
  import { fade } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import Icon from "./Icon.svelte";
  import { media } from "../../lib/ui.svelte";

  let { open, title, onclose, children, actions, width = 440 }: {
    open: boolean;
    title: string;
    onclose: () => void;
    children: Snippet;
    actions?: Snippet;
    width?: number;
  } = $props();

  // ---- phone sheet gestures ----
  // Pull the sheet down to close it, or up to make it full height (and down again to go back).
  let expanded = $state(false);
  let dragging = $state(false);
  /** How far the sheet has been pulled down, in px. Kept while it slides away after a close. */
  let pullDown = $state(0);
  /** How far it has been pulled up past its own height, in px (not when already full height). */
  let pullUp = $state(0);
  let startHeight = $state(0);

  // Separate in and out transitions: Svelte reuses a two-way transition's options when it
  // reverses mid-flight, so a reopen during a swipe-close would slide toward the swipe offset.
  // It caches an out-only transition's options across a reopen too, so popOut reads the swipe
  // offset when the keyframes are built, not when the options are made.
  function popIn(node: Element) {
    return media.desktop
      ? { duration: 180, easing: cubicOut, css: (t: number) => `opacity:${t}; transform: translateY(${(1 - t) * 8}px) scale(${0.97 + t * 0.03})` }
      : { duration: 260, easing: cubicOut, css: (t: number) => `transform: translateY(${(1 - t) * 100}%)` };
  }
  function popOut(node: Element) {
    if (media.desktop) return popIn(node);
    // Closing after a swipe starts from where the finger let go.
    return { duration: 260, easing: cubicOut, css: (t: number) => `transform: translateY(calc(${(1 - t) * 100}% + ${t * pullDown}px))` };
  }

  function onkeydown(e: KeyboardEvent) {
    if (open && e.key === "Escape") {
      e.stopPropagation();
      onclose();
    }
  }

  // Dialogs are declared inside the page that opens them, where a stacking context can trap
  // them under the phone tab bar (iOS did, whatever the z-index). The layer moves to <body> so
  // it sits over everything. Only the inner layer moves: the host stays where Svelte put it, so
  // Svelte's own bookkeeping of the block's first and last nodes still holds. When the block
  // goes away without an outro (a parent {#if} dropped the whole Dialog), Svelte removes the
  // host but never sees the moved layer, so it is removed here.
  function portal(node: HTMLElement) {
    document.body.appendChild(node);
    return {
      destroy() {
        node.remove();
        expanded = dragging = false;
        pullDown = pullUp = 0;
      },
    };
  }

  function autofocus(node: HTMLElement) {
    requestAnimationFrame(() => {
      const el =
        node.querySelector<HTMLElement>("[data-autofocus]") ??
        (media.desktop ? node.querySelector<HTMLElement>("input:not([disabled]), textarea, select") : null);
      el?.focus();
    });
  }

  /** Animate the sheet's height across a change that CSS can't transition (to or from auto). */
  async function resize(node: HTMLElement, change: () => void) {
    const from = node.offsetHeight;
    change();
    await tick();
    const to = node.offsetHeight;
    if (from !== to) node.animate(
      // max-height too, or the 88% cap would clip the start of a shrink.
      [{ height: `${from}px`, maxHeight: "100%" }, { height: `${to}px`, maxHeight: "100%" }],
      { duration: 240, easing: "cubic-bezier(.2,.7,.2,1)" },
    );
  }

  // A sheet opened again starts flat, at its own height: a swipe-close leaves pullDown set for
  // its outro, and reopening during that outro resumes the same block (no destroy to reset it).
  $effect(() => {
    if (open) untrack(() => { expanded = dragging = false; pullDown = pullUp = 0; });
  });

  // Touch listeners are added by hand: they must be non-passive to stop the page scrolling
  // (or iOS rubber-banding) while the sheet follows the finger. One finger drives a gesture;
  // others that land meanwhile are ignored. Moves and the release are heard on the element the
  // finger first touched: touch events keep going to it even if Svelte removes it mid-drag
  // (say the pairing view changes), and from a detached element they never reach the sheet.
  function swipe(node: HTMLElement) {
    let finger: number | null = null;
    let target: EventTarget | null = null;
    let y0 = 0, x0 = 0, lastY = 0, lastT = 0, velocity = 0;
    let state: "pending" | "drag" | "ignore" = "ignore";
    let fromHeader = false;
    let body: HTMLElement | null = null;
    let full = 0;

    const tracked = (list: TouchList) => [...list].find((t) => t.identifier === finger);

    function listen(on: EventTarget | null, add: boolean) {
      if (!on) return;
      const f = add ? on.addEventListener.bind(on) : on.removeEventListener.bind(on);
      f("touchmove", move as EventListener, { passive: false });
      f("touchend", end as EventListener);
      f("touchcancel", end as EventListener);
    }

    function settle() {
      listen(target, false);
      target = null;
      finger = null;
      state = "ignore";
      dragging = false;
      pullDown = pullUp = 0;
    }

    function start(e: TouchEvent) {
      if (finger !== null) {
        // Another finger joined: ignored. Unless it is the tracked finger starting again
        // (Android reuses identifiers), meaning its release was never heard.
        const restart = [...e.changedTouches].some((t) => t.identifier === finger);
        if (!restart && tracked(e.touches)) return;
        settle();
      }
      const t = e.changedTouches[0];
      finger = t.identifier;
      target = e.target;
      listen(target, true);
      if (media.desktop || e.touches.length !== 1) { state = "ignore"; return; }
      y0 = lastY = t.clientY; x0 = t.clientX; lastT = e.timeStamp; velocity = 0;
      const el = e.target as Element;
      body = node.querySelector<HTMLElement>(".body");
      fromHeader = !body?.contains(el) && !el.closest("footer");
      // Text fields keep their own touch handling (caret, selection).
      state = el.closest("textarea, input, select") ? "ignore" : "pending";
      startHeight = node.offsetHeight;
      const layer = node.parentElement!;
      const cs = getComputedStyle(layer);
      full = layer.clientHeight - parseFloat(cs.paddingTop) - parseFloat(cs.paddingBottom);
    }

    function move(e: TouchEvent) {
      if (state === "ignore") return;
      const t = tracked(e.touches);
      if (!t) return;
      const dy = t.clientY - y0, dx = t.clientX - x0;
      if (state === "pending") {
        // From the body, only a pull down from its top moves the sheet; anything else scrolls.
        // Where the body scrolls, that's decided on the first real move (once iOS starts
        // scrolling it can't be taken back); elsewhere, as in the header, a few px of jitter
        // is still a tap on a button.
        const scrolls = !fromHeader && !!body && body.scrollHeight > body.clientHeight;
        const slop = scrolls ? 1 : 8;
        if (Math.abs(dy) < slop && Math.abs(dx) < slop) return;
        if (fromHeader) state = Math.abs(dy) >= Math.abs(dx) ? "drag" : "ignore";
        else state = dy > 0 && (body?.scrollTop ?? 0) <= 0 && Math.abs(dy) >= Math.abs(dx) ? "drag" : "ignore";
        if (state === "ignore") return;
        dragging = true;
      }
      if (e.cancelable) e.preventDefault();
      const dt = e.timeStamp - lastT;
      if (dt > 0) velocity = (t.clientY - lastY) / dt;
      lastY = t.clientY; lastT = e.timeStamp;
      if (dy >= 0) {
        pullDown = dy;
        pullUp = 0;
      } else {
        pullDown = 0;
        // Up to full height, then a little resistance.
        const room = expanded ? 0 : Math.max(0, full - startHeight);
        const up = -dy;
        pullUp = up <= room ? up : room + Math.sqrt(up - room) * 2;
      }
    }

    function end(e: TouchEvent) {
      if (finger === null || !tracked(e.changedTouches)) return;
      listen(target, false);
      target = null;
      finger = null;
      const was = state;
      state = "ignore";
      if (was !== "drag") return;
      dragging = false;
      // Closed while the finger was down (pairing finished, Escape): nothing left to settle.
      if (!open) { pullDown = pullUp = 0; return; }
      // A flick counts only if the finger was still moving when it let go.
      if (e.timeStamp - lastT > 80) velocity = 0;
      // A cancelled touch (the system took it) always springs back.
      const cancelled = e.type === "touchcancel";
      const down = pullDown, up = pullUp;
      if (down > 0) {
        if (!cancelled && ((down > Math.min(160, startHeight * 0.35) && velocity >= 0) || (velocity > 0.6 && down > 24))) {
          onclose(); // pullDown stays put: the outro starts from here
          return;
        }
        pullDown = 0;
        if (!cancelled && expanded && (down > 56 || (velocity > 0.4 && down > 24)) && velocity >= 0) resize(node, () => (expanded = false));
      } else if (up > 0) {
        const grow = !cancelled && (up > 48 || (velocity < -0.4 && up > 24)) && velocity <= 0;
        resize(node, () => {
          pullUp = 0;
          if (grow) expanded = true;
        });
      }
    }

    // Does nothing, but iOS only honours preventDefault() in a touchmove listener that was
    // there before the touch began (WebKit bug 184250); the real one is added in start.
    const hold = () => {};
    node.addEventListener("touchstart", start, { passive: true });
    node.addEventListener("touchmove", hold, { passive: false });
    return {
      destroy() {
        node.removeEventListener("touchstart", start);
        node.removeEventListener("touchmove", hold);
        listen(target, false);
      },
    };
  }
</script>

<svelte:window {onkeydown} />

{#if open}
  <div class="portal-host">
    <div class="layer" class:sheet={!media.desktop} use:portal>
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
      <div class="scrim" transition:fade={{ duration: 160 }} onclick={onclose}
        style:opacity={dragging && pullDown ? Math.max(0.2, 1 - pullDown / Math.max(startHeight, 1)) : null}></div>
      <div
        class="dialog"
        class:expanded
        class:dragging
        class:growing={pullUp > 0}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        style:--w="{width}px"
        style:height={pullUp ? `${startHeight + pullUp}px` : null}
        style:transform={pullDown ? `translateY(${pullDown}px)` : null}
        in:popIn
        out:popOut
        use:autofocus
        use:swipe
      >
        <header>
          <h2>{title}</h2>
          <button class="icon-btn" onclick={onclose} aria-label="Close"><Icon name="x" size={18} /></button>
        </header>
        <div class="body">{@render children()}</div>
        {#if actions}<footer>{@render actions()}</footer>{/if}
      </div>
    </div>
  </div>
{/if}

<style>
  .portal-host { display: none; }

  /* minmax(0, 1fr): auto tracks would grow to fit the content (a long unbreakable pairing key,
     or a dialog taller than a landscape phone), pushing it off screen instead of scrolling. */
  .layer {
    position: fixed; inset: 0; z-index: 60; display: grid;
    grid-template-columns: minmax(0, 1fr); grid-template-rows: minmax(0, 1fr);
    place-items: center; padding: 24px;
  }
  .scrim { position: absolute; inset: 0; background: rgba(0, 0, 0, .38); backdrop-filter: blur(2px); transition: opacity .26s var(--ease); }
  .dialog {
    position: relative; width: min(var(--w), 100%); min-width: 0; max-height: calc(100% - 48px); display: flex; flex-direction: column;
    background: var(--bg-elev); border: 1px solid var(--border); border-radius: var(--radius-l); box-shadow: var(--shadow), 0 24px 64px rgba(0,0,0,.18);
    user-select: none;
  }
  header { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 16px 14px 4px 20px; }
  h2 { margin: 0; font-size: 17px; font-weight: 650; letter-spacing: -.01em; }
  .body { flex: 1 1 auto; min-height: 0; padding: 10px 20px 4px; overflow-y: auto; display: flex; flex-direction: column; gap: 14px; }
  .body:last-child { padding-bottom: 20px; }
  footer { flex: none; display: flex; justify-content: flex-end; gap: 8px; padding: 16px 20px 20px; }

  /* Phones: a sheet from the bottom edge, over the tab bar, clear of the status bar and (in
     landscape) of the notch side. */
  .sheet { place-items: end stretch; padding: var(--safe-top) 0 0; }
  .sheet .dialog {
    width: 100%; max-height: 88%; border-radius: var(--radius-l) var(--radius-l) 0 0; border-bottom: 0;
    padding: 0 env(safe-area-inset-right, 0px) var(--safe-bottom) env(safe-area-inset-left, 0px);
    transition: transform .26s var(--ease);
  }
  .sheet .dialog.dragging { transition: none; }
  .sheet .dialog.expanded { height: 100%; max-height: 100%; }
  .sheet .dialog.growing { max-height: 100%; }
  /* The grabber and title row: where a drag always moves the sheet instead of scrolling. */
  .sheet header { padding-top: 22px; touch-action: none; position: relative; }
  .sheet header::before {
    content: ""; position: absolute; top: 8px; left: 50%; width: 36px; height: 4px; margin-left: -18px;
    border-radius: 2px; background: var(--border);
  }
  .sheet .body { overscroll-behavior: contain; }
  .sheet footer > :global(*) { flex: 1; }
</style>
