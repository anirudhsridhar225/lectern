<script lang="ts">
  import Icon from "../common/Icon.svelte";
  import Favicon from "../common/Favicon.svelte";
  import type { ArticleSummary } from "../../lib/api";
  import { feedById, openArticle, setStarred } from "../../lib/feeds.svelte";
  import { relativeTime } from "../../lib/util";

  let { item, selected = false }: { item: ArticleSummary; selected?: boolean } = $props();

  const feed = $derived(feedById(item.feed_id));
  let imgFailed = $state(false);
  let el: HTMLElement | undefined = $state();

  $effect(() => {
    if (selected && el) el.scrollIntoView({ block: "nearest" });
  });
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<div
  bind:this={el}
  class="card"
  class:read={item.read}
  class:selected
  role="button"
  tabindex="-1"
  onclick={() => openArticle(item)}
>
  <span class="dot" class:on={!item.read} aria-label={item.read ? undefined : "Unread"}></span>
  <div class="main">
    <div class="meta">
      <Favicon siteUrl={feed?.site_url ?? ""} url={feed?.url ?? item.link} title={item.feed_title} size={14} />
      <span class="feed">{item.feed_title}</span>
      <span class="sep">·</span>
      <time>{relativeTime(item.published)}</time>
    </div>
    <h3>{item.title || "Untitled"}</h3>
    {#if item.snippet}<p>{item.snippet}</p>{/if}
  </div>
  <div class="side">
    {#if item.image && !imgFailed}
      <img class="thumb" src={item.image} alt="" loading="lazy" decoding="async" referrerpolicy="no-referrer" onerror={() => (imgFailed = true)} />
    {/if}
    <button
      class="star"
      class:on={item.starred}
      aria-label={item.starred ? "Unstar" : "Star"}
      onclick={(e) => { e.stopPropagation(); setStarred(item.id, !item.starred); }}
    >
      <Icon name={item.starred ? "star-fill" : "star"} size={16} />
    </button>
  </div>
</div>

<style>
  .card {
    position: relative; display: flex; gap: 10px; padding: 12px 14px 12px 8px; margin: 2px 6px;
    border-radius: var(--radius-m); cursor: default; transition: background .12s;
  }
  .card:hover { background: var(--bg-hover); }
  .card.selected { background: var(--accent-soft); box-shadow: inset 2px 0 0 var(--accent); }
  .dot { flex: none; width: 8px; height: 8px; margin-top: 6px; border-radius: var(--radius-s); }
  .dot.on { background: var(--accent); }
  .main { flex: 1; min-width: 0; }
  .meta { display: flex; align-items: center; gap: 6px; font-size: 12px; color: var(--fg-muted); }
  .feed { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 550; }
  .sep { color: var(--fg-faint); }
  time { flex: none; color: var(--fg-faint); font-variant-numeric: tabular-nums; }
  h3 {
    margin: 4px 0 3px; font-size: 15px; line-height: 1.32; font-weight: 650; letter-spacing: -.005em;
    display: -webkit-box; -webkit-line-clamp: 3; line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden;
  }
  p {
    margin: 0; font-size: 13.5px; line-height: 1.45; color: var(--fg-muted);
    display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden;
  }
  .read h3 { font-weight: 500; color: var(--fg-muted); }
  .read p { color: var(--fg-faint); }
  .read .thumb { opacity: .7; }
  .side { flex: none; display: flex; flex-direction: column; align-items: flex-end; justify-content: space-between; gap: 6px; }
  .thumb { width: 72px; height: 72px; object-fit: cover; border-radius: var(--radius-s); background: var(--bg-sunken); }
  .star {
    display: grid; place-items: center; width: 28px; height: 28px; border-radius: var(--radius-s); color: var(--fg-faint);
    opacity: 0; transition: opacity .12s, color .12s;
  }
  .star.on { opacity: 1; color: var(--star); }
  .star:hover { color: var(--star); background: var(--bg-hover); }
  .card:hover .star { opacity: 1; }
  @media (pointer: coarse) {
    .card { margin: 0; border-radius: 0; padding: 14px 16px 14px 10px; border-bottom: 1px solid var(--border); }
    .star { width: 36px; height: 36px; margin-right: -8px; margin-bottom: -8px; opacity: 1; }
    .star:not(.on) { opacity: .5; }
  }
</style>
