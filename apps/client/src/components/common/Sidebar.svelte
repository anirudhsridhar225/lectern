<script lang="ts">
  // Sidebar content shared by the desktop sidebar and the mobile drawer.
  import Icon from "./Icon.svelte";
  import FeedNav from "../feeds/FeedNav.svelte";
  import { nav, type Section } from "../../lib/nav.svelte";
  import { feeds, refresh } from "../../lib/feeds.svelte";

  function go(s: Section) {
    nav.section = s;
    nav.drawerOpen = false;
  }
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

  <div class="scroll body">
    <FeedNav />
  </div>

  <footer>
    <button class="item" class:active={nav.section === "library"} onclick={() => go("library")}>
      <Icon name="library" size={18} /> <span>Library</span>
    </button>
    <button class="item" class:active={nav.section === "settings"} onclick={() => go("settings")}>
      <Icon name="settings" size={18} /> <span>Settings</span>
    </button>
  </footer>
</div>

<style>
  .side { display: flex; flex-direction: column; height: 100%; min-height: 0; }
  header { display: flex; align-items: center; justify-content: space-between; padding: 14px 10px 10px 16px; }
  .brand { display: flex; align-items: center; gap: 10px; font-weight: 700; font-size: 17px; letter-spacing: -.02em; }
  .logo {
    display: grid; place-items: center; width: 28px; height: 28px; border-radius: 8px;
    background: var(--accent); color: var(--accent-fg); box-shadow: 0 1px 2px rgba(0,0,0,.12);
  }
  .body { flex: 1; min-height: 0; padding: 4px 8px 16px; }
  footer { display: flex; flex-direction: column; gap: 1px; padding: 8px; border-top: 1px solid var(--border); }
  .item {
    display: flex; align-items: center; gap: 10px; min-height: 34px; padding: 0 10px; border-radius: var(--radius-s);
    font-size: 14px; color: var(--fg); transition: background .12s;
  }
  .item :global(.icon) { color: var(--fg-muted); }
  .item:hover { background: var(--bg-hover); }
  .item.active { background: var(--accent-soft); }
  .item.active :global(.icon) { color: var(--accent); }
  @media (pointer: coarse) { .item { min-height: 44px; font-size: 15.5px; } }
</style>
