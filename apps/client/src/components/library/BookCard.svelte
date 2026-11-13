<script lang="ts">
  import type { Book } from "../../lib/api";
  import BookCover from "./BookCover.svelte";
  import Icon from "../common/Icon.svelte";
  import { longpress, type PressPoint } from "./longpress";
  import { displayTitle, fmtSize, pct, progressState, relativeTime } from "./util";

  let {
    book,
    layout = "grid",
    onopen,
    onmenu,
  }: {
    book: Book;
    layout?: "grid" | "list" | "continue";
    onopen: (b: Book) => void;
    onmenu: (b: Book, p: PressPoint) => void;
  } = $props();

  const pstate = $derived(progressState(book));
  const title = $derived(displayTitle(book));

  function moreClick(e: MouseEvent) {
    e.stopPropagation();
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    onmenu(book, { x: r.left, y: r.bottom + 4 });
  }
</script>

<div class="card {layout}" use:longpress={(p) => onmenu(book, p)}>
  <button class="hit" onclick={() => onopen(book)} aria-label="Open {title}">
    <div class="cover-wrap"><BookCover {book} /></div>
    <div class="info">
      <div class="title">{title}</div>
      {#if book.author}<div class="author">{book.author}</div>{:else if layout !== "grid"}<div class="author faint">Unknown author</div>{/if}
      {#if layout === "list"}
        <div class="meta">
          <span class="badge">{book.kind}</span>
          {#if book.size}<span>{fmtSize(book.size)}</span>{/if}
          {#if book.last_opened}<span>· {relativeTime(book.last_opened)}</span>{/if}
          {#if !book.local}<span class="cloudtag"><Icon name="cloud-download" size={14} /> Not downloaded</span>{/if}
        </div>
      {/if}
      <div class="progress-row">
        {#if layout === "grid"}<span class="badge">{book.kind}</span>{/if}
        {#if pstate === "new"}
          <span class="newtag">New</span>
        {:else if pstate === "finished"}
          <span class="done"><Icon name="check" size={13} stroke={2.4} /> Finished</span>
        {:else}
          <div class="bar" role="progressbar" aria-valuenow={Math.round(book.progress * 100)} aria-valuemin={0} aria-valuemax={100}>
            <span style:width={pct(book.progress)}></span>
          </div>
          <span class="pct">{pct(book.progress)}</span>
        {/if}
      </div>
      {#if layout === "continue" && book.last_opened}
        <div class="when">{relativeTime(book.last_opened)}</div>
      {/if}
    </div>
  </button>
  {#if layout !== "continue"}
    <button class="more" aria-label="More actions for {title}" onclick={moreClick}><Icon name="more" size={18} /></button>
  {/if}
</div>

<style>
  .card { position: relative; min-width: 0; -webkit-touch-callout: none; }
  .hit { display: block; width: 100%; text-align: left; border-radius: var(--radius-m); }
  .hit:focus-visible { outline: 2px solid var(--accent); outline-offset: 4px; }
  .title { font-weight: 600; font-size: 14px; line-height: 1.3; letter-spacing: -.005em; overflow-wrap: anywhere; }
  .author { color: var(--fg-muted); font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; margin-top: 1px; }
  .faint { color: var(--fg-faint); }
  .badge {
    font-size: 10px; font-weight: 700; letter-spacing: .06em; text-transform: uppercase;
    padding: 2px 6px; border-radius: 4px; background: var(--bg-sunken); color: var(--fg-muted); flex: none;
    border: 1px solid var(--border);
  }
  .progress-row { display: flex; align-items: center; gap: 8px; margin-top: 7px; min-height: 18px; }
  .bar { flex: 1; height: 4px; border-radius: 4px; background: var(--bg-sunken); overflow: hidden; min-width: 24px; }
  .bar span { display: block; height: 100%; background: var(--accent); border-radius: inherit; }
  .pct { font-size: 12px; color: var(--fg-muted); font-variant-numeric: tabular-nums; flex: none; }
  .newtag { font-size: 12px; font-weight: 600; color: var(--accent); }
  .done { display: inline-flex; align-items: center; gap: 3px; font-size: 12px; color: var(--fg-muted); }

  /* grid */
  .grid .cover-wrap { transition: transform .25s var(--ease); }
  .grid .hit:active .cover-wrap { transform: scale(.97); }
  @media (hover: hover) { .grid .hit:hover .cover-wrap { transform: translateY(-3px); } }
  .grid .info { padding: 10px 2px 0; }
  .grid .title { display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden;  }
  .grid .progress-row .bar { max-width: 100%; }
  .more {
    position: absolute; width: 32px; height: 32px; border-radius: 999px; display: grid; place-items: center;
    color: var(--fg-muted); transition: opacity .15s, background-color .15s;
  }
  .more:hover { background: var(--bg-hover); color: var(--fg); }
  .grid .more {
    top: 6px; right: 6px; color: #fff; background: rgba(20,20,20,.45);
    backdrop-filter: blur(8px); -webkit-backdrop-filter: blur(8px);
  }
  .grid .more:hover { background: rgba(20,20,20,.65); color: #fff; }
  @media (hover: hover) and (pointer: fine) {
    .grid .more { opacity: 0; }
    .grid:hover .more, .grid .more:focus-visible { opacity: 1; }
  }
  @media (pointer: coarse) { .grid .more { display: none; } }

  /* list */
  .list .hit { display: flex; gap: 14px; align-items: center; padding: 10px 52px 10px 10px; border-radius: var(--radius-m); }
  .list .hit:hover { background: var(--bg-hover); }
  .list .cover-wrap { width: 52px; flex: none; }
  .list .info { min-width: 0; flex: 1; }
  .list .title { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; font-size: 15px; }
  .list .meta { display: flex; gap: 6px; align-items: center; color: var(--fg-faint); font-size: 12px; margin-top: 5px; flex-wrap: wrap; }
  .list .progress-row { max-width: 320px; }
  .list .more { right: 6px; top: 50%; transform: translateY(-50%); width: 44px; height: 44px; }
  .cloudtag { display: inline-flex; align-items: center; gap: 4px; color: var(--fg-muted); }

  /* continue reading */
  .continue .hit {
    display: flex; gap: 14px; align-items: stretch; padding: 12px; width: 100%; height: 100%;
    background: var(--bg-elev); border: 1px solid var(--border); border-radius: var(--radius-l);
    box-shadow: 0 1px 2px rgba(0,0,0,.03); transition: transform .2s var(--ease), box-shadow .2s var(--ease);
  }
  .continue .hit:active { transform: scale(.985); }
  @media (hover: hover) { .continue .hit:hover { box-shadow: var(--shadow); } }
  .continue .cover-wrap { width: 72px; flex: none; }
  .continue .info { min-width: 0; flex: 1; display: flex; flex-direction: column; padding-top: 2px; }
  .continue .title { font-size: 15px; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .continue .progress-row { margin-top: auto; }
  .when { font-size: 12px; color: var(--fg-faint); margin-top: 4px; }
</style>
