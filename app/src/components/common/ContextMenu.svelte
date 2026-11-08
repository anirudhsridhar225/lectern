<script lang="ts" module>
  import type { IconName } from "./icons";
  export interface MenuItem {
    label: string;
    icon?: IconName;
    danger?: boolean;
    run: () => void;
  }
</script>

<script lang="ts">
  import { fade } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import Icon from "./Icon.svelte";
  import { media } from "../../lib/ui.svelte";

  let { items, x, y, title = "", onclose }: {
    items: MenuItem[];
    x: number;
    y: number;
    title?: string;
    onclose: () => void;
  } = $props();

  let el: HTMLDivElement | undefined = $state();
  let pos = $state({ left: 0, top: 0 });

  $effect(() => {
    if (!el || !media.desktop) return;
    const r = el.getBoundingClientRect();
    pos = {
      left: Math.max(8, Math.min(x, innerWidth - r.width - 8)),
      top: Math.max(8, Math.min(y, innerHeight - r.height - 8)),
    };
  });

  function pick(it: MenuItem) {
    onclose();
    it.run();
  }

  function anim(node: Element) {
    return media.desktop
      ? { duration: 120, easing: cubicOut, css: (t: number) => `opacity:${t}; transform: scale(${0.96 + 0.04 * t})` }
      : { duration: 240, easing: cubicOut, css: (t: number) => `transform: translateY(${(1 - t) * 100}%)` };
  }
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && onclose()} onresize={onclose} />

<div class="layer" class:sheet={!media.desktop}>
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="scrim" transition:fade={{ duration: 140 }} onclick={onclose} oncontextmenu={(e) => { e.preventDefault(); onclose(); }}></div>
  <div class="menu" role="menu" bind:this={el} style:left={media.desktop ? `${pos.left}px` : null} style:top={media.desktop ? `${pos.top}px` : null} transition:anim>
    {#if title}<div class="title">{title}</div>{/if}
    {#each items as it}
      <button role="menuitem" class:danger={it.danger} onclick={() => pick(it)}>
        {#if it.icon}<Icon name={it.icon} size={17} />{/if}
        <span>{it.label}</span>
      </button>
    {/each}
    {#if !media.desktop}
      <button class="cancel" onclick={onclose}>Cancel</button>
    {/if}
  </div>
</div>

<style>
  .layer { position: fixed; inset: 0; z-index: 65; }
  .scrim { position: absolute; inset: 0; }
  .menu {
    position: absolute; min-width: 200px; padding: 5px; display: flex; flex-direction: column;
    background: var(--bg-elev); border: 1px solid var(--border); border-radius: var(--radius-m); box-shadow: var(--shadow);
    transform-origin: top left;
  }
  .title { padding: 6px 10px 6px; font-size: 12px; font-weight: 600; color: var(--fg-faint); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 260px; }
  button {
    display: flex; align-items: center; gap: 10px; padding: 7px 10px; border-radius: var(--radius-s);
    font-size: 14px; text-align: left; color: var(--fg);
  }
  button :global(.icon) { color: var(--fg-muted); }
  button:hover { background: var(--bg-hover); }
  button.danger, button.danger :global(.icon) { color: var(--accent); }

  .sheet .scrim { background: rgba(0, 0, 0, .38); }
  .sheet .menu {
    left: 8px; right: 8px; bottom: calc(8px + var(--safe-bottom)); top: auto; padding: 6px;
    border-radius: var(--radius-l);
  }
  .sheet .title { text-align: center; max-width: none; padding: 10px; }
  .sheet button { min-height: 50px; font-size: 16px; padding: 0 14px; }
  .sheet .cancel { justify-content: center; font-weight: 600; margin-top: 4px; border-top: 1px solid var(--border); border-radius: 0 0 var(--radius-m) var(--radius-m); }
</style>
