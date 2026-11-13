<script lang="ts">
  // Feed navigation for the sidebar / mobile drawer: smart views + folders + feeds.
  import Icon from "../common/Icon.svelte";
  import Favicon from "../common/Favicon.svelte";
  import { longpress } from "../../lib/actions";
  import { nav } from "../../lib/nav.svelte";
  import { feeds, view, feedUI, groupFeeds, selectSource, type Filter } from "../../lib/feeds.svelte";
  import type { Feed } from "../../lib/api";

  const groups = $derived(groupFeeds(feeds.list));

  let collapsed = $state<Record<string, boolean>>(JSON.parse(localStorage.getItem("feeds.collapsed") || "{}"));
  function toggle(name: string) {
    collapsed[name] = !collapsed[name];
    localStorage.setItem("feeds.collapsed", JSON.stringify(collapsed));
  }

  const inFeeds = $derived(nav.section === "feeds");
  const smartActive = (f: Filter) => inFeeds && view.source.kind === "all" && view.filter === f;
  const feedActive = (id: string) => inFeeds && view.source.kind === "feed" && view.source.id === id;
  const folderActive = (name: string) => inFeeds && view.source.kind === "folder" && view.source.name === name;

  function menu(feed: Feed, x: number, y: number) {
    feedUI.menu = { feed, x, y };
  }
  function openFeedMenu(e: MouseEvent, feed: Feed) {
    e.stopPropagation();
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    menu(feed, r.left, r.bottom + 4);
  }
  const fmt = (n: number) => (n > 999 ? "999+" : String(n));
</script>

