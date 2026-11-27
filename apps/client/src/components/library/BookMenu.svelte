<script lang="ts">
  import type { Book } from "../../lib/api";
  import BookCover from "./BookCover.svelte";
  import Icon from "../common/Icon.svelte";
  import { displayTitle, type MenuItem } from "./util";

  let {
    book,
    x,
    y,
    items,
    onclose,
  }: { book: Book; x: number; y: number; items: MenuItem[]; onclose: () => void } = $props();

  // Bottom action sheet on phones / touch, floating popover on desktop.
  const sheet =
    window.matchMedia("(pointer: coarse)").matches || window.innerWidth < 600;

  let w = $state(0);
  let h = $state(0);
  const left = $derived(Math.max(8, Math.min(x, window.innerWidth - w - 8)));
  const top = $derived(y + h + 8 > window.innerHeight ? Math.max(8, y - h) : y);

  function run(it: MenuItem) {
    onclose();
    it.action();
  }
  function onkey(e: KeyboardEvent) {
    if (e.key === "Escape") onclose();
  }
</script>

<svelte:window onkeydown={onkey} onresize={onclose} />

<div
  class="backdrop"
  class:dim={sheet}
  role="presentation"
  onclick={onclose}
  oncontextmenu={(e) => { e.preventDefault(); onclose(); }}></div>

{#if sheet}
  <div class="sheet" role="menu">
    <div class="sheet-head">
      <div class="mini"><BookCover {book} showCloud={false} /></div>
      <div class="sheet-titles">
        <div class="st">{displayTitle(book)}</div>
        {#if book.author}<div class="sa">{book.author}</div>{/if}
      </div>
    </div>
    <div class="sheet-items">
      {#each items as it}
        <button role="menuitem" class="sitem" class:danger={it.danger} onclick={() => run(it)}>
          <span>{it.label}</span><Icon name={it.icon} />
        </button>
      {/each}
    </div>
    <button class="cancel" onclick={onclose}>Cancel</button>
  </div>
{:else}
  <div
    class="pop"
    role="menu"
    style:left="{left}px"
    style:top="{top}px"
    bind:clientWidth={w}
    bind:clientHeight={h}>
    {#each items as it}
      <button role="menuitem" class="pitem" class:danger={it.danger} onclick={() => run(it)}>
        <Icon name={it.icon} size={17} /><span>{it.label}</span>
      </button>
    {/each}
  </div>
{/if}

<style>
  .backdrop { position: fixed; inset: 0; z-index: 80; }
  .backdrop.dim { background: rgba(0,0,0,.32); animation: fade .2s var(--ease); }
  .pop {
    position: fixed; z-index: 81; min-width: 196px; padding: 5px;
    background: var(--bg-elev); border: 1px solid var(--border); border-radius: var(--radius-m);
    box-shadow: var(--shadow);
    animation: pop .14s var(--ease); transform-origin: top left;
  }
  .pitem {
    display: flex; align-items: center; gap: 10px; width: 100%; padding: 8px 10px;
    border-radius: var(--radius-s); text-align: left; font-size: 14px;
  }
  .pitem:hover, .pitem:focus-visible { background: var(--bg-hover); outline: none; }
  .danger { color: var(--danger); }
  .sheet {
    position: fixed; z-index: 81; left: 8px; right: 8px; bottom: calc(8px + var(--safe-bottom));
    display: flex; flex-direction: column; gap: 8px; animation: up .26s var(--ease);
    max-width: 520px; margin: 0 auto;
  }
  .sheet-head, .sheet-items {
    background: var(--bg-elev); border-radius: var(--radius-l); border: 1px solid var(--border); overflow: hidden;
  }
  .sheet-head { display: flex; gap: 12px; align-items: center; padding: 12px 14px; border-radius: var(--radius-l) var(--radius-l) 0 0; margin-bottom: -8px; border-bottom: 0; }
  .sheet-items { border-radius: 0 0 var(--radius-l) var(--radius-l); }
  .mini { width: 40px; flex: none; }
  .sheet-titles { min-width: 0; }
  .st { font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sa { color: var(--fg-muted); font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sitem {
    display: flex; align-items: center; justify-content: space-between; width: 100%;
    min-height: 52px; padding: 0 18px; font-size: 16px; border-top: 1px solid var(--border);
  }
  .sitem:active { background: var(--bg-hover); }
  .cancel {
    min-height: 52px; border-radius: var(--radius-l); background: var(--bg-elev); font-weight: 600; font-size: 16px;
    border: 1px solid var(--border);
  }
  .cancel:active { background: var(--bg-sunken); }
  @keyframes fade { from { opacity: 0; } }
  @keyframes pop { from { opacity: 0; transform: scale(.96); } }
  @keyframes up { from { transform: translateY(110%); } }
</style>
