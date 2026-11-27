<script lang="ts">
  // Sidebar content shared by the desktop sidebar and the mobile drawer.
  import Icon from "./Icon.svelte";
  import FeedNav from "../feeds/FeedNav.svelte";
  import { nav, type Section } from "../../lib/nav.svelte";
  import { feeds, refresh, selectSource, view } from "../../lib/feeds.svelte";

  function go(s: Section) {
    nav.section = s;
    nav.drawerOpen = false;
  }

  // Feeds again while already in Feeds: back to every subscription (All Articles used to be
  // its own entry here; Unread, All and Starred are tabs above the list).
  function goFeeds() {
    if (nav.section === "feeds") selectSource({ kind: "all" });
    else go("feeds");
  }
  const fmt = (n: number) => (n > 999 ? "999+" : String(n));
</script>

<div class="side">
  <header>
    <div class="brand">
      <span class="logo"><Icon name="book" size={16} stroke={2} /></span>
      <span>Lectern</span>
    </div>
    <button class="icon-btn" onclick={() => refresh()} disabled={feeds.refreshing} aria-label="Refresh feeds" title="Refresh feeds (r)">
      <Icon name="refresh" size={17} class={feeds.refreshing ? "spin" : ""} />
    </button>
  </header>

  <nav class="sections" aria-label="Sections">
    <button class="item" class:active={nav.section === "feeds" && view.source.kind === "all"} aria-current={nav.section === "feeds" ? "page" : undefined} onclick={goFeeds}>
      <Icon name="rss" size={18} /> <span class="label">Feeds</span>
      {#if feeds.allUnread}<span class="count" title="Unread articles">{fmt(feeds.allUnread)}</span>{/if}
    </button>
    <button class="item" class:active={nav.section === "library"} aria-current={nav.section === "library" ? "page" : undefined} onclick={() => go("library")}>
      <Icon name="library" size={18} /> <span class="label">Library</span>
    </button>
  </nav>

  <div class="scroll body">
    <FeedNav />
  </div>

  <footer>
    <button class="item" class:active={nav.section === "settings"} aria-current={nav.section === "settings" ? "page" : undefined} onclick={() => go("settings")}>
      <Icon name="settings" size={18} /> <span class="label">Settings</span>
    </button>
  </footer>
</div>

<style>
  .side { display: flex; flex-direction: column; height: 100%; min-height: 0; }
  header { display: flex; align-items: center; justify-content: space-between; padding: 14px 10px 10px 16px; }
  .brand { display: flex; align-items: center; gap: 10px; font-weight: 700; font-size: 17px; letter-spacing: -.02em; }
  .logo {
    display: grid; place-items: center; width: 28px; height: 28px; border-radius: var(--radius-m);
    background: var(--accent); color: var(--accent-fg);
  }
  .sections { display: flex; flex-direction: column; gap: 1px; padding: 0 8px 8px; }
  .body { flex: 1; min-height: 0; padding: 4px 8px 16px; border-top: 1px solid var(--border); }
  footer { display: flex; flex-direction: column; gap: 1px; padding: 8px; border-top: 1px solid var(--border); }
  .item {
    display: flex; align-items: center; gap: 10px; min-height: 34px; padding: 0 10px; border-radius: var(--radius-s);
    font-size: 14px; color: var(--fg); transition: background .12s;
  }
  .item :global(.icon) { color: var(--fg-muted); }
  .item:hover { background: var(--bg-hover); }
  .item.active { background: var(--accent-soft); box-shadow: inset 2px 0 0 var(--accent); }
  .item.active :global(.icon), .item.active .count { color: var(--accent); }
  .label { flex: 1; min-width: 0; text-align: left; }
  .count { font-size: 12px; font-weight: 550; color: var(--fg-faint); font-variant-numeric: tabular-nums; }
  @media (pointer: coarse) { .item { min-height: 44px; font-size: 15.5px; } }
</style>
