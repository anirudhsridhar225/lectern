<script lang="ts">
  import Icon from "../common/Icon.svelte";
  import ArticleCard from "./ArticleCard.svelte";
  import EmptyFeeds from "./EmptyFeeds.svelte";
  import { nav } from "../../lib/nav.svelte";
  import { media } from "../../lib/ui.svelte";
  import { debounce } from "../../lib/util";
  import {
    feeds, view, articles, feedUI, feedById, sourceTitle, setFilter, refresh, markAllRead, loadArticles, type Filter,
  } from "../../lib/feeds.svelte";

  const title = $derived(sourceTitle(view.source));
  const currentFeed = $derived(view.source.kind === "feed" ? feedById(view.source.id) : undefined);

  // ---- search ----
  let searchText = $state(view.search);
  let searchOpen = $state(!!view.search);
  const pushSearch = debounce((s: string) => (view.search = s), 250);
  function onSearch(e: Event) {
    searchText = (e.currentTarget as HTMLInputElement).value;
    pushSearch(searchText);
  }
  function closeSearch() {
    searchText = "";
    pushSearch.cancel();
    view.search = "";
    searchOpen = false;
  }
  let searchEl: HTMLInputElement | undefined = $state();
  $effect(() => {
    if (searchOpen) searchEl?.focus();
  });

  // ---- infinite scroll ----
  let scroller: HTMLDivElement | undefined = $state();
  let sentinel: HTMLDivElement | undefined = $state();
  $effect(() => {
    if (!sentinel || !scroller) return;
    const io = new IntersectionObserver(
      (es) => es.some((e) => e.isIntersecting) && loadArticles(false),
      { root: scroller, rootMargin: "600px" },
    );
    io.observe(sentinel);
    return () => io.disconnect();
  });

  // Back to top when the list source changes.
  $effect(() => {
    view.source; view.filter; view.search;
    scroller?.scrollTo({ top: 0 });
  });

  // ---- pull to refresh (touch) ----
  let pull = $state(0);
  let startY = -1;
  const THRESHOLD = 64;
  function ptStart(e: TouchEvent) {
    startY = scroller && scroller.scrollTop <= 0 ? e.touches[0].clientY : -1;
  }
  function ptMove(e: TouchEvent) {
    if (startY < 0) return;
    const dy = e.touches[0].clientY - startY;
    pull = dy > 0 ? Math.min(dy * 0.5, 96) : 0;
  }
  function ptEnd() {
    if (pull >= THRESHOLD && !feeds.refreshing) refresh();
    pull = 0;
    startY = -1;
  }

  const tabs: { id: Filter; label: string }[] = [
    { id: "unread", label: "Unread" },
    { id: "all", label: "All" },
    { id: "starred", label: "Starred" },
  ];

  const emptyText = $derived(
    view.search ? { icon: "search" as const, t: "No matches", s: `Nothing found for “${view.search}”.` }
    : view.filter === "unread" ? { icon: "check-circle" as const, t: "All caught up", s: "No unread articles here. Nice." }
    : view.filter === "starred" ? { icon: "star" as const, t: "No starred articles", s: "Star articles to keep them here for later." }
    : { icon: "inbox" as const, t: "No articles yet", s: "Pull to refresh or check back later." },
  );

  function feedMenu(e: MouseEvent) {
    if (!currentFeed) return;
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    feedUI.menu = { feed: currentFeed, x: r.right - 200, y: r.bottom + 4 };
  }
</script>

