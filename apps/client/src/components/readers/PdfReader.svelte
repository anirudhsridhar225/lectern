<script lang="ts">
  import { onMount, flushSync } from "svelte";
  import type { PDFDocumentProxy, PDFPageProxy, RenderTask } from "pdfjs-dist";
  import { api, type Book } from "../../lib/api";
  import { getPdfjs, pdfDocOptions } from "../../lib/bookmeta";
  import IconButton from "../common/IconButton.svelte";
  import Icon from "../common/Icon.svelte";
  import { displayTitle } from "../library/util";
  import ReaderTopBar from "./ReaderTopBar.svelte";
  import ReaderPanel from "./ReaderPanel.svelte";
  import TocList from "./TocList.svelte";
  import { debounced, type TocItem } from "./toc";

  let { book, data, onclose }: { book: Book; data: Uint8Array; onclose: () => void } = $props();

  const CSS_UNITS = 96 / 72;
  const MIN_ZOOM = 0.2;
  const MAX_ZOOM = 6;
  const MAX_CANVAS_PX = 12_000_000; // stay well below iOS' 16.7M per-canvas limit
  const MAX_FIT_CSS_W = 1100; // "fit width" never makes pages wider than this on huge screens

  type Size = { w: number; h: number };
  type Slot = {
    el: HTMLDivElement | null;
    canvas: HTMLCanvasElement | null;
    text: HTMLDivElement | null;
    task: RenderTask | null;
    textTask: { cancel(): void } | null;
    zoom: number; // zoom the current canvas was rendered at (0 = none)
    rendering: boolean;
  };

  // ---------- state ----------
  let pdf: PDFDocumentProxy | null = null;
  let loadingTask: { destroy(): Promise<void> } | null = null;
  let numPages = $state(0);
  let sizes = $state.raw<Size[]>([]);
  let zoom = $state(1);
  let fitMode = $state(true);
  let viewW = $state(0);
  let viewH = $state(0);
  let currentPage = $state(1);
  let chrome = $state(true);
  let tocOpen = $state(false);
  let invert = $state(localStorage.getItem("lectern.pdf.invert") === "1");
  let outline = $state.raw<TocItem[]>([]);
  let error = $state<string | null>(null);
  let ready = $state(false);
  let jumping = $state(false);
  let jumpValue = $state("");
  let narrow = $state(window.innerWidth < 600);
  let safeTop = $state(0);
  let safeBottom = $state(0);

  let scroller: HTMLDivElement;
  let content: HTMLDivElement;
  const slots: Slot[] = [];
  const pageCache = new Map<number, Promise<PDFPageProxy>>();
  const knownSize = new Set<number>();
  const visible = new Set<number>();
  const outlineDest = new Map<string, unknown>();
  let io: IntersectionObserver | null = null;
  let active = 0;
  let destroyed = false;

  $effect(() => localStorage.setItem("lectern.pdf.invert", invert ? "1" : "0"));

  // ---------- layout ----------
  const gap = $derived(narrow ? 8 : 16);
  const padX = $derived(narrow ? 6 : 24);
  const padTop = $derived(52 + safeTop + (narrow ? 8 : 16));
  const padBottom = $derived(84 + safeBottom);
  const k = $derived(zoom * CSS_UNITS);

  const layout = $derived.by(() => {
    const n = sizes.length;
    const tops = new Array<number>(n);
    let y = padTop;
    let maxW = 0;
    for (let i = 0; i < n; i++) {
      tops[i] = y;
      y += sizes[i].h * k + gap;
      if (sizes[i].w > maxW) maxW = sizes[i].w;
    }
    const height = n ? y - gap + padBottom : 0;
    const width = Math.max(viewW, maxW * k + padX * 2);
    return { tops, height, width, maxW };
  });

  function pageLeft(i: number) {
    return (layout.width - sizes[i].w * k) / 2;
  }

  function pageAt(y: number): number {
    const { tops } = layout;
    let lo = 0;
    let hi = tops.length - 1;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (tops[mid] <= y) lo = mid;
      else hi = mid - 1;
    }
    return Math.max(0, lo);
  }

  function fitZoom(): number {
    const w = layout.maxW || sizes[0]?.w || 612;
    const avail = Math.min(MAX_FIT_CSS_W, Math.max(120, (viewW || scroller?.clientWidth || 360) - padX * 2));
    return clampZoom(avail / (w * CSS_UNITS));
  }
  const clampZoom = (z: number) => Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, z));

  // An anchor is a point inside a page (as fractions) pinned to a viewport position.
  type Anchor = { i: number; fx: number; fy: number; vx: number; vy: number };
  function captureAnchor(vx: number, vy: number): Anchor | null {
    if (!sizes.length) return null;
    const y = scroller.scrollTop + vy;
    const i = pageAt(y);
    const h = sizes[i].h * k;
    const w = sizes[i].w * k;
    return {
      i,
      fy: (y - layout.tops[i]) / h,
      fx: (scroller.scrollLeft + vx - pageLeft(i)) / w,
      vx,
      vy,
    };
  }
  function restoreAnchor(a: Anchor | null, vx = a?.vx ?? 0, vy = a?.vy ?? 0) {
    if (!a) return;
    scroller.scrollTop = layout.tops[a.i] + a.fy * sizes[a.i].h * k - vy;
    scroller.scrollLeft = pageLeft(a.i) + a.fx * sizes[a.i].w * k - vx;
  }

  function setZoom(z: number, vx = viewW / 2, vy = viewH / 2, keepFit = false, target?: { x: number; y: number }) {
    const nz = clampZoom(z);
    if (Math.abs(nz - zoom) < 1e-4) return;
    const a = captureAnchor(vx, vy);
    zoom = nz;
    if (!keepFit) fitMode = false;
    flushSync();
    restoreAnchor(a, target?.x ?? vx, target?.y ?? vy);
    scheduleRerender();
  }

  const zoomPct = $derived(Math.round(zoom * 100));

  // ---------- page loading & rendering ----------
  function getPage(i: number): Promise<PDFPageProxy> {
    let p = pageCache.get(i);
    if (!p) {
      p = pdf!.getPage(i + 1);
      pageCache.set(i, p);
      p.then((page) => {
        if (destroyed || knownSize.has(i)) return;
        knownSize.add(i);
        const vp = page.getViewport({ scale: 1 });
        const s = sizes[i];
        if (Math.abs(s.w - vp.width) > 0.5 || Math.abs(s.h - vp.height) > 0.5) updateSize(i, vp.width, vp.height);
      }).catch(() => {});
    }
    return p;
  }

  let pendingSizes: [number, Size][] = [];
  let sizeFlush = 0;
  function updateSize(i: number, w: number, h: number) {
    pendingSizes.push([i, { w, h }]);
    if (!sizeFlush) {
      sizeFlush = requestAnimationFrame(() => {
        sizeFlush = 0;
        const a = captureAnchor(0, padTop);
        const next = sizes.slice();
        for (const [j, s] of pendingSizes) next[j] = s;
        pendingSizes = [];
        sizes = next;
        if (fitMode) zoom = fitZoom();
        flushSync();
        restoreAnchor(a);
      });
    }
  }

  function freePage(i: number) {
    const s = slots[i];
    if (!s) return;
    s.task?.cancel();
    s.textTask?.cancel();
    s.task = null;
    s.textTask = null;
    if (s.canvas) {
      s.canvas.width = s.canvas.height = 0; // release backing store immediately (iOS)
      s.canvas.remove();
      s.canvas = null;
    }
    s.text?.remove();
    s.text = null;
    s.zoom = 0;
    s.rendering = false;
  }

  function pump() {
    if (!pdf || destroyed) return;
    while (active < 2) {
      let best = -1;
      let bestDist = Infinity;
      for (const i of visible) {
        const s = slots[i];
        if (!s || s.rendering || Math.abs(s.zoom - zoom) < 1e-4) continue;
        const d = Math.abs(i - (currentPage - 1));
        if (d < bestDist) { bestDist = d; best = i; }
      }
      if (best < 0) return;
      active++;
      renderPage(best).finally(() => {
        active--;
        pump();
      });
    }
  }

  async function renderPage(i: number) {
    const s = slots[i];
    s.rendering = true;
    const z = zoom;
    try {
      const page = await getPage(i);
      if (destroyed || !visible.has(i) || z !== zoom) return;
      const viewport = page.getViewport({ scale: z * CSS_UNITS });
      const dpr = Math.min(window.devicePixelRatio || 1, 3);
      let out = dpr;
      const area = viewport.width * viewport.height;
      if (area * out * out > MAX_CANVAS_PX) out = Math.sqrt(MAX_CANVAS_PX / area);
      const canvas = document.createElement("canvas");
      canvas.width = Math.floor(viewport.width * out);
      canvas.height = Math.floor(viewport.height * out);
      canvas.className = "pdf-canvas";
      const task = page.render({
        canvas,
        viewport,
        transform: out !== 1 ? [out, 0, 0, out, 0, 0] : undefined,
      });
      s.task?.cancel();
      s.task = task;
      await task.promise;
      s.task = null;
      if (destroyed || !visible.has(i)) {
        canvas.width = canvas.height = 0;
        return;
      }
      // Double-buffer: swap in the new canvas only once it's fully painted (no flash on zoom).
      const old = s.canvas;
      s.el?.prepend(canvas);
      if (old) { old.width = old.height = 0; old.remove(); }
      s.canvas = canvas;
      s.zoom = z;
      void renderText(i, page, viewport, z);
    } catch (e) {
      const name = (e as { name?: string })?.name;
      if (name !== "RenderingCancelledException" && name !== "AbortException") console.warn("render page", i + 1, e);
    } finally {
      s.rendering = false;
    }
  }

  async function renderText(i: number, page: PDFPageProxy, viewport: ReturnType<PDFPageProxy["getViewport"]>, z: number) {
    const s = slots[i];
    try {
      const { TextLayer } = await getPdfjs();
      s.textTask?.cancel();
      const div = document.createElement("div");
      div.className = "textLayer";
      const tl = new TextLayer({ textContentSource: page.streamTextContent(), container: div, viewport });
      s.textTask = tl;
      await tl.render();
      if (s.textTask !== tl || !s.el || s.zoom !== z) return;
      s.text?.remove();
      s.el.append(div);
      s.text = div;
      s.textTask = null;
    } catch {
      /* text layer is best-effort */
    }
  }

  let rerenderTimer: ReturnType<typeof setTimeout> | undefined;
  function scheduleRerender() {
    clearTimeout(rerenderTimer);
    rerenderTimer = setTimeout(pump, 160);
  }

  // Svelte action registering each page placeholder with the observer.
  function pageSlot(el: HTMLDivElement, i: number) {
    slots[i] ??= { el: null, canvas: null, text: null, task: null, textTask: null, zoom: 0, rendering: false };
    slots[i].el = el;
    io?.observe(el);
    return {
      destroy() {
        io?.unobserve(el);
        freePage(i);
        if (slots[i]) slots[i].el = null;
      },
    };
  }

  // ---------- scrolling / current page ----------
  let scrollRaf = 0;
  function onScroll() {
    if (scrollRaf) return;
    scrollRaf = requestAnimationFrame(() => {
      scrollRaf = 0;
      if (!sizes.length) return;
      // The current page is the one at the top of the reading area, unless less than half
      // of it remains visible. (Must agree with goToPage() so restoring never drifts.)
      const st = scroller.scrollTop;
      const y = st + padTop;
      let i = pageAt(y);
      const h = sizes[i].h * k;
      const remaining = layout.tops[i] + h - y;
      if (i < numPages - 1 && remaining < Math.min(h, viewH - padTop) * 0.5) i++;
      let p = i + 1;
      if (st > 0 && st + viewH >= scroller.scrollHeight - 4) p = numPages;
      if (p !== currentPage) currentPage = p;
    });
  }

  function goToPage(p: number, offsetY = 0) {
    if (!numPages) return;
    const n = Math.min(numPages, Math.max(1, Math.round(p)));
    scroller.scrollTop = layout.tops[n - 1] - padTop + offsetY;
    scroller.scrollLeft = (layout.width - viewW) / 2;
    currentPage = n;
  }

  // ---------- progress ----------
  const saver = debounced((p: number) => {
    if (!numPages) return;
    const progress = p >= numPages ? 1 : p / numPages;
    return api.updateBookProgress(book.id, progress, String(p)).catch((e) => console.warn("save progress", e));
  }, 1000);
  $effect(() => {
    const p = currentPage;
    if (ready) saver.call(p);
  });

  async function close() {
    const pending = saver.flush();
    if (pending) await Promise.race([pending, new Promise((r) => setTimeout(r, 800))]);
    onclose();
  }

  // ---------- outline ----------
  type RawOutline = { title: string; dest: unknown; items: RawOutline[] };
  function mapOutline(items: RawOutline[], prefix = ""): TocItem[] {
    return items.map((it, idx) => {
      const id = prefix + idx;
      outlineDest.set(id, it.dest);
      return { id, label: it.title || "Untitled", children: mapOutline(it.items ?? [], id + ".") };
    });
  }
  async function openOutline(item: TocItem) {
    const dest = outlineDest.get(item.id);
    if (!pdf || !dest) return;
    try {
      const explicit = typeof dest === "string" ? await pdf.getDestination(dest) : (dest as unknown[]);
      if (!Array.isArray(explicit)) return;
      const ref = explicit[0];
      const idx =
        typeof ref === "number" ? ref : ref && typeof ref === "object" ? await pdf.getPageIndex(ref as never) : null;
      if (idx == null) return;
      const kind = (explicit[1] as { name?: string } | undefined)?.name;
      const yPdf = kind === "XYZ" ? explicit[3] : kind === "FitH" || kind === "FitBH" ? explicit[2] : null;
      let offset = 0;
      if (typeof yPdf === "number") {
        const page = await getPage(idx);
        const [, y] = page.getViewport({ scale: k }).convertToViewportPoint(0, yPdf);
        offset = Math.max(0, y - 8);
      }
      if (narrow) tocOpen = false;
      goToPage(idx + 1, offset);
    } catch (e) {
      console.warn("outline nav failed", e);
    }
  }

  // ---------- gestures ----------
  function onTap(e: MouseEvent) {
    const sel = window.getSelection();
    if (sel && !sel.isCollapsed) return;
    if ((e.target as HTMLElement).closest("a, button, input")) return;
    chrome = !chrome;
    if (!chrome) jumping = false;
  }

  let pinch: { d0: number; cx0: number; cy0: number; a: Anchor | null; r: number; tx: number; ty: number } | null = null;
  function touchInfo(t: TouchList) {
    const rect = scroller.getBoundingClientRect();
    const [a, b] = [t[0], t[1]];
    return {
      d: Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY),
      cx: (a.clientX + b.clientX) / 2 - rect.left,
      cy: (a.clientY + b.clientY) / 2 - rect.top,
    };
  }
  function touchStart(e: TouchEvent) {
    if (e.touches.length !== 2) return;
    const { d, cx, cy } = touchInfo(e.touches);
    pinch = { d0: Math.max(d, 1), cx0: cx, cy0: cy, a: captureAnchor(cx, cy), r: 1, tx: 0, ty: 0 };
    content.style.transformOrigin = `${scroller.scrollLeft + cx}px ${scroller.scrollTop + cy}px`;
    content.style.willChange = "transform";
  }
  function touchMove(e: TouchEvent) {
    if (!pinch || e.touches.length !== 2) return;
    e.preventDefault();
    const { d, cx, cy } = touchInfo(e.touches);
    pinch.r = Math.min(MAX_ZOOM / zoom, Math.max(MIN_ZOOM / zoom, d / pinch.d0));
    pinch.tx = cx - pinch.cx0;
    pinch.ty = cy - pinch.cy0;
    content.style.transform = `translate(${pinch.tx}px, ${pinch.ty}px) scale(${pinch.r})`;
  }
  function touchEnd(e: TouchEvent) {
    if (!pinch || e.touches.length >= 2) return;
    const p = pinch;
    pinch = null;
    content.style.transform = "";
    content.style.willChange = "";
    if (Math.abs(p.r - 1) < 0.01) return;
    const a = p.a;
    const nz = clampZoom(zoom * p.r);
    zoom = nz;
    fitMode = false;
    flushSync();
    restoreAnchor(a, p.cx0 + p.tx, p.cy0 + p.ty);
    scheduleRerender();
  }
  function onWheel(e: WheelEvent) {
    if (!(e.ctrlKey || e.metaKey)) return;
    e.preventDefault();
    const rect = scroller.getBoundingClientRect();
    const dy = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
    setZoom(zoom * Math.exp(-dy * 0.0018), e.clientX - rect.left, e.clientY - rect.top);
  }

  function onKey(e: KeyboardEvent) {
    const t = e.target as HTMLElement;
    if (t?.tagName === "INPUT") return;
    if (e.key === "Escape") {
      if (tocOpen) tocOpen = false;
      else void close();
      return;
    }
    const mod = e.ctrlKey || e.metaKey;
    if (mod && (e.key === "=" || e.key === "+")) { e.preventDefault(); setZoom(zoom * 1.2); }
    else if (mod && e.key === "-") { e.preventDefault(); setZoom(zoom / 1.2); }
    else if (mod && e.key === "0") { e.preventDefault(); fit(); }
    else if (!mod && e.key === "ArrowRight") { e.preventDefault(); goToPage(currentPage + 1); }
    else if (!mod && e.key === "ArrowLeft") { e.preventDefault(); goToPage(currentPage - 1); }
  }

  function fit() {
    fitMode = true;
    setZoom(fitZoom(), viewW / 2, padTop, true);
  }

  function startJump() {
    jumpValue = String(currentPage);
    jumping = true;
  }
  function submitJump(e?: Event) {
    e?.preventDefault();
    const n = parseInt(jumpValue, 10);
    jumping = false;
    if (!Number.isNaN(n)) goToPage(n);
  }
  function focusSelect(el: HTMLInputElement) {
    el.focus();
    el.select();
  }

  // ---------- lifecycle ----------
  onMount(() => {
    // Resolve env(safe-area-inset-*) to pixels for the absolute page layout.
    const probe = document.createElement("div");
    probe.style.cssText = "position:fixed;visibility:hidden;height:var(--safe-top);width:0;padding-bottom:var(--safe-bottom)";
    document.body.append(probe);
    safeTop = probe.offsetHeight - (parseFloat(getComputedStyle(probe).paddingBottom) || 0);
    safeBottom = parseFloat(getComputedStyle(probe).paddingBottom) || 0;
    probe.remove();

    viewW = scroller.clientWidth;
    viewH = scroller.clientHeight;

    io = new IntersectionObserver(
      (entries) => {
        for (const en of entries) {
          const i = Number((en.target as HTMLElement).dataset.i);
          if (en.isIntersecting) {
            visible.add(i);
            getPage(i);
          } else {
            visible.delete(i);
            freePage(i);
          }
        }
        pump();
      },
      { root: scroller, rootMargin: "120% 60% 120% 60%" },
    );
    for (const s of slots) if (s?.el) io.observe(s.el);

    const ro = new ResizeObserver(() => {
      const w = scroller.clientWidth;
      const h = scroller.clientHeight;
      if (w === viewW && h === viewH) return;
      const a = captureAnchor(0, padTop);
      viewW = w;
      viewH = h;
      narrow = window.innerWidth < 600;
      if (fitMode && sizes.length) zoom = fitZoom();
      flushSync();
      restoreAnchor(a);
      scheduleRerender();
    });
    ro.observe(scroller);

    scroller.addEventListener("touchstart", touchStart, { passive: true });
    scroller.addEventListener("touchmove", touchMove, { passive: false });
    scroller.addEventListener("touchend", touchEnd);
    scroller.addEventListener("touchcancel", touchEnd);
    scroller.addEventListener("wheel", onWheel, { passive: false });

    (async () => {
      try {
        const pdfjs = await getPdfjs();
        const task = pdfjs.getDocument(pdfDocOptions(data));
        loadingTask = task;
        const doc = await task.promise;
        if (destroyed) { void task.destroy(); return; }
        pdf = doc;
        const first = await getPage(0);
        const vp = first.getViewport({ scale: 1 });
        knownSize.add(0);
        numPages = doc.numPages;
        sizes = Array.from({ length: doc.numPages }, () => ({ w: vp.width, h: vp.height }));
        zoom = fitZoom();
        flushSync();
        const start = parseInt(book.location, 10);
        if (start > 1) goToPage(start);
        else scroller.scrollLeft = (layout.width - viewW) / 2;
        ready = true;
        scroller.focus({ preventScroll: true });
        doc.getOutline().then((o) => {
          if (!destroyed && o?.length) outline = mapOutline(o as RawOutline[]);
        }).catch(() => {});
      } catch (e) {
        const name = (e as { name?: string })?.name;
        error = name === "PasswordException" ? "This PDF is password-protected." : String((e as Error)?.message ?? e);
      }
    })();

    return () => {
      destroyed = true;
      ro.disconnect();
      io?.disconnect();
      clearTimeout(rerenderTimer);
      cancelAnimationFrame(scrollRaf);
      cancelAnimationFrame(sizeFlush);
      void saver.flush();
      for (let i = 0; i < slots.length; i++) freePage(i);
      void loadingTask?.destroy();
    };
  });
