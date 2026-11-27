<script lang="ts">
  import TocList from "./TocList.svelte";
  import type { TocItem } from "./toc";

  let {
    items,
    current = "",
    depth = 0,
    onselect,
  }: { items: TocItem[]; current?: string; depth?: number; onselect: (item: TocItem) => void } = $props();
</script>

<ul class:root={depth === 0}>
  {#each items as it (it.id)}
    <li>
      <button
        class="item"
        class:current={it.id === current}
        style:padding-left="{20 + depth * 16}px"
        data-toc-current={it.id === current ? "" : undefined}
        onclick={() => onselect(it)}>
        <span>{it.label}</span>
      </button>
      {#if it.children.length}
        <TocList items={it.children} {current} depth={depth + 1} {onselect} />
      {/if}
    </li>
  {/each}
</ul>

<style>
  ul { list-style: none; margin: 0; padding: 0; }
  ul.root { padding: 4px 0 16px; }
  .item {
    display: flex; align-items: center; width: 100%; min-height: 44px; padding: 8px 20px; text-align: left;
    font-size: 15px; line-height: 1.35; color: var(--fg); position: relative;
  }
  .item span { overflow-wrap: anywhere; }
  .item:hover { background: var(--bg-hover); }
  .item.current { color: var(--accent); font-weight: 600; background: var(--accent-soft); }
  .item.current::before {
    content: ""; position: absolute; left: 8px; top: 50%; width: 4px; height: 4px; margin-top: -2px;
    border-radius: var(--radius-s); background: var(--accent);
  }
  ul:not(.root) .item { font-size: 14px; color: var(--fg-muted); }
  ul:not(.root) .item.current { color: var(--accent); }
</style>
