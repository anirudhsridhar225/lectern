<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { fade } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import "./components/common/ui.css";
  import Icon from "./components/common/Icon.svelte";
  import type { IconName } from "./components/common/icons";
  import Sidebar from "./components/common/Sidebar.svelte";
  import Overlays from "./components/common/Overlays.svelte";
  import FeedsView from "./components/feeds/FeedsView.svelte";
  import FeedDialogs from "./components/feeds/FeedDialogs.svelte";
  import SettingsView from "./components/settings/SettingsView.svelte";
  import LibraryView from "./components/library/LibraryView.svelte";
  import ReaderHost from "./components/readers/ReaderHost.svelte";
  import { nav, applyTheme, dataVersion, type Section } from "./lib/nav.svelte";
  import { media, modals } from "./lib/ui.svelte";
  import { feeds, loadFeeds, refresh, view } from "./lib/feeds.svelte";
  import { startSync, stopSync } from "./lib/sync";
  import KeyringGate from "./components/common/KeyringGate.svelte";
  import { api, type SecretStoreStatus } from "./lib/api";

  // Linux without a running keyring: block the app (see src-tauri/src/secrets.rs).
  let keyring = $state<SecretStoreStatus | null>(null);
  let started = false;

  function start() {
    keyring = null;
    if (started) return;
    started = true;
    loadFeeds();
    refresh(undefined, true);
    // Listens for results only; syncing is up to the user (Settings → Devices → Sync now).
    startSync();
  }

  onMount(() => {
    applyTheme();
    const scheme = window.matchMedia("(prefers-color-scheme: dark)");
    const onScheme = () => nav.theme === "system" && applyTheme();
    scheme.addEventListener("change", onScheme);

    api.secretStoreStatus().then(
      (s) => (s.available ? start() : (keyring = s)),
      () => start(),
    );

    return () => {
      scheme.removeEventListener("change", onScheme);
      if (started) stopSync();
    };
  });

  // Android back button / browser back: Tauri maps the hardware back button to
  // history.back(), so keep one history entry per open layer (drawer, reader,
  // pushed article) and close the topmost layer on popstate.
  let histDepth = 0;
  let skipPop = false;
  const openLayers = () =>
    (nav.drawerOpen ? 1 : 0) + (nav.openBook ? 1 : 0) + (view.selectedId && !media.desktop ? 1 : 0);
  $effect(() => {
    const layers = openLayers();
    untrack(() => {
      while (histDepth < layers) history.pushState({ lectern: ++histDepth }, "");
      if (histDepth > layers && !skipPop) {
        // A layer was closed from the UI: drop its stale history entries silently.
        skipPop = true;
        history.go(layers - histDepth);
      }
    });
  });
  onMount(() => {
    const onPop = (e: PopStateEvent) => {
      histDepth = e.state?.lectern ?? 0;
      if (skipPop) { skipPop = false; return; }
      if (nav.drawerOpen) nav.drawerOpen = false;
      else if (nav.openBook) nav.openBook = null;
      else if (view.selectedId) view.selectedId = null;
    };
    window.addEventListener("popstate", onPop);
    return () => window.removeEventListener("popstate", onPop);
  });

  // Reload feed list/counts after a sync pulled changes.
  $effect(() => {
    if (dataVersion.n > 0) untrack(() => loadFeeds());
  });

  // Close the drawer when switching to desktop.
  $effect(() => {
    if (media.desktop) untrack(() => (nav.drawerOpen = false));
  });

  const tabs: { id: Section; label: string; icon: IconName }[] = [
    { id: "feeds", label: "Feeds", icon: "rss" },
    { id: "library", label: "Library", icon: "library" },
    { id: "settings", label: "Settings", icon: "settings" },
  ];
  const titles: Record<Section, string> = { feeds: "Feeds", library: "Library", settings: "Settings" };

  // ---- drawer swipe-to-close ----
  let dragX = $state(0);
  let dragging = $state(false);
  let sx = 0, sy = 0, lock: "h" | "v" | null = null;
  function dStart(e: TouchEvent) {
    sx = e.touches[0].clientX; sy = e.touches[0].clientY; lock = null;
  }
  function dMove(e: TouchEvent) {
    const ddx = e.touches[0].clientX - sx, ddy = e.touches[0].clientY - sy;
    if (!lock) {
      if (Math.abs(ddx) < 8 && Math.abs(ddy) < 8) return;
      lock = Math.abs(ddx) > Math.abs(ddy) ? "h" : "v";
    }
    if (lock !== "h") return;
    dragging = true;
    dragX = Math.min(0, ddx);
  }
  function dEnd() {
    if (dragging && dragX < -70) nav.drawerOpen = false;
    dragging = false;
    dragX = 0;
  }
  function slideIn(node: Element) {
    return { duration: 260, easing: cubicOut, css: (t: number) => `transform: translateX(${(t - 1) * 100}%)` };
  }
</script>

