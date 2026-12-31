<script lang="ts">
  // The RSS reader: article list + reading pane (desktop) or pushed article view (mobile).
  import { untrack } from "svelte";
  import { cubicOut } from "svelte/easing";
  import ArticleList from "./ArticleList.svelte";
  import ArticleView from "./ArticleView.svelte";
  import Icon from "../common/Icon.svelte";
  import { nav, dataVersion } from "../../lib/nav.svelte";
  import { media, confirmState } from "../../lib/ui.svelte";
  import { isTyping } from "../../lib/util";
  import {
    view, articles, feeds, feedUI, loadArticles, refresh, step, setRead, setStarred,
  } from "../../lib/feeds.svelte";
  import { openUrl } from "@tauri-apps/plugin-opener";

  // Reload the list whenever its query (or the data) changes.
  $effect(() => {
    view.source; view.filter; view.search; dataVersion.n; articles.version;
    untrack(() => loadArticles(true));
  });

  const selected = $derived(articles.items.find((a) => a.id === view.selectedId));

  // ---- keyboard shortcuts (desktop) ----
  let reader: ArticleView | undefined = $state();
  function onkeydown(e: KeyboardEvent) {
    if (nav.section !== "feeds" || nav.openBook || isTyping(e)) return;
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (feedUI.addOpen || feedUI.edit || feedUI.renameFolder || feedUI.menu || feedUI.folderMenu || confirmState.req) return;
    const a = selected;
    switch (e.key) {
      case "F2":
        if (view.source.kind !== "folder") return;
        feedUI.renameFolder = { name: view.source.name };
        break;
      case "j": case "ArrowDown": if (e.key === "ArrowDown" && !media.desktop) return; step(1); break;
      case "k": case "ArrowUp": if (e.key === "ArrowUp" && !media.desktop) return; step(-1); break;
      case "s": if (a) setStarred(a.id, !a.starred); break;
      case "m": if (a) setRead(a.id, a.feed_id, !a.read); break;
      case "o": case "Enter": if (a?.link) openUrl(a.link).catch(() => window.open(a.link, "_blank")); break;
      case "r": refresh(); break;
      case " ": if (!reader) return; reader.scrollBy((e.shiftKey ? -1 : 1) * window.innerHeight * 0.75); break;
      case "Escape": if (!media.desktop && view.selectedId) close(); else return; break;
      default: return;
    }
    e.preventDefault();
  }

  // ---- mobile push view: history integration (Android back), swipe back ----
  let pushed = false;
  $effect(() => {
    const open = !!view.selectedId && !media.desktop;
    untrack(() => {
      if (open && !pushed) {
        history.pushState({ lecternArticle: true }, "");
        pushed = true;
      } else if (!open && pushed) {
        pushed = false;
        if (history.state?.lecternArticle) history.back();
      }
    });
  });
  function onpopstate() {
    if (pushed) {
      pushed = false;
      view.selectedId = null;
    }
  }
  function close() {
    view.selectedId = null;
  }

  let dx = $state(0);
  let dragging = $state(false);
  let sx = 0, sy = 0, locked: "h" | "v" | null = null;
  function tStart(e: TouchEvent) {
    const t = e.touches[0];
    sx = t.clientX; sy = t.clientY; locked = null; dx = 0;
    // Don't hijack swipes inside horizontally scrollable content.
    const el = (e.target as HTMLElement).closest("pre, table, iframe");
    if (el) locked = "v";
  }
  function tMove(e: TouchEvent) {
    if (locked === "v") return;
    const t = e.touches[0];
    const ddx = t.clientX - sx, ddy = t.clientY - sy;
    if (!locked) {
      if (Math.abs(ddx) < 10 && Math.abs(ddy) < 10) return;
      locked = Math.abs(ddx) > Math.abs(ddy) * 1.2 && ddx > 0 ? "h" : "v";
      if (locked === "v") return;
    }
    dragging = true;
    dx = Math.max(0, ddx);
  }
  function tEnd() {
    if (dragging && dx > Math.min(110, window.innerWidth * 0.28)) close();
    dragging = false;
    dx = 0;
    locked = null;
  }

  function push(node: Element) {
    return { duration: 300, easing: cubicOut, css: (t: number) => `transform: translateX(${(1 - t) * 100}%)` };
  }
</script>

<svelte:window {onkeydown} {onpopstate} />

{#if media.desktop}
  <div class="split">
    <div class="pane-list"><ArticleList /></div>
    <div class="pane-article">
      {#if view.selectedId}
        <ArticleView id={view.selectedId} bind:this={reader} />
      {:else}
        <div class="placeholder">
          {#if feeds.loaded && feeds.list.length > 0}
            <Icon name="book" size={40} stroke={1.4} />
            <p>Select an article to start reading</p>
            <div class="keys">
              <span><kbd class="kbd">j</kbd><kbd class="kbd">k</kbd> next / previous</span>
              <span><kbd class="kbd">s</kbd> star</span>
              <span><kbd class="kbd">m</kbd> read / unread</span>
              <span><kbd class="kbd">o</kbd> open original</span>
              <span><kbd class="kbd">r</kbd> refresh</span>
            </div>
          {/if}
        </div>
      {/if}
    </div>
  </div>
{:else}
  <div class="mobile-list"><ArticleList /></div>
  {#if view.selectedId}
    <div
      class="pushed"
      class:dragging
      style:transform={dx ? `translateX(${dx}px)` : null}
      transition:push
      ontouchstart={tStart}
      ontouchmove={tMove}
      ontouchend={tEnd}
      ontouchcancel={tEnd}
      role="presentation"
    >
      <ArticleView id={view.selectedId} onback={close} bind:this={reader} />
    </div>
  {/if}
{/if}

<style>
  .split { display: grid; grid-template-columns: var(--list-w) 1fr; height: 100%; min-height: 0; }
  .pane-list { min-width: 0; min-height: 0; border-right: 1px solid var(--border); }
  .pane-article { min-width: 0; min-height: 0; background: var(--bg-elev); }
  .placeholder {
    height: 100%; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 12px;
    color: var(--fg-faint); padding: 24px; text-align: center;
  }
  .placeholder p { margin: 0; color: var(--fg-muted); font-size: 15px; }
  .keys { display: flex; flex-wrap: wrap; justify-content: center; gap: 8px 18px; max-width: 420px; margin-top: 10px; font-size: 12.5px; }
  .keys span { display: inline-flex; align-items: center; gap: 4px; }
  .mobile-list { height: 100%; min-height: 0; }
  .pushed {
    position: fixed; inset: 0; z-index: 30; background: var(--bg-elev); box-shadow: -1px 0 0 var(--border);
    transition: transform .25s var(--ease); will-change: transform;
  }
  .pushed.dragging { transition: none; }
</style>