<div class="nav">
  <div class="smart">
    <button class="item" class:active={smartActive("all")} onclick={() => selectSource({ kind: "all" }, "all")}>
      <span class="ic"><Icon name="layers" size={18} /></span>
      <span class="label">All Articles</span>
    </button>
    <button class="item" class:active={smartActive("unread")} onclick={() => selectSource({ kind: "all" }, "unread")}>
      <span class="ic"><Icon name="inbox" size={18} /></span>
      <span class="label">Unread</span>
      {#if feeds.allUnread}<span class="count">{fmt(feeds.allUnread)}</span>{/if}
    </button>
    <button class="item" class:active={smartActive("starred")} onclick={() => selectSource({ kind: "all" }, "starred")}>
      <span class="ic"><Icon name="star" size={18} /></span>
      <span class="label">Starred</span>
      {#if feeds.starred}<span class="count">{fmt(feeds.starred)}</span>{/if}
    </button>
  </div>

  <div class="heading">
    <span>Subscriptions</span>
    <button class="icon-btn small" onclick={() => (feedUI.addOpen = true)} aria-label="Add feed" title="Add feed">
      <Icon name="plus" size={16} />
    </button>
  </div>

  {#if feeds.loaded && feeds.list.length === 0}
    <button class="empty" onclick={() => (feedUI.addOpen = true)}>
      <Icon name="rss" size={16} /> Add your first feed
    </button>
  {:else if !feeds.loaded}
    {#each [70, 55, 80, 60] as w}
      <div class="item ghost"><span class="skeleton" style="width:16px;height:16px"></span><span class="skeleton" style="width:{w}%;height:10px"></span></div>
    {/each}
  {/if}

  {#each groups as g (g.name)}
    {#if g.name}
      <div class="folder">
        <button class="item" class:active={folderActive(g.name)} onclick={() => selectSource({ kind: "folder", name: g.name })}>
          <span
            class="chev"
            class:closed={collapsed[g.name]}
            role="button"
            tabindex="-1"
            aria-label={collapsed[g.name] ? "Expand folder" : "Collapse folder"}
            onclick={(e) => { e.stopPropagation(); toggle(g.name); }}
            onkeydown={() => {}}
          ><Icon name="chevron-down" size={14} stroke={2.2} /></span>
          <span class="ic"><Icon name="folder" size={17} /></span>
          <span class="label">{g.name}</span>
          {#if g.unread}<span class="count">{fmt(g.unread)}</span>{/if}
        </button>
        {#if !collapsed[g.name]}
          <div class="children">
            {#each g.feeds as f (f.id)}{@render feedRow(f)}{/each}
          </div>
        {/if}
      </div>
    {:else}
      {#each g.feeds as f (f.id)}{@render feedRow(f)}{/each}
    {/if}
  {/each}
</div>

{#snippet feedRow(f: Feed)}
  <div class="row" use:longpress={(x, y) => menu(f, x, y)}>
    <button class="item" class:active={feedActive(f.id)} onclick={() => selectSource({ kind: "feed", id: f.id })} title={f.last_error ? `Last update failed: ${f.last_error}` : f.title}>
      <span class="ic"><Favicon siteUrl={f.site_url} url={f.url} title={f.title} size={16} /></span>
      <span class="label">{f.title || f.url}</span>
      {#if f.scope === "local"}<span class="local" title="Kept on this device only"><Icon name="device" size={13} /></span>{/if}
      {#if f.last_error}<span class="err"><Icon name="alert" size={13} /></span>{/if}
      {#if f.unread}<span class="count">{fmt(f.unread)}</span>{/if}
    </button>
    <button class="more icon-btn small" onclick={(e) => openFeedMenu(e, f)} aria-label="Feed actions"><Icon name="more" size={16} /></button>
  </div>
{/snippet}

<style>
  .nav { display: flex; flex-direction: column; gap: 1px; }
  .smart { display: flex; flex-direction: column; gap: 1px; margin-bottom: 10px; }
  .heading {
    display: flex; align-items: center; justify-content: space-between; padding: 8px 6px 4px 10px;
    font-size: 11.5px; font-weight: 650; letter-spacing: .06em; text-transform: uppercase; color: var(--fg-faint);
  }
  .icon-btn.small { width: 26px; height: 26px; }
  .item {
    position: relative; display: flex; align-items: center; gap: 10px; width: 100%; min-height: 32px; padding: 0 10px;
    border-radius: var(--radius-s); text-align: left; color: var(--fg); font-size: 14px;
    transition: background .12s;
  }
  .item:hover { background: var(--bg-hover); }
  .item.active { background: var(--accent-soft); color: var(--fg); }
  .item.active .ic, .item.active .count { color: var(--accent); }
  .item.ghost { pointer-events: none; }
  .ic { display: grid; place-items: center; width: 18px; color: var(--fg-muted); flex: none; }
  .label { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .local { flex: none; display: inline-flex; color: var(--fg-faint); }
  .count { font-size: 12px; font-weight: 550; color: var(--fg-faint); font-variant-numeric: tabular-nums; }
  .err { color: var(--accent); opacity: .8; display: grid; }
  .chev {
    position: absolute; left: -2px; width: 16px; height: 100%; display: grid; place-items: center; color: var(--fg-faint);
    transition: transform .18s var(--ease);
  }
  .chev.closed { transform: rotate(-90deg); }
  .folder > .item { padding-left: 14px; }
  .children { padding-left: 14px; display: flex; flex-direction: column; gap: 1px; }
  .row { position: relative; }
  .more { position: absolute; right: 4px; top: 50%; translate: 0 -50%; opacity: 0; pointer-events: none; background: var(--bg-elev); }
  @media (hover: hover) {
    .row:hover .more { opacity: 1; pointer-events: auto; }
    .row:hover .count { visibility: hidden; }
  }
  .empty {
    display: flex; align-items: center; gap: 8px; margin: 4px 6px; padding: 10px 12px; border-radius: var(--radius-m);
    border: 1px dashed var(--border); color: var(--fg-muted); font-size: 13.5px;
  }
  .empty:hover { color: var(--accent); border-color: var(--accent); }
  @media (pointer: coarse) {
    .item { min-height: 44px; font-size: 15.5px; }
  }
</style>