<div class="app" class:desktop={media.desktop} class:mobile={!media.desktop} class:modal={modals.open > 0} inert={!!keyring}>
  {#if media.desktop}
    <aside class="sidebar"><Sidebar /></aside>
  {/if}

  <main>
    <!-- Feeds stays mounted so scroll position & state survive tab switches. -->
    <div class="section" hidden={nav.section !== "feeds"}><FeedsView /></div>
    {#if nav.section !== "feeds"}
      <div class="section col">
        {#if !media.desktop && nav.section !== "library"}
          <!-- LibraryView draws its own header (with a drawer button on narrow screens). -->
          <header class="topbar">
            <button class="icon-btn" onclick={() => (nav.drawerOpen = true)} aria-label="Open navigation"><Icon name="menu" /></button>
            <h1>{titles[nav.section]}</h1>
          </header>
        {/if}
        <div class="fill">
          {#if nav.section === "library"}
            <LibraryView />
          {:else if nav.section === "settings"}
            <SettingsView />
          {/if}
        </div>
      </div>
    {/if}
  </main>

  {#if !media.desktop}
    <nav class="tabbar">
      {#each tabs as t}
        <button class:active={nav.section === t.id} onclick={() => { nav.section = t.id; nav.drawerOpen = false; }} aria-label={t.label}>
          <span class="tab-ic">
            <Icon name={t.icon} size={22} stroke={nav.section === t.id ? 2.1 : 1.8} />
            {#if t.id === "feeds" && feeds.allUnread}<span class="badge">{feeds.allUnread > 99 ? "99+" : feeds.allUnread}</span>{/if}
          </span>
          <span>{t.label}</span>
        </button>
      {/each}
    </nav>

    {#if nav.drawerOpen}
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
      <div class="scrim" transition:fade={{ duration: 200 }} onclick={() => (nav.drawerOpen = false)}
        style:opacity={dragging ? 1 + dragX / 320 : null}></div>
      <aside
        class="drawer"
        class:dragging
        style:transform={dragX ? `translateX(${dragX}px)` : null}
        transition:slideIn
        ontouchstart={dStart}
        ontouchmove={dMove}
        ontouchend={dEnd}
        ontouchcancel={dEnd}
      >
        <Sidebar />
      </aside>
    {/if}
  {/if}
</div>

<FeedDialogs />

{#if nav.openBook}
  <div class="reader-layer" transition:fade={{ duration: 180 }}>
    <ReaderHost book={nav.openBook} onclose={() => (nav.openBook = null)} />
  </div>
{/if}

<Overlays />

{#if keyring}
  <KeyringGate status={keyring} onready={start} />
{/if}

<style>
  .app { height: 100%; display: flex; overflow: hidden; }
  .sidebar {
    flex: none; width: var(--sidebar-w); height: 100%; background: var(--bg-sunken); border-right: 1px solid var(--border);
    padding-top: var(--safe-top);
  }
  main { flex: 1; min-width: 0; height: 100%; position: relative; }
  .section { height: 100%; min-height: 0; }
  .section[hidden] { display: none; }
  .col { display: flex; flex-direction: column; }
  .fill { flex: 1; min-height: 0; position: relative; }

  .mobile { flex-direction: column; }
  .mobile main { flex: 1; min-height: 0; height: auto; }
  /* Dialogs opened from a page render inside it, and on iOS the tab bar still drew over their
     sheets whatever the z-indexes said (it has its own backdrop-filter layer). A sheet covers
     that area anyway, so the tab bar steps aside while one is open, as native sheets do. */
  .mobile.modal .tabbar { visibility: hidden; }
  .topbar {
    flex: none; display: flex; align-items: center; gap: 4px; padding: calc(8px + var(--safe-top)) 10px 8px;
    border-bottom: 1px solid var(--border); background: var(--bg);
  }
  .topbar h1 { margin: 0 0 0 6px; font-size: 19px; font-weight: 700; letter-spacing: -.02em; }

  .tabbar {
    flex: none; position: relative; z-index: 20; display: flex; padding-bottom: var(--safe-bottom);
    background: color-mix(in srgb, var(--bg-elev), transparent 6%); backdrop-filter: blur(16px);
    border-top: 1px solid var(--border);
  }
  .tabbar button {
    flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 2px;
    min-height: 56px; font-size: 11px; font-weight: 550; color: var(--fg-faint); transition: color .15s;
  }
  .tabbar button.active { color: var(--accent); }
  .tab-ic { position: relative; }
  .badge {
    position: absolute; top: -5px; left: 14px; min-width: 18px; height: 16px; padding: 0 4px; border-radius: 8px;
    background: var(--accent); color: var(--accent-fg); font-size: 10px; font-weight: 700; line-height: 16px; text-align: center;
    box-shadow: 0 0 0 2px var(--bg-elev);
  }

  .scrim { position: fixed; inset: 0; z-index: 40; background: rgba(0, 0, 0, .4); }
  .drawer {
    position: fixed; z-index: 41; top: 0; bottom: 0; left: 0; width: min(86vw, 320px);
    background: var(--bg-sunken); box-shadow: var(--shadow); padding-top: var(--safe-top); padding-bottom: var(--safe-bottom);
    transition: transform .22s var(--ease);
  }
  .drawer.dragging { transition: none; }

  .reader-layer { position: fixed; inset: 0; z-index: 50; background: var(--bg); }
</style>
