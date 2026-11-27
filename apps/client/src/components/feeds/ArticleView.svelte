<script lang="ts">
  import { untrack } from "svelte";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import Icon from "../common/Icon.svelte";
  import Favicon from "../common/Favicon.svelte";
  import { api, type Article } from "../../lib/api";
  import { sanitizeArticle } from "../../lib/sanitize";
  import { media, toast } from "../../lib/ui.svelte";
  import { errMsg, fullDate, hostOf } from "../../lib/util";
  import { articles, view, setRead, setStarred, selectSource, step } from "../../lib/feeds.svelte";

  let { id, onback }: { id: string; onback?: () => void } = $props();

  let article = $state<Article | null>(null);
  let loading = $state(true);
  let error = $state("");
  let scroller: HTMLDivElement | undefined = $state();

  async function load(articleId: string) {
    loading = true;
    error = "";
    try {
      const a = await api.getArticle(articleId);
      if (articleId !== id) return;
      a.read = true; // opening marks it read (done by openArticle)
      article = a;
    } catch (e) {
      if (articleId === id) error = errMsg(e);
    } finally {
      if (articleId === id) loading = false;
    }
  }

  $effect(() => {
    const cur = id;
    untrack(() => {
      load(cur);
      scroller?.scrollTo({ top: 0 });
    });
  });

  // Keep star/read in sync with the list item (toggled from the list or shortcuts).
  const listItem = $derived(articles.items.find((a) => a.id === id));
  const starred = $derived(listItem ? listItem.starred : !!article?.starred);
  const read = $derived(listItem ? listItem.read : !!article?.read);

  const html = $derived(article ? sanitizeArticle(article.content || "", article.link) : "");
  const showHero = $derived(!!article?.image && !!article && !article.content.includes(article.image.replace(/^https?:/, "")));
  const minutes = $derived.by(() => {
    if (!article) return 0;
    const words = article.content.replace(/<[^>]+>/g, " ").split(/\s+/).filter(Boolean).length;
    return Math.max(1, Math.round(words / 230));
  });
  const index = $derived(articles.items.findIndex((a) => a.id === id));

  function toggleStar() {
    if (!article) return;
    setStarred(id, !starred);
    article.starred = !starred;
  }
  function toggleRead() {
    if (!article) return;
    setRead(id, article.feed_id, !read, read);
    article.read = !read;
  }
  async function openOriginal() {
    if (!article?.link) return;
    try {
      await openUrl(article.link);
    } catch {
      window.open(article.link, "_blank");
    }
  }
  async function share() {
    if (!article?.link) return;
    if (navigator.share && !media.desktop) {
      try {
        await navigator.share({ title: article.title, url: article.link });
        return;
      } catch (e) {
        if ((e as DOMException)?.name === "AbortError") return;
      }
    }
    try {
      await navigator.clipboard.writeText(article.link);
      toast("Link copied", "success");
    } catch {
      toast("Couldn't copy the link", "error");
    }
  }

  // Links inside content open in the system browser.
  function onContentClick(e: MouseEvent) {
    const a = (e.target as HTMLElement).closest("a");
    if (!a) return;
    const href = a.getAttribute("href") || "";
    if (!href || href.startsWith("#")) return;
    e.preventDefault();
    openUrl(href).catch(() => window.open(href, "_blank"));
  }

  // Hide images that fail to load instead of showing a broken icon.
  function hideBroken(node: HTMLElement) {
    const h = (e: Event) => {
      const t = e.target as HTMLElement;
      if (t.tagName === "IMG") t.style.display = "none";
    };
    node.addEventListener("error", h, true);
    return { destroy: () => node.removeEventListener("error", h, true) };
  }

  export function scrollBy(dy: number) {
    scroller?.scrollBy({ top: dy, behavior: "smooth" });
  }
</script>