<div class="list">
  <header>
    <div class="bar">
      {#if !media.desktop}
        <button class="icon-btn" onclick={() => (nav.drawerOpen = true)} aria-label="Open navigation"><Icon name="menu" /></button>
      {/if}
      <h1 title={title}>{title}</h1>
      <div class="actions">
        <button class="icon-btn" class:on={searchOpen} onclick={() => (searchOpen ? closeSearch() : (searchOpen = true))} aria-label="Search" title="Search">
          <Icon name="search" size={18} />
        </button>
        <button class="icon-btn" onclick={markAllRead} aria-label="Mark all as read" title="Mark all as read">
          <Icon name="check-all" size={18} />
        </button>
        {#if media.desktop}
          <button class="icon-btn" onclick={() => refresh()} disabled={feeds.refreshing} aria-label="Refresh" title="Refresh (r)">
            <Icon name="refresh" size={18} class={feeds.refreshing ? "spin" : ""} />
          </button>
        {/if}
        {#if currentFeed}
          <button class="icon-btn" onclick={feedMenu} aria-label="Feed actions" title="Feed actions"><Icon name="more" size={18} /></button>
        {:else}
          <button class="icon-btn" onclick={() => (feedUI.addOpen = true)} aria-label="Add feed" title="Add feed"><Icon name="plus" size={18} /></button>
        {/if}
      </div>
    </div>
    {#if searchOpen}
      <div class="search">
        <Icon name="search" size={16} />
        <input bind:this={searchEl} class="input" type="search" placeholder="Search articles" value={searchText} oninput={onSearch}
          onkeydown={(e) => e.key === "Escape" && closeSearch()} />
        {#if searchText}<button class="clear" onclick={closeSearch} aria-label="Clear search"><Icon name="x" size={14} /></button>{/if}
      </div>
    {/if}
    <div class="seg tabs">
      {#each tabs as t}
        <button class:active={view.filter === t.id} onclick={() => setFilter(t.id)}>{t.label}</button>
      {/each}
    </div>
  </header>

  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="scroll body"
    bind:this={scroller}
    ontouchstart={ptStart}
    ontouchmove={ptMove}
    ontouchend={ptEnd}
    ontouchcancel={ptEnd}
  >
    {#if pull > 0 || (feeds.refreshing && !media.desktop)}
      <div class="ptr" style:height="{feeds.refreshing ? 48 : pull}px">
        <span style:transform="rotate({pull * 4}deg)" style:opacity={feeds.refreshing ? 1 : Math.min(1, pull / THRESHOLD)}>
          <Icon name="refresh" size={20} class={feeds.refreshing ? "spin" : ""} />
        </span>
      </div>
    {/if}

    {#if feeds.loaded && feeds.list.length === 0}
      <EmptyFeeds />
    {:else if articles.items.length === 0 && (articles.loading || !feeds.loaded)}
      {#each Array(7) as _, i}
        <div class="sk">
          <div class="skeleton" style="width:40%;height:10px"></div>
          <div class="skeleton" style="width:{88 - (i % 3) * 12}%;height:14px;margin-top:10px"></div>
          <div class="skeleton" style="width:95%;height:10px;margin-top:10px"></div>
          <div class="skeleton" style="width:70%;height:10px;margin-top:6px"></div>
        </div>
      {/each}
    {:else if articles.error && articles.items.length === 0}
      <div class="empty">
        <Icon name="alert" size={28} />
        <h2>Couldn't load articles</h2>
        <p>{articles.error}</p>
        <button class="btn" onclick={() => loadArticles(true)}>Try again</button>
      </div>
    {:else if articles.items.length === 0}
      <div class="empty">
        <Icon name={emptyText.icon} size={28} />
        <h2>{emptyText.t}</h2>
        <p>{emptyText.s}</p>
        {#if view.filter === "unread" && !view.search}
          <button class="btn" onclick={() => setFilter("all")}>Show all articles</button>
        {/if}
      </div>
    {:else}
      {#each articles.items as item (item.id)}
        <ArticleCard {item} selected={view.selectedId === item.id} />
      {/each}
      <div bind:this={sentinel} class="foot">
        {#if articles.loading}<Icon name="refresh" size={16} class="spin" />
        {:else if articles.done && articles.items.length > 8}<span>You've reached the end</span>{/if}
      </div>
    {/if}
  </div>
</div>

<style>
  .list { display: flex; flex-direction: column; height: 100%; min-height: 0; background: var(--bg); }
  header {
    flex: none; padding: calc(10px + var(--safe-top)) 10px 10px; display: flex; flex-direction: column; gap: 10px;
    border-bottom: 1px solid var(--border); background: var(--bg);
  }
  .bar { display: flex; align-items: center; gap: 4px; min-height: 36px; }
  h1 {
    flex: 1; min-width: 0; margin: 0 0 0 6px; font-size: 19px; font-weight: 700; letter-spacing: -.02em;
    overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
  }
  .actions { display: flex; gap: 0; }
  .tabs { display: flex; }
  .search { position: relative; display: flex; align-items: center; }
  .search > :global(.icon) { position: absolute; left: 11px; color: var(--fg-faint); pointer-events: none; }
  .search .input { padding-left: 34px; padding-right: 32px; }
  .search input::-webkit-search-cancel-button { display: none; }
  .clear { position: absolute; right: 6px; display: grid; place-items: center; width: 26px; height: 26px; border-radius: var(--radius-s); color: var(--fg-muted); }
  .clear:hover { background: var(--bg-hover); }
  .body { flex: 1; min-height: 0; padding: 4px 0 calc(16px + var(--safe-bottom)); overscroll-behavior-y: contain; }
  .ptr { display: grid; place-items: center; overflow: hidden; color: var(--fg-muted); transition: height .2s var(--ease); }
  .sk { padding: 16px 18px; border-bottom: 1px solid var(--border); }
  .empty {
    display: flex; flex-direction: column; align-items: center; text-align: center; gap: 6px; padding: 72px 28px; color: var(--fg-faint);
  }
  .empty h2 { margin: 8px 0 0; font-size: 16px; color: var(--fg); font-weight: 650; }
  .empty p { margin: 0 0 12px; color: var(--fg-muted); font-size: 14px; max-width: 280px; user-select: text; }
  .foot { display: grid; place-items: center; min-height: 56px; color: var(--fg-faint); font-size: 12.5px; }
  @media (pointer: coarse) { .body { padding-top: 0; } }
</style>