</script>

<svelte:window onkeydown={onKey} />

<div class="pdf" class:invert>
  <ReaderTopBar title={displayTitle(book)} visible={chrome} onback={close}>
    {#snippet actions()}
      {#if outline.length}
        <IconButton icon="toc" label="Contents" active={tocOpen} onclick={() => (tocOpen = !tocOpen)} />
      {/if}
      <IconButton
        icon={invert ? "sun" : "moon"}
        label={invert ? "Normal page colors" : "Dark pages"}
        active={invert}
        onclick={() => (invert = !invert)} />
    {/snippet}
  </ReaderTopBar>

  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div class="scroller" bind:this={scroller} onscroll={onScroll} onclick={onTap} tabindex="0" role="document" aria-label="PDF pages">
    <div class="content" bind:this={content} style:width="{layout.width}px" style:height="{layout.height}px">
      {#each sizes as s, i (i)}
        <div
          class="page"
          data-i={i}
          use:pageSlot={i}
          style:top="{layout.tops[i]}px"
          style:left="{(layout.width - s.w * k) / 2}px"
          style:width="{s.w * k}px"
          style:height="{s.h * k}px"
          style:--total-scale-factor={k}>
          <span class="pno">{i + 1}</span>
        </div>
      {/each}
    </div>
  </div>

  {#if error}
    <div class="error">
      <Icon name="alert" size={28} />
      <p>{error}</p>
      <button class="btn" onclick={close}>Back to library</button>
    </div>
  {:else if !ready}
    <div class="loading"><span class="spinner"></span></div>
  {/if}

  <div class="pill" class:hidden={!chrome || !ready} inert={!chrome || !ready}>
    <IconButton icon="zoom-out" label="Zoom out" onclick={() => setZoom(zoom / 1.25)} disabled={zoom <= MIN_ZOOM} />
    {#if jumping}
      <form class="jump" onsubmit={submitJump}>
        <input
          type="number"
          inputmode="numeric"
          min="1"
          max={numPages}
          bind:value={jumpValue}
          use:focusSelect
          onblur={() => submitJump()}
          aria-label="Go to page" />
        <span>/ {numPages}</span>
      </form>
    {:else}
      <button class="pageind" onclick={startJump} title="Go to page">
        <span class="cur">{currentPage}</span><span class="sep">/</span><span>{numPages}</span>
      </button>
    {/if}
    <IconButton icon="zoom-in" label="Zoom in" onclick={() => setZoom(zoom * 1.25)} disabled={zoom >= MAX_ZOOM} />
    <span class="divider"></span>
    <button class="fit" class:on={fitMode} onclick={fit} title="Fit width" aria-label="Fit width">
      {#if fitMode}<Icon name="fit-width" size={20} />{:else}<span class="zp">{zoomPct}%</span>{/if}
    </button>
  </div>

  <ReaderPanel open={tocOpen} title="Contents" side="left" onclose={() => (tocOpen = false)}>
    <TocList items={outline} onselect={openOutline} />
  </ReaderPanel>
</div>

<style>
  .pdf { position: absolute; inset: 0; background: var(--bg-sunken); overflow: hidden; }
  .scroller {
    position: absolute; inset: 0; overflow: auto; -webkit-overflow-scrolling: touch;
    overscroll-behavior: contain; outline: none; overflow-anchor: none;
    touch-action: pan-x pan-y;
  }
  .content { position: relative; transform-origin: 0 0; }
  .page {
    position: absolute; background: white; overflow: hidden;
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--fg) 12%, transparent);
    --scale-round-x: 1px; --scale-round-y: 1px;
  }
  .invert .page { filter: invert(.92) hue-rotate(180deg); box-shadow: none; }
  .pno {
    position: absolute; inset: 0; display: grid; place-items: center; color: rgba(0,0,0,.18);
    font-size: 15px; font-variant-numeric: tabular-nums; pointer-events: none;
  }
  .page :global(.pdf-canvas) { position: absolute; inset: 0; z-index: 1; width: 100%; height: 100%; display: block; }

  /* pdf.js text layer (subset of pdf_viewer.css) — transparent, selectable text over the canvas */
  .page :global(.textLayer) {
    position: absolute; inset: 0; overflow: clip; opacity: 1; line-height: 1; text-align: initial;
    -webkit-text-size-adjust: none; text-size-adjust: none; forced-color-adjust: none;
    transform-origin: 0 0; caret-color: CanvasText; z-index: 2;
    --min-font-size: 1;
    --text-scale-factor: calc(var(--total-scale-factor) * var(--min-font-size));
    --min-font-size-inv: calc(1 / var(--min-font-size));
  }
  .page :global(.textLayer :is(span, br)) {
    color: transparent; position: absolute; white-space: pre; cursor: text; transform-origin: 0% 0%;
    -webkit-user-select: text; user-select: text;
  }
  .page :global(.textLayer > :not(.markedContent)),
  .page :global(.textLayer .markedContent span:not(.markedContent)) {
    z-index: 1; --font-height: 0; font-size: calc(var(--text-scale-factor) * var(--font-height));
    --scale-x: 1; --rotate: 0deg;
    transform: rotate(var(--rotate)) scaleX(var(--scale-x)) scale(var(--min-font-size-inv));
  }
  .page :global(.textLayer .markedContent) { display: contents; }
  .page :global(.textLayer span[role="img"]) { user-select: none; cursor: default; }
  .page :global(.textLayer ::selection) { background: rgba(0, 100, 255, .28); color: transparent; }
  .page :global(.textLayer br::selection) { background: transparent; }
  .page :global(.textLayer .endOfContent) {
    display: block; position: absolute; inset: 100% 0 0; z-index: 0; cursor: default; user-select: none;
  }

  .pill {
    position: absolute; z-index: 30; left: 50%; bottom: calc(14px + var(--safe-bottom));
    transform: translateX(-50%); display: flex; align-items: center; gap: 2px; padding: 4px;
    background: color-mix(in srgb, var(--bg-elev) 88%, transparent); color: var(--fg);
    backdrop-filter: blur(20px) saturate(1.6); -webkit-backdrop-filter: blur(20px) saturate(1.6);
    border: 1px solid var(--border); border-radius: var(--radius-m); box-shadow: var(--shadow);
    transition: transform .28s var(--ease), opacity .2s var(--ease);
  }
  .pill.hidden { transform: translate(-50%, calc(100% + 24px + var(--safe-bottom))); opacity: 0; }
  .pageind {
    min-width: 88px; height: 44px; padding: 0 10px; border-radius: var(--radius-s); font-variant-numeric: tabular-nums;
    font-size: 14px; color: var(--fg-muted); display: inline-flex; align-items: center; justify-content: center; gap: 4px;
  }
  .pageind:hover { background: var(--bg-hover); }
  .pageind .cur { color: var(--fg); font-weight: 600; }
  .sep { opacity: .5; }
  .jump { display: flex; align-items: center; gap: 6px; padding: 0 6px; color: var(--fg-muted); font-size: 14px; font-variant-numeric: tabular-nums; }
  .jump input {
    width: 64px; height: 34px; border-radius: var(--radius-m); border: 1px solid var(--accent); background: var(--bg);
    text-align: center; font-size: 16px; outline: none; user-select: text; -moz-appearance: textfield; appearance: textfield;
  }
  .jump input::-webkit-inner-spin-button, .jump input::-webkit-outer-spin-button { -webkit-appearance: none; margin: 0; }
  .divider { width: 1px; height: 22px; background: var(--border); margin: 0 2px; }
  .fit {
    min-width: 44px; height: 44px; padding: 0 8px; border-radius: var(--radius-s); display: grid; place-items: center;
    color: var(--fg-muted); font-size: 12.5px; font-weight: 600; font-variant-numeric: tabular-nums;
  }
  .fit:hover { background: var(--bg-hover); color: var(--fg); }
  .fit.on { color: var(--accent); background: var(--accent-soft); }

  .loading, .error { position: absolute; inset: 0; display: grid; place-items: center; z-index: 20; pointer-events: none; }
  .error {
    pointer-events: auto; background: var(--bg); color: var(--fg-muted); text-align: center; padding: 24px;
    align-content: center; gap: 8px; justify-items: center;
  }
  .error p { max-width: 360px; margin: 0 0 8px; user-select: text; }
  .btn { min-height: 44px; padding: 0 18px; border-radius: var(--radius-m); font-weight: 600; background: var(--bg-sunken); color: var(--fg); }
  .spinner {
    width: 26px; height: 26px; border-radius: 50%; border: 2.5px solid var(--fg-faint); border-top-color: var(--accent);
    animation: spin .8s linear infinite;
  }
  @keyframes spin { to { transform: rotate(360deg); } }
</style>