<div class="view">
  <div class="toolbar">
    {#if onback}
      <button class="icon-btn" onclick={onback} aria-label="Back"><Icon name="chevron-left" size={24} /></button>
    {:else}
      <button class="icon-btn" onclick={() => step(-1)} disabled={index <= 0} aria-label="Previous article" title="Previous (k)"><Icon name="chevron-up" /></button>
      <button class="icon-btn" onclick={() => step(1)} disabled={index < 0 || index >= articles.items.length - 1} aria-label="Next article" title="Next (j)"><Icon name="chevron-down" /></button>
    {/if}
    <span class="grow"></span>
    <button class="icon-btn" class:star={starred} onclick={toggleStar} disabled={!article} aria-label={starred ? "Unstar" : "Star"} title={starred ? "Unstar (s)" : "Star (s)"}>
      <Icon name={starred ? "star-fill" : "star"} />
    </button>
    <button class="icon-btn" onclick={toggleRead} disabled={!article} aria-label={read ? "Mark as unread" : "Mark as read"} title={read ? "Mark as unread (m)" : "Mark as read (m)"}>
      <Icon name={read ? "mail" : "mail-open"} />
    </button>
    <button class="icon-btn" onclick={openOriginal} disabled={!article?.link} aria-label="Open original" title="Open original (o)"><Icon name="external" /></button>
    <button class="icon-btn" onclick={share} disabled={!article?.link} aria-label="Share" title={media.desktop ? "Copy link" : "Share"}>
      <Icon name={media.desktop ? "link" : "share"} />
    </button>
  </div>

  <div class="scroll body" bind:this={scroller}>
    {#if error}
      <div class="state">
        <Icon name="alert" size={28} />
        <p>Couldn't load this article.<br /><small>{error}</small></p>
        <button class="btn" onclick={() => load(id)}>Try again</button>
      </div>
    {:else if loading && !article}
      <div class="page">
        <div class="skeleton" style="width:30%;height:12px"></div>
        <div class="skeleton" style="width:90%;height:28px;margin-top:18px"></div>
        <div class="skeleton" style="width:60%;height:28px;margin-top:10px"></div>
        <div class="skeleton" style="width:40%;height:12px;margin-top:18px"></div>
        {#each Array(6) as _, i}<div class="skeleton" style="width:{100 - (i % 3) * 8}%;height:14px;margin-top:{i % 3 === 0 ? 28 : 10}px"></div>{/each}
      </div>
    {:else if article}
      <article class="page" class:stale={loading}>
        <header>
          <button class="feed" onclick={() => selectSource({ kind: "feed", id: article!.feed_id })}>
            <Favicon siteUrl={article.site_url} url={article.link} title={article.feed_title} size={18} />
            <span>{article.feed_title}</span>
          </button>
          <h1>
            {#if article.link}
              <a href={article.link} onclick={(e) => { e.preventDefault(); openOriginal(); }}>{article.title || "Untitled"}</a>
            {:else}{article.title || "Untitled"}{/if}
          </h1>
          <div class="byline">
            {#if article.author}<span class="author">{article.author}</span><span class="dot">·</span>{/if}
            <time>{fullDate(article.published)}</time>
            <span class="dot">·</span><span>{minutes} min read</span>
          </div>
        </header>
        {#if showHero}
          <img class="hero" src={article.image} alt="" referrerpolicy="no-referrer" onerror={(e) => ((e.currentTarget as HTMLElement).style.display = "none")} />
        {/if}
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div class="content" onclick={onContentClick} use:hideBroken>
          {@html html}
        </div>
        {#if !article.content.trim()}
          <p class="nocontent">This feed only provides a summary.</p>
        {/if}
        {#if article.link}
          <footer>
            <button class="btn" onclick={openOriginal}><Icon name="external" size={16} /> Read on {hostOf(article.link)}</button>
          </footer>
        {/if}
      </article>
    {/if}
  </div>
</div>

<style>
  .view { display: flex; flex-direction: column; height: 100%; min-height: 0; background: var(--bg-elev); }
  .toolbar {
    flex: none; display: flex; align-items: center; gap: 2px; padding: calc(8px + var(--safe-top)) 10px 8px;
    border-bottom: 1px solid var(--border); background: var(--bg-elev);
  }
  .grow { flex: 1; }
  .icon-btn.star { color: var(--star); }
  .body { flex: 1; min-height: 0; padding-bottom: calc(40px + var(--safe-bottom)); }
  .page { max-width: 68ch; margin: 0 auto; padding: 36px 28px 24px; font-family: var(--font-read); transition: opacity .2s; }
  .page.stale { opacity: .6; }
  header { margin-bottom: 24px; font-family: var(--font-ui); }
  .feed {
    display: inline-flex; align-items: center; gap: 8px; font-size: 13px; font-weight: 600; color: var(--fg-muted);
    padding: 4px 8px 4px 4px; margin-left: -4px; border-radius: var(--radius-s);
  }
  .feed:hover { background: var(--bg-hover); color: var(--fg); }
  h1 {
    margin: 12px 0 10px; font-family: var(--font-read); font-size: clamp(25px, 4vw, 32px); line-height: 1.2;
    font-weight: 700; letter-spacing: -.015em; user-select: text; text-wrap: balance;
  }
  h1 a { color: inherit; text-decoration: none; }
  h1 a:hover { text-decoration: underline; text-decoration-thickness: 1px; text-underline-offset: 4px; }
  .byline { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; font-size: 13px; color: var(--fg-muted); }
  .author { font-weight: 600; color: var(--fg); }
  .dot { color: var(--fg-faint); }
  .hero { display: block; width: 100%; max-height: 420px; object-fit: cover; border-radius: var(--radius-m); margin: 0 0 28px; background: var(--bg-sunken); }
  .state { display: flex; flex-direction: column; align-items: center; gap: 10px; padding: 80px 24px; text-align: center; color: var(--fg-faint); }
  .state p { color: var(--fg-muted); margin: 0; }
  .nocontent { color: var(--fg-muted); font-style: italic; }
  footer { margin-top: 40px; padding-top: 24px; border-top: 1px solid var(--border); display: flex; justify-content: center; font-family: var(--font-ui); }

  /* ---- reading typography ---- */
  .content {
    font-size: 18.5px; line-height: 1.7; color: var(--fg); user-select: text; overflow-wrap: break-word;
    hyphens: auto; -webkit-hyphens: auto;
  }
  .content :global(p) { margin: 0 0 1.1em; }
  .content :global(h1), .content :global(h2), .content :global(h3), .content :global(h4) {
    font-family: var(--font-ui); line-height: 1.3; letter-spacing: -.01em; margin: 1.8em 0 .6em; font-weight: 700;
  }
  .content :global(h1) { font-size: 1.45em; }
  .content :global(h2) { font-size: 1.3em; }
  .content :global(h3) { font-size: 1.12em; }
  .content :global(h4) { font-size: 1em; }
  .content :global(a) { color: var(--accent); text-decoration: underline; text-decoration-thickness: 1px; text-underline-offset: 3px; text-decoration-color: color-mix(in srgb, var(--accent), transparent 55%); }
  .content :global(a:hover) { text-decoration-color: var(--accent); }
  .content :global(img), .content :global(video), .content :global(picture) { display: block; max-width: 100%; height: auto; margin: 1.4em auto; border-radius: var(--radius-s); }
  .content :global(a img) { display: inline-block; }
  .content :global(figure) { margin: 1.6em 0; }
  .content :global(figure img) { margin: 0 auto; }
  .content :global(figcaption) { margin-top: .6em; font-family: var(--font-ui); font-size: 13.5px; line-height: 1.45; color: var(--fg-muted); text-align: center; }
  .content :global(blockquote) { margin: 1.4em 0; padding: .1em 0 .1em 1.1em; border-left: 3px solid var(--accent); color: var(--fg-muted); font-style: italic; }
  .content :global(ul), .content :global(ol) { padding-left: 1.4em; margin: 0 0 1.1em; }
  .content :global(li) { margin: .3em 0; }
  .content :global(li::marker) { color: var(--fg-faint); }
  .content :global(hr) { border: 0; height: 1px; background: var(--border); margin: 2.2em 0; }
  .content :global(code) { font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace; font-size: .84em; padding: .12em .35em; border-radius: var(--radius-s); background: var(--bg-sunken); }
  .content :global(pre) { overflow-x: auto; padding: 14px 16px; border-radius: var(--radius-m); background: var(--bg-sunken); border: 1px solid var(--border); font-size: 14px; line-height: 1.55; hyphens: none; }
  .content :global(pre code) { padding: 0; background: none; font-size: inherit; }
  .content :global(table) { display: block; overflow-x: auto; border-collapse: collapse; font-family: var(--font-ui); font-size: 14.5px; margin: 1.4em 0; max-width: 100%; }
  .content :global(th), .content :global(td) { border: 1px solid var(--border); padding: 6px 10px; text-align: left; }
  .content :global(th) { background: var(--bg-sunken); }
  .content :global(iframe) { display: block; width: 100%; aspect-ratio: 16 / 9; height: auto; border: 0; border-radius: var(--radius-m); margin: 1.4em 0; background: var(--bg-sunken); }
  .content :global(sup), .content :global(sub) { line-height: 0; }

  @media (max-width: 899px) {
    .toolbar { padding-left: 4px; padding-right: 6px; }
    .page { padding: 22px 20px 20px; }
    .content { font-size: 18px; }
  }
</style>
