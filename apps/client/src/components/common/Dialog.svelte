<script lang="ts">
  import type { Snippet } from "svelte";
  import { fade } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import Icon from "./Icon.svelte";
  import { media, modals } from "../../lib/ui.svelte";

  let { open, title, onclose, children, actions, width = 440 }: {
    open: boolean;
    title: string;
    onclose: () => void;
    children: Snippet;
    actions?: Snippet;
    width?: number;
  } = $props();

  function pop(node: Element) {
    return media.desktop
      ? { duration: 180, easing: cubicOut, css: (t: number) => `opacity:${t}; transform: translateY(${(1 - t) * 8}px) scale(${0.97 + t * 0.03})` }
      : { duration: 260, easing: cubicOut, css: (t: number) => `transform: translateY(${(1 - t) * 100}%)` };
  }

  function onkeydown(e: KeyboardEvent) {
    if (open && e.key === "Escape") {
      e.stopPropagation();
      onclose();
    }
  }

  // Counted from when the layer appears until its closing animation ends (the App hides the
  // phone tab bar meanwhile).
  function counted(_node: HTMLElement) {
    modals.open++;
    return { destroy: () => { modals.open--; } };
  }

  function autofocus(node: HTMLElement) {
    requestAnimationFrame(() => {
      const el =
        node.querySelector<HTMLElement>("[data-autofocus]") ??
        (media.desktop ? node.querySelector<HTMLElement>("input:not([disabled]), textarea, select") : null);
      el?.focus();
    });
  }
</script>

<svelte:window {onkeydown} />

{#if open}
  <div class="layer" class:sheet={!media.desktop} use:counted>
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="scrim" transition:fade={{ duration: 160 }} onclick={onclose}></div>
    <div class="dialog" role="dialog" aria-modal="true" aria-label={title} style:--w="{width}px" transition:pop use:autofocus>
      <header>
        <h2>{title}</h2>
        <button class="icon-btn" onclick={onclose} aria-label="Close"><Icon name="x" size={18} /></button>
      </header>
      <div class="body">{@render children()}</div>
      {#if actions}<footer>{@render actions()}</footer>{/if}
    </div>
  </div>
{/if}

<style>
  /* minmax(0, 1fr): auto tracks would grow to fit the content (a long unbreakable pairing key,
     or a dialog taller than a landscape phone), pushing it off screen instead of scrolling. */
  .layer {
    position: fixed; inset: 0; z-index: 60; display: grid;
    grid-template-columns: minmax(0, 1fr); grid-template-rows: minmax(0, 1fr);
    place-items: center; padding: 24px;
  }
  .scrim { position: absolute; inset: 0; background: rgba(0, 0, 0, .38); backdrop-filter: blur(2px); }
  .dialog {
    position: relative; width: min(var(--w), 100%); min-width: 0; max-height: calc(100% - 48px); display: flex; flex-direction: column;
    background: var(--bg-elev); border: 1px solid var(--border); border-radius: var(--radius-l); box-shadow: var(--shadow), 0 24px 64px rgba(0,0,0,.18);
    user-select: none;
  }
  header { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 16px 14px 4px 20px; }
  h2 { margin: 0; font-size: 17px; font-weight: 650; letter-spacing: -.01em; }
  .body { padding: 10px 20px 4px; overflow-y: auto; display: flex; flex-direction: column; gap: 14px; }
  .body:last-child { padding-bottom: 20px; }
  footer { display: flex; justify-content: flex-end; gap: 8px; padding: 16px 20px 20px; }

  .sheet { place-items: end stretch; padding: 0; }
  .sheet .dialog {
    width: 100%; max-height: 92%; border-radius: var(--radius-l) var(--radius-l) 0 0; border-bottom: 0;
    padding-bottom: var(--safe-bottom);
  }
  .sheet .dialog::before {
    content: ""; display: block; width: 36px; height: 4px; border-radius: 2px; margin: 8px auto 0; background: var(--border);
  }
  .sheet footer > :global(*) { flex: 1; }
</style>
