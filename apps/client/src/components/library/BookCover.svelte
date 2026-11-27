<script lang="ts">
  import type { Book } from "../../lib/api";
  import Icon from "../common/Icon.svelte";
  import { coverColors, displayTitle } from "./util";

  let { book, showCloud = true }: { book: Book; showCloud?: boolean } = $props();

  const colors = $derived(coverColors(book.id));
  const title = $derived(displayTitle(book));
  let failed = $state(false);
  $effect(() => { book.cover; failed = false; });
</script>

<div class="cover" class:generated={!book.cover || failed}>
  {#if book.cover && !failed}
    <img src={book.cover} alt="" loading="lazy" decoding="async" draggable="false" onerror={() => (failed = true)} />
  {:else}
    <div
      class="gen v{colors.variant}"
      style:--c-bg={colors.bg}
      style:--c-bg2={colors.bg2}
      style:--c-fg={colors.fg}
      style:--c-rule={colors.rule}>
      <div class="gen-inner">
        <span class="rule"></span>
        <span class="gtitle">{title}</span>
        {#if book.author}<span class="gauthor">{book.author}</span>{/if}
      </div>
      <span class="gkind">{book.kind}</span>
    </div>
  {/if}
  <span class="spine" aria-hidden="true"></span>
  {#if showCloud && book.scope === "local"}
    <span class="cloud" title="Kept on this device only"><Icon name="device" size={14} stroke={2} /></span>
  {:else if showCloud && !book.local}
    <span class="cloud" title="Not downloaded on this device"><Icon name="cloud-download" size={14} stroke={2} /></span>
  {/if}
</div>

<style>
  .cover {
    position: relative; width: 100%; aspect-ratio: 2 / 3;
    border-radius: var(--radius-s); overflow: hidden;
    background: var(--bg-sunken);
    container-type: inline-size;
    -webkit-touch-callout: none;
  }
  img { width: 100%; height: 100%; object-fit: cover; display: block; -webkit-user-drag: none; }
  /* Flat cover: no spine shading, just a hairline edge so pale covers don't melt into the page. */
  .spine {
    position: absolute; inset: 0; pointer-events: none;
    border-radius: inherit;
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--fg) 10%, transparent);
  }
  .gen {
    position: absolute; inset: 0; color: var(--c-fg);
    background: linear-gradient(165deg, var(--c-bg), var(--c-bg2));
    display: flex; flex-direction: column;
  }
  .gen.v1 { background: radial-gradient(120% 90% at 20% 0%, var(--c-bg), var(--c-bg2)); }
  .gen.v2::after {
    content: ""; position: absolute; inset: 6cqi; border: 1px solid color-mix(in srgb, var(--c-rule) 55%, transparent);
    border-radius: var(--radius-s); pointer-events: none;
  }
  .gen-inner {
    flex: 1; display: flex; flex-direction: column; justify-content: center; gap: 5cqi;
    padding: 14cqi 12cqi 16cqi; text-align: left; min-height: 0;
  }
  .rule { width: 22cqi; height: 1.6cqi; min-height: 2px; background: var(--c-rule); border-radius: var(--radius-s); }
  .gtitle {
    font-family: var(--font-read); font-weight: 600; font-size: 11.5cqi; line-height: 1.12;
    letter-spacing: -.01em; overflow-wrap: anywhere;
    display: -webkit-box; -webkit-line-clamp: 5; line-clamp: 5; -webkit-box-orient: vertical; overflow: hidden;
  }
  .gauthor {
    font-size: 6.4cqi; letter-spacing: .08em; text-transform: uppercase; opacity: .78; font-weight: 500;
    display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden;
  }
  .gkind {
    position: absolute; bottom: 7cqi; right: 9cqi; font-size: 5.5cqi; letter-spacing: .14em;
    text-transform: uppercase; opacity: .55; font-weight: 600;
  }
  .cloud {
    position: absolute; top: 6px; left: 8px; width: 24px; height: 24px; border-radius: var(--radius-s);
    display: grid; place-items: center; color: #fff;
    background: rgba(20,20,20,.5); backdrop-filter: blur(8px); -webkit-backdrop-filter: blur(8px);
  }
</style>
