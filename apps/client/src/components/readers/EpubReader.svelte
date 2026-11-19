<script lang="ts">
  /* eslint-disable @typescript-eslint/no-explicit-any */
  import { onMount, untrack } from "svelte";
  import { api, type Book } from "../../lib/api";
  import { nav } from "../../lib/nav.svelte";
  import { getEpubjs, skipBrokenSpineItems, toArrayBuffer, withTimeout } from "../../lib/bookmeta";
  import IconButton from "../common/IconButton.svelte";
  import Icon from "../common/Icon.svelte";
  import { displayTitle } from "../library/util";
  import ReaderTopBar from "./ReaderTopBar.svelte";
  import ReaderPanel from "./ReaderPanel.svelte";
  import TocList from "./TocList.svelte";
  import { debounced, flattenToc, type TocItem } from "./toc";
  import {
    loadSettings, saveSettings, paletteStyle, themeRules, typeCss, sanitizeSection,
    type EpubSettings, type EpubTheme,
  } from "./epubSupport";

  let { book, data, onclose }: { book: Book; data: Uint8Array; onclose: () => void } = $props();

  let settings = $state<EpubSettings>(loadSettings());
  let chrome = $state(true);
  let panel = $state<"toc" | "settings" | null>(null);
  let toc = $state.raw<TocItem[]>([]);
  let chapter = $state("");
  let chapterId = $state("");
  let percent = $state<number | null>(null);
  let pagesLeft = $state<number | null>(null);
  let locationsReady = $state(false);
  let ready = $state(false);
  let error = $state<string | null>(null);
  let atStart = $state(true);
  let atEnd = $state(false);
  let narrow = $state(window.innerWidth < 720);
  let scrub = $state<number | null>(null);

  let viewerEl: HTMLDivElement;
  let stageEl: HTMLDivElement;
  let epub: any = null;
  let rendition: any = null;
  let lastCfi = untrack(() => book.location) || "";
  let destroyed = false;
  const tocHref = new Map<string, string>();
  let tocSpine: { item: TocItem; index: number }[] = [];

  $effect(() => saveSettings($state.snapshot(settings) as EpubSettings));

  // ---------- theme ----------
  const appTheme = $derived.by<EpubTheme>(() => {
    const t = nav.theme;
    if (t === "system") return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
    return t;
  });
  const theme = $derived<EpubTheme>(settings.theme === "auto" ? appTheme : settings.theme);
  const paginated = $derived(settings.flow === "paginated");

  /** Page margin in px (each side). In paginated mode epub.js applies it as half the column gap. */
  function marginPx(): number {
    const m = settings.margin;
    if (narrow) return m === "narrow" ? 10 : m === "normal" ? 20 : 34;
    return m === "narrow" ? 24 : m === "normal" ? 48 : 96;
  }

  // ---------- rendition ----------
  async function createRendition(target?: string) {
    if (rendition) {
      try { rendition.destroy(); } catch { /* ignore */ }
      rendition = null;
    }
    viewerEl.innerHTML = "";
    const scrolled = settings.flow === "scrolled";
    const r = epub.renderTo(viewerEl, {
      width: "100%",
      height: "100%",
      flow: scrolled ? "scrolled" : "paginated",
      manager: scrolled ? "continuous" : "default",
      spread: "auto",
      minSpreadWidth: 900,
      gap: scrolled ? undefined : marginPx() * 2,
      // Needed so WebKit delivers our event listeners; book scripts are stripped by sanitizeSection.
      allowScriptedContent: true,
    });
    rendition = r;
    for (const t of ["light", "sepia", "dark"] as EpubTheme[]) r.themes.register(t, themeRules(t));
    r.themes.select(theme);
    r.themes.fontSize(`${settings.fontSize}%`);
    r.hooks.content.register((contents: any) => {
      contents.addStylesheetCss(typeCss(settings), "lectern-type");
    });
    r.on("relocated", onRelocated);
    r.on("click", onFrameClick);
    r.on("touchstart", onTouchStart);
    r.on("touchend", onTouchEnd);
    r.on("keydown", onKey);
    try {
      await r.display(target || undefined);
    } catch (e) {
      console.warn("display target failed, opening start", e);
      await r.display();
    }
  }

  function applyType() {
    rendition?.getContents().forEach((c: any) => c.addStylesheetCss(typeCss(settings), "lectern-type"));
    relayout();
  }
  let relayoutTimer: ReturnType<typeof setTimeout> | undefined;
  function relayout() {
    clearTimeout(relayoutTimer);
    relayoutTimer = setTimeout(() => {
      if (!rendition) return;
      try {
        rendition.resize();
        if (lastCfi) rendition.display(lastCfi);
      } catch { /* ignore */ }
    }, 120);
  }

  // React to setting changes after the first render.
  let { flow: prevFlow, margin: prevMargin } = untrack(() => settings);
  let prevNarrow = untrack(() => narrow);
  $effect(() => {
    const t = theme;
    if (ready) rendition?.themes.select(t);
  });
  $effect(() => {
    const fs = settings.fontSize;
    if (ready) { rendition?.themes.fontSize(`${fs}%`); relayout(); }
  });
  $effect(() => {
    settings.font; settings.lineHeight;
    if (ready) applyType();
  });
  $effect(() => {
    const flow = settings.flow;
    const margin = settings.margin;
    const n = narrow;
    if (!ready) return;
    if (flow !== prevFlow || ((margin !== prevMargin || n !== prevNarrow) && flow === "paginated")) {
      prevFlow = flow; prevMargin = margin; prevNarrow = n;
      void createRendition(lastCfi);
    } else {
      prevMargin = margin; prevNarrow = n;
    }
  });

  // ---------- navigation ----------
  function next() { rendition?.next(); hideChrome(); }
  function prev() { rendition?.prev(); hideChrome(); }

  function onRelocated(loc: any) {
    const start = loc?.start;
    if (!start) return;
    lastCfi = start.cfi;
    atStart = !!loc.atStart;
    atEnd = !!loc.atEnd;
    const disp = start.displayed;
    pagesLeft = paginated && disp?.total ? Math.max(0, disp.total - disp.page) : null;
    updatePercent();
    updateChapter(start.index, start.href);
    if (ready) saver.call();
  }

  function updatePercent() {
    if (!lastCfi || !epub) return;
    if (locationsReady) {
      const p = epub.locations.percentageFromCfi(lastCfi);
      percent = typeof p === "number" && !Number.isNaN(p) ? p : percent;
    } else {
      const idx = rendition?.location?.start?.index ?? 0;
      const total = epub.spine?.length ?? epub.spine?.spineItems?.length ?? 0;
      percent = total ? idx / total : null;
    }
    if (atEnd) percent = 1;
  }

  function updateChapter(index: number, href: string) {
    const base = (href || "").split("#")[0];
    let best: TocItem | null = null;
    for (const { item, index: i } of tocSpine) {
      if (i < 0) continue;
      if (i <= index) best = item;
      else break;
    }
    const exact = tocSpine.find(({ item }) => (tocHref.get(item.id) || "").split("#")[0] === base);
    const found = exact?.item ?? best;
    chapter = found?.label ?? "";
    chapterId = found?.id ?? "";
  }

  function openTocItem(item: TocItem) {
    const href = tocHref.get(item.id);
    if (!href || !rendition) return;
    rendition.display(href).catch((e: unknown) => console.warn("toc nav", e));
    panel = null;
    hideChrome();
  }

  function onScrub(e: Event) {
    scrub = Number((e.target as HTMLInputElement).value);
  }
  function commitScrub() {
    if (scrub == null || !locationsReady) return;
    const cfi = epub.locations.cfiFromPercentage(scrub / 1000);
    scrub = null;
    if (cfi) rendition.display(cfi);
  }

  // ---------- progress ----------
  const saver = debounced(() => {
    if (!lastCfi) return;
    const p = atEnd ? 1 : Math.min(1, Math.max(0, percent ?? 0));
    return api.updateBookProgress(book.id, p, lastCfi).catch((e) => console.warn("save progress", e));
  }, 1000);

  async function close() {
    const pending = saver.flush();
    if (pending) await Promise.race([pending, new Promise((r) => setTimeout(r, 800))]);
    onclose();
  }

  // ---------- chrome / input ----------
  let hideTimer: ReturnType<typeof setTimeout> | undefined;
  function showChrome() {
    chrome = true;
    clearTimeout(hideTimer);
    hideTimer = setTimeout(() => { if (!panel) chrome = false; }, 4000);
  }
  function hideChrome() {
    clearTimeout(hideTimer);
    if (!panel) chrome = false;
  }
  function toggleChrome() {
    if (chrome) hideChrome();
    else showChrome();
  }
  $effect(() => {
    if (panel) { clearTimeout(hideTimer); chrome = true; }
  });

  function handleTap(clientX: number) {
    if (panel) { panel = null; return; }
    const rect = stageEl.getBoundingClientRect();
    const x = (clientX - rect.left) / rect.width;
    if (paginated && x < 0.3) prev();
    else if (paginated && x > 0.7) next();
    else toggleChrome();
  }

  let lastSwipe = 0;
  let touch: { x: number; y: number; t: number } | null = null;

  function onFrameClick(e: MouseEvent) {
    if (Date.now() - lastSwipe < 450) return;
    const view = e.view as Window | null;
    const sel = view?.getSelection?.();
    if (sel && !sel.isCollapsed && sel.toString().trim()) return;
    const target = e.target as Element | null;
    if (target?.closest?.("a[href]")) return;
    const frame = view?.frameElement as HTMLElement | null;
    const left = frame ? frame.getBoundingClientRect().left : 0;
    handleTap(left + e.clientX);
  }
  function onTouchStart(e: TouchEvent) {
    const t = e.changedTouches[0];
    touch = e.touches.length === 1 && t ? { x: t.screenX, y: t.screenY, t: Date.now() } : null;
  }
  function onTouchEnd(e: TouchEvent) {
    const t = e.changedTouches[0];
    if (!touch || !t) return;
    const dx = t.screenX - touch.x;
    const dy = t.screenY - touch.y;
    const dt = Date.now() - touch.t;
    touch = null;
    if (!paginated || dt > 800) return;
    if (Math.abs(dx) > 40 && Math.abs(dx) > Math.abs(dy) * 1.4) {
      lastSwipe = Date.now();
      if (dx < 0) next();
      else prev();
    }
  }
  // Taps/swipes that land on the margins outside the iframe.
  function onStageClick(e: MouseEvent) {
    if ((e.target as HTMLElement).closest("button")) return;
    if (Date.now() - lastSwipe < 450) return;
    handleTap(e.clientX);
  }

  function onKey(e: KeyboardEvent) {
    const t = e.target as HTMLElement | null;
    if (t && (t.tagName === "INPUT" || t.tagName === "SELECT" || t.isContentEditable)) return;
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    switch (e.key) {
      case "Escape":
        if (panel) panel = null;
        else void close();
        break;
      case "ArrowRight":
      case "PageDown":
        e.preventDefault(); next(); break;
      case "ArrowLeft":
      case "PageUp":
        e.preventDefault(); prev(); break;
      case " ":
        if (paginated) { e.preventDefault(); if (e.shiftKey) prev(); else next(); }
        break;
    }
  }

  // ---------- settings helpers ----------
  const fontSizes = [80, 90, 100, 110, 120, 135, 150, 170, 200];
  function bumpFont(dir: 1 | -1) {
    const i = fontSizes.findIndex((s) => s >= settings.fontSize);
    const cur = i < 0 ? fontSizes.length - 1 : i;
    settings.fontSize = fontSizes[Math.min(fontSizes.length - 1, Math.max(0, cur + dir))];
  }
  const themeChoices: { id: EpubSettings["theme"]; label: string }[] = [
    { id: "auto", label: "Auto" },
    { id: "light", label: "Light" },
    { id: "sepia", label: "Sepia" },
    { id: "dark", label: "Dark" },
  ];
  const fontChoices: { id: EpubSettings["font"]; label: string }[] = [
    { id: "original", label: "Original" },
    { id: "serif", label: "Serif" },
    { id: "sans", label: "Sans" },
  ];
  const lineChoices = [
    { id: 1.35, label: "Tight" },
    { id: 1.55, label: "Normal" },
    { id: 1.8, label: "Loose" },
  ];
  const marginChoices: { id: EpubSettings["margin"]; label: string }[] = [
    { id: "narrow", label: "Narrow" },
    { id: "normal", label: "Normal" },
    { id: "wide", label: "Wide" },
  ];
  const flowChoices: { id: EpubSettings["flow"]; label: string }[] = [
    { id: "paginated", label: "Pages" },
    { id: "scrolled", label: "Scroll" },
  ];

  const pctLabel = $derived(percent == null ? "" : `${Math.round((scrub != null ? scrub / 1000 : percent) * 100)}%`);

  // ---------- lifecycle ----------
  function mapToc(items: any[], prefix = ""): TocItem[] {
    return (items || []).map((it: any, i: number) => {
      const id = `${prefix}${i}`;
      tocHref.set(id, it.href);
      return { id, label: (it.label || "").trim() || "Untitled", children: mapToc(it.subitems, `${id}.`) };
    });
  }

  onMount(() => {
    const onResize = () => { narrow = window.innerWidth < 720; };
    window.addEventListener("resize", onResize);
    const ro = new ResizeObserver(() => {
      if (!rendition || !ready) return;
      clearTimeout(resizeTimer);
      resizeTimer = setTimeout(() => { try { rendition.resize(); } catch { /* ignore */ } }, 150);
    });
    let resizeTimer: ReturnType<typeof setTimeout> | undefined;
    ro.observe(viewerEl);

    (async () => {
      try {
        const ePub = await getEpubjs();
        epub = ePub(toArrayBuffer(data));
        epub.spine.hooks.content.register((doc: Document) => sanitizeSection(doc));
        // epub.js can fail inside a promise it never settles (a malformed book), which
        // used to leave "Opening…" spinning forever. Every step gets a deadline.
        const broken = "This book didn't open. Its file may be damaged or in a layout Lectern can't read.";
        await withTimeout(Promise.all([epub.loaded.spine, epub.loaded.metadata, epub.loaded.resources]), 45000, broken);
        if (destroyed) return;
        // A missing table of contents is not fatal: open without one.
        // eslint-disable-next-line @typescript-eslint/no-explicit-any
        type Nav = { toc?: any[] };
        const navigation = await withTimeout<Nav>(epub.loaded.navigation, 10000, "no toc").catch(() => null);
        skipBrokenSpineItems(epub);
        toc = mapToc(navigation?.toc ?? []);
        tocSpine = flattenToc(toc).map((item) => {
          const href = (tocHref.get(item.id) || "").split("#")[0];
          let index = -1;
          try { index = epub.spine.get(href)?.index ?? -1; } catch { /* ignore */ }
          return { item, index };
        });
        await withTimeout(createRendition(book.location || undefined), 45000, broken);
        if (destroyed) return;
        ready = true;
        showChrome();
        saver.call(); // marks the book as opened even if the reader doesn't turn a page
        void buildLocations();
      } catch (e) {
        console.error(e);
        error = String((e as Error)?.message ?? e);
      }
    })();

    return () => {
      destroyed = true;
      window.removeEventListener("resize", onResize);
      ro.disconnect();
      clearTimeout(hideTimer);
      clearTimeout(relayoutTimer);
      clearTimeout(resizeTimer);
      void saver.flush();
      try { rendition?.destroy(); } catch { /* ignore */ }
      try { epub?.destroy(); } catch { /* ignore */ }
    };
  });

  async function buildLocations() {
    const key = `lectern.epub.loc.${book.id}`;
    try {
      const cached = localStorage.getItem(key);
      if (cached) {
        epub.locations.load(cached);
      } else {
        await epub.locations.generate(1600);
        if (destroyed) return;
        const saved = epub.locations.save();
        if (saved.length < 600_000) {
          try { localStorage.setItem(key, saved); } catch { /* quota: just regenerate next time */ }
        }
      }
      if (destroyed) return;
      locationsReady = true;
      updatePercent();
    } catch (e) {
      console.warn("locations", e);
    }
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="epub" class:scrolled={!paginated} style={paletteStyle(theme)}>
  <ReaderTopBar title={displayTitle(book)} subtitle={chrome ? chapter : ""} visible={chrome} onback={close}>
    {#snippet actions()}
      {#if toc.length}
        <IconButton icon="toc" label="Contents" active={panel === "toc"} onclick={() => (panel = panel === "toc" ? null : "toc")} />
      {/if}
      <IconButton icon="type" label="Display settings" active={panel === "settings"} onclick={() => (panel = panel === "settings" ? null : "settings")} />
    {/snippet}
  </ReaderTopBar>

  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="stage" bind:this={stageEl} onclick={onStageClick} style:--margin="{paginated ? 0 : marginPx()}px">
    <div class="viewer" bind:this={viewerEl}></div>
  </div>

  {#if paginated && !narrow && ready}
    <button class="side-arrow left" aria-label="Previous page" onclick={prev} disabled={atStart}><Icon name="chevron-left" size={26} /></button>
    <button class="side-arrow right" aria-label="Next page" onclick={next} disabled={atEnd}><Icon name="chevron-right" size={26} /></button>
  {/if}

  <footer class="status" class:faded={chrome} aria-hidden="true">
    <span class="st-chapter">{chapter}</span>
    <span class="st-right">
      {#if pagesLeft != null && pagesLeft > 0}{pagesLeft} {pagesLeft === 1 ? "page" : "pages"} left in chapter{" · "}{/if}{pctLabel}
    </span>
  </footer>

  <div class="bottombar" class:hidden={!chrome || !ready} inert={!chrome || !ready}>
    <div class="bb-labels">
      <span class="bb-chapter">{chapter || displayTitle(book)}</span>
      <span class="bb-pct">{locationsReady || percent != null ? pctLabel : ""}{#if !locationsReady}<span class="calc"> · calculating…</span>{/if}</span>
    </div>
    <input
      class="scrubber"
      type="range"
      min="0"
      max="1000"
      step="1"
      disabled={!locationsReady}
      value={scrub ?? Math.round((percent ?? 0) * 1000)}
      style:--fill="{(scrub ?? (percent ?? 0) * 1000) / 10}%"
      oninput={onScrub}
      onchange={commitScrub}
      aria-label="Book position" />
  </div>

  {#if error}
    <div class="overlay error">
      <Icon name="alert" size={28} />
      <p>Couldn't open this EPUB.<br /><small>{error}</small></p>
      <button class="btn" onclick={close}>Back to library</button>
    </div>
  {:else if !ready}
    <div class="overlay"><span class="spinner"></span></div>
  {/if}

  <ReaderPanel open={panel === "toc"} title="Contents" side="left" onclose={() => (panel = null)}>
    <TocList items={toc} current={chapterId} onselect={openTocItem} />
  </ReaderPanel>

  <ReaderPanel open={panel === "settings"} title="Display" side="right" onclose={() => (panel = null)}>
    <div class="settings">
      <div class="themes" role="radiogroup" aria-label="Theme">
        {#each themeChoices as t}
          <button
            role="radio"
            aria-checked={settings.theme === t.id}
            class="swatch {t.id}"
            class:on={settings.theme === t.id}
            onclick={() => (settings.theme = t.id)}>
            <span class="chip"><span>Aa</span></span>
            <span class="lbl">{t.label}</span>
          </button>
        {/each}
      </div>

      <div class="field">
        <span class="flabel">Text size</span>
        <div class="stepper">
          <button onclick={() => bumpFont(-1)} disabled={settings.fontSize <= fontSizes[0]} aria-label="Smaller text"><span class="a-small">A</span></button>
          <span class="val">{settings.fontSize}%</span>
          <button onclick={() => bumpFont(1)} disabled={settings.fontSize >= fontSizes[fontSizes.length - 1]} aria-label="Larger text"><span class="a-big">A</span></button>
        </div>
      </div>

      <div class="field">
        <span class="flabel">Font</span>
        <div class="seg">
          {#each fontChoices as c}
            <button class:on={settings.font === c.id} class="f-{c.id}" onclick={() => (settings.font = c.id)}>{c.label}</button>
          {/each}
        </div>
      </div>

      <div class="field">
        <span class="flabel">Line spacing</span>
        <div class="seg">
          {#each lineChoices as c}
            <button class:on={settings.lineHeight === c.id} onclick={() => (settings.lineHeight = c.id)}>{c.label}</button>
          {/each}
        </div>
      </div>

      <div class="field">
        <span class="flabel">Margins</span>
        <div class="seg">
          {#each marginChoices as c}
            <button class:on={settings.margin === c.id} onclick={() => (settings.margin = c.id)}>{c.label}</button>
          {/each}
        </div>
      </div>

      <div class="field">
        <span class="flabel">Layout</span>
        <div class="seg">
          {#each flowChoices as c}
            <button class:on={settings.flow === c.id} onclick={() => (settings.flow = c.id)}>{c.label}</button>
          {/each}
        </div>
      </div>
    </div>
  </ReaderPanel>
</div>

<style>
  /* The book's own document has no color-scheme (so: light). When that differs from the
     frame's, browsers paint the frame on an opaque white canvas, which in the dark theme
     put light text on a white page. Keep the frame light so it stays transparent and the
     page color comes from .epub. */
  .epub :global(iframe) { color-scheme: light; }
  .epub {
    position: absolute; inset: 0; background: var(--bg); color: var(--fg); overflow: hidden;
    transition: background-color .3s var(--ease);
  }
  .stage {
    position: absolute; left: 0; right: 0;
    top: calc(var(--safe-top) + 34px); bottom: calc(var(--safe-bottom) + 38px);
    padding: 0 max(var(--margin), env(safe-area-inset-right)) 0 max(var(--margin), env(safe-area-inset-left));
    max-width: 1440px; margin: 0 auto;
  }
  .scrolled .stage { top: 0; bottom: 0; max-width: calc(760px + 2 * var(--margin)); }
  .viewer { width: 100%; height: 100%; }
  .viewer :global(iframe) { border: 0; }
  .scrolled .viewer :global(.epub-container) { scrollbar-width: thin; padding-top: calc(var(--safe-top) + 56px); padding-bottom: calc(var(--safe-bottom) + 40px); }

  .status {
    position: absolute; left: 0; right: 0; bottom: 0; z-index: 5; pointer-events: none;
    display: flex; justify-content: space-between; gap: 16px; align-items: center;
    padding: 0 max(20px, env(safe-area-inset-right)) calc(var(--safe-bottom) + 10px) max(20px, env(safe-area-inset-left));
    height: calc(var(--safe-bottom) + 36px);
    font-size: 11.5px; color: var(--fg-faint); font-variant-numeric: tabular-nums;
    transition: opacity .25s var(--ease);
  }
  .status.faded { opacity: 0; }
  .scrolled .status { display: none; }
  .st-chapter { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; min-width: 0; }
  .st-right { flex: none; white-space: nowrap; }

  .side-arrow {
    position: absolute; top: 50%; z-index: 6; width: 44px; height: 88px; margin-top: -44px;
    display: grid; place-items: center; border-radius: var(--radius-m); color: var(--fg-faint);
    opacity: 0; transition: opacity .2s var(--ease), background-color .15s;
  }
  .side-arrow.left { left: 6px; }
  .side-arrow.right { right: 6px; }
  .epub:hover .side-arrow { opacity: .7; }
  .side-arrow:hover { opacity: 1 !important; background: var(--bg-hover); color: var(--fg); }
  .side-arrow:disabled { display: none; }

  .bottombar {
    position: absolute; left: 0; right: 0; bottom: 0; z-index: 30;
    padding: 10px max(20px, env(safe-area-inset-right)) calc(var(--safe-bottom) + 12px) max(20px, env(safe-area-inset-left));
    background: color-mix(in srgb, var(--bg-elev) 86%, transparent);
    backdrop-filter: blur(20px) saturate(1.6); -webkit-backdrop-filter: blur(20px) saturate(1.6);
    border-top: 1px solid var(--border);
    transition: transform .28s var(--ease), opacity .2s var(--ease);
  }
  .bottombar.hidden { transform: translateY(100%); opacity: 0; pointer-events: none; }
  .bb-labels { display: flex; justify-content: space-between; gap: 12px; font-size: 13px; margin-bottom: 4px; max-width: 760px; margin-inline: auto; }
  .bb-chapter { font-weight: 550; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; min-width: 0; }
  .bb-pct { color: var(--fg-muted); font-variant-numeric: tabular-nums; flex: none; }
  .calc { color: var(--fg-faint); }
  .scrubber {
    display: block; width: 100%; max-width: 760px; margin: 0 auto; height: 32px; background: transparent;
    -webkit-appearance: none; appearance: none; cursor: pointer;
  }
  .scrubber:disabled { opacity: .5; cursor: default; }
  .scrubber::-webkit-slider-runnable-track {
    height: 4px; border-radius: 4px;
    background: linear-gradient(to right, var(--accent) var(--fill), var(--bg-sunken) var(--fill));
  }
  .scrubber::-moz-range-track { height: 4px; border-radius: 4px; background: var(--bg-sunken); }
  .scrubber::-moz-range-progress { height: 4px; border-radius: 4px; background: var(--accent); }
  .scrubber::-webkit-slider-thumb {
    -webkit-appearance: none; width: 20px; height: 20px; margin-top: -8px; border-radius: 50%;
    background: var(--bg-elev); border: 1px solid var(--border); box-shadow: 0 1px 4px rgba(0,0,0,.25);
  }
  .scrubber::-moz-range-thumb {
    width: 20px; height: 20px; border-radius: 50%; background: var(--bg-elev); border: 1px solid var(--border);
    box-shadow: 0 1px 4px rgba(0,0,0,.25);
  }

  .overlay { position: absolute; inset: 0; z-index: 20; display: grid; place-items: center; background: var(--bg); }
  .overlay.error { align-content: center; justify-items: center; gap: 10px; text-align: center; padding: 24px; color: var(--fg-muted); }
  .overlay.error p { margin: 0 0 6px; user-select: text; }
  .overlay.error small { color: var(--fg-faint); overflow-wrap: anywhere; }
  .btn { min-height: 44px; padding: 0 18px; border-radius: var(--radius-m); font-weight: 600; background: var(--bg-sunken); color: var(--fg); }
  .spinner {
    width: 26px; height: 26px; border-radius: 50%; border: 2.5px solid var(--fg-faint); border-top-color: var(--accent);
    animation: spin .8s linear infinite;
  }
  @keyframes spin { to { transform: rotate(360deg); } }

  /* settings panel */
  .settings { padding: 6px 20px 24px; display: flex; flex-direction: column; gap: 18px; }
  .themes { display: grid; grid-template-columns: repeat(4, 1fr); gap: 8px; }
  .swatch { display: flex; flex-direction: column; align-items: center; gap: 6px; padding: 4px 0; font-size: 12px; color: var(--fg-muted); }
  .chip {
    width: 52px; height: 52px; border-radius: 50%; display: grid; place-items: center;
    font-family: var(--font-read); font-size: 18px; font-weight: 600;
    box-shadow: inset 0 0 0 1px rgba(0,0,0,.12); transition: box-shadow .15s, transform .15s var(--ease);
  }
  .swatch.light .chip { background: #ffffff; color: #1d1c1a; }
  .swatch.sepia .chip { background: #f4ecd8; color: #3b2f25; }
  .swatch.dark .chip { background: #1c1c1a; color: #ecebe7; }
  .swatch.auto .chip { background: linear-gradient(135deg, #ffffff 50%, #1c1c1a 50%); }
  .swatch.auto .chip span { color: #888; mix-blend-mode: difference; }
  .swatch.on .chip { box-shadow: 0 0 0 2px var(--bg-elev), 0 0 0 4px var(--accent); }
  .swatch.on .lbl { color: var(--fg); font-weight: 600; }
  .swatch:active .chip { transform: scale(.94); }

  .field { display: flex; flex-direction: column; gap: 8px; }
  .flabel { font-size: 12px; font-weight: 600; text-transform: uppercase; letter-spacing: .06em; color: var(--fg-muted); }
  .stepper { display: flex; align-items: center; background: var(--bg-sunken); border-radius: var(--radius-m); padding: 3px; }
  .stepper button { flex: 1; height: 42px; border-radius: 8px; display: grid; place-items: center; font-family: var(--font-read); }
  .stepper button:hover { background: var(--bg-hover); }
  .stepper button:disabled { opacity: .35; }
  .a-small { font-size: 14px; }
  .a-big { font-size: 22px; }
  .val { min-width: 64px; text-align: center; font-variant-numeric: tabular-nums; font-size: 14px; color: var(--fg-muted); }
  .seg { display: flex; background: var(--bg-sunken); border-radius: var(--radius-m); padding: 3px; }
  .seg button {
    flex: 1; height: 40px; border-radius: 8px; font-size: 14px; color: var(--fg-muted); font-weight: 550;
    transition: background-color .15s var(--ease), color .15s var(--ease);
  }
  .seg button.on { background: var(--bg-elev); color: var(--fg); box-shadow: 0 1px 3px rgba(0,0,0,.12); }
  .seg .f-serif { font-family: var(--font-read); }
</style>
