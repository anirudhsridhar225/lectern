<script lang="ts">
  import type { Snippet } from "svelte";
  import IconButton from "../common/IconButton.svelte";

  let {
    open,
    title,
    side = "right",
    onclose,
    children,
  }: { open: boolean; title: string; side?: "left" | "right"; onclose: () => void; children: Snippet } = $props();

  // Lazily render content the first time the panel opens, then keep it (smooth re-open).
  let everOpened = $state(false);
  $effect(() => { if (open) everOpened = true; });

  // Swipe-down to dismiss (bottom-sheet presentation on phones).
  let drag = $state(0);
  let startY: number | null = null;
  function down(e: PointerEvent) {
    if (e.pointerType === "mouse") return;
    startY = e.clientY;
  }
  function move(e: PointerEvent) {
    if (startY === null) return;
    drag = Math.max(0, e.clientY - startY);
  }
  function up() {
    if (startY === null) return;
    startY = null;
    if (drag > 90) onclose();
    drag = 0;
  }
</script>

<div class="backdrop" class:open role="presentation" onclick={onclose}></div>
<aside
  class="panel {side}"
  class:open
  class:dragging={drag > 0}
  style:--drag="{drag}px"
  inert={!open}
  aria-hidden={!open}
  aria-label={title}>
  <div
    class="head"
    role="presentation"
    onpointerdown={down}
    onpointermove={move}
    onpointerup={up}
    onpointercancel={up}>
    <span class="grabber"></span>
    <h2>{title}</h2>
    <IconButton icon="x" label="Close" onclick={onclose} size={18} />
  </div>
  <div class="body">
    {#if everOpened}{@render children()}{/if}
  </div>
</aside>

<style>
  .backdrop {
    position: absolute; inset: 0; z-index: 40; background: rgba(0,0,0,.3);
    opacity: 0; pointer-events: none; transition: opacity .25s var(--ease);
  }
  .backdrop.open { opacity: 1; pointer-events: auto; }
  .panel {
    position: absolute; z-index: 41; left: 0; right: 0; bottom: 0;
    max-height: min(78%, 640px); display: flex; flex-direction: column;
    background: var(--bg-elev); color: var(--fg);
    border-radius: var(--radius-l) var(--radius-l) 0 0; box-shadow: var(--shadow);
    border-top: 1px solid var(--border);
    transform: translateY(105%); transition: transform .32s var(--ease);
    padding-bottom: var(--safe-bottom);
  }
  .panel.open { transform: translateY(var(--drag, 0px)); }
  .panel.dragging { transition: none; }
  .head {
    position: relative; display: flex; align-items: center; gap: 8px; padding: 14px 6px 4px 20px;
    touch-action: none; flex: none;
  }
  .grabber {
    position: absolute; top: 6px; left: 50%; width: 38px; height: 5px; margin-left: -19px;
    border-radius: var(--radius-s); background: var(--border); background: color-mix(in srgb, var(--fg) 18%, transparent);
  }
  h2 { flex: 1; margin: 0; font-size: 17px; font-weight: 650; letter-spacing: -.01em; }
  .body { flex: 1; min-height: 0; overflow-y: auto; -webkit-overflow-scrolling: touch; overscroll-behavior: contain; }

  @media (min-width: 720px) {
    .panel {
      top: 0; bottom: 0; width: 360px; max-height: none; border-radius: 0;
      padding-top: var(--safe-top); border-top: 0;
    }
    .panel.right { left: auto; right: 0; transform: translateX(105%); border-left: 1px solid var(--border); }
    .panel.left { right: auto; left: 0; transform: translateX(-105%); border-right: 1px solid var(--border); }
    .panel.open { transform: none; }
    .grabber { display: none; }
    .head { padding-top: 10px; touch-action: auto; }
    .backdrop { background: rgba(0,0,0,.14); }
  }
</style>
