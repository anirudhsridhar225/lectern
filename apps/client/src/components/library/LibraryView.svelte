<script lang="ts">
  import { onMount } from "svelte";
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import { api, type Book } from "../../lib/api";
  import { nav, dataVersion } from "../../lib/nav.svelte";
  import { enrichBook } from "../../lib/bookmeta";
  import BookCard from "./BookCard.svelte";
  import BookMenu from "./BookMenu.svelte";
  import Dialog from "../common/Dialog.svelte";
  import Icon from "../common/Icon.svelte";
  import type { PressPoint } from "./longpress";
  import { displayTitle, type MenuItem } from "./util";
  import { confirmDialog } from "../../lib/ui.svelte";
  import { errMsg } from "../../lib/util";

  type Filter = "all" | "epub" | "pdf";
  type Sort = "opened" | "added" | "title";
  type Layout = "grid" | "list";

  const pref = (k: string, d: string) => localStorage.getItem(`lectern.library.${k}`) ?? d;

  let books = $state<Book[]>([]);
  let loading = $state(true);
  let loadError = $state<string | null>(null);
  let query = $state("");
  let filter = $state<Filter>(pref("filter", "all") as Filter);
  let sort = $state<Sort>(pref("sort", "opened") as Sort);
  let layout = $state<Layout>(pref("layout", "grid") as Layout);
  let importing = $state<{ done: number; total: number } | null>(null);
  let dropping = $state(false);
  let menu = $state<{ book: Book; x: number; y: number } | null>(null);
  let editing = $state<{ book: Book; title: string; author: string } | null>(null);
  let deleting = $state<Book | null>(null);
  let busy = $state(false);
  let toast = $state<{ text: string; error?: boolean } | null>(null);
  let toastTimer: ReturnType<typeof setTimeout> | undefined;

  $effect(() => {
    localStorage.setItem("lectern.library.filter", filter);
    localStorage.setItem("lectern.library.sort", sort);
    localStorage.setItem("lectern.library.layout", layout);
  });

  function showToast(text: string, error = false) {
    toast = { text, error };
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toast = null), error ? 5000 : 2600);
  }

  let loadSeq = 0;
  async function load() {
    const seq = ++loadSeq;
    try {
      const list = await api.listBooks();
      if (seq !== loadSeq) return;
      books = list;
      loadError = null;
      queueBackfill(list);
    } catch (e) {
      if (seq !== loadSeq) return;
      loadError = String(e);
    } finally {
      if (seq === loadSeq) loading = false;
    }
  }

  // Reload on mount, after sync pulls new data, and when the reader closes (progress changed).
  $effect(() => {
    dataVersion.n;
    if (nav.openBook === null) load();
  });

  // ---------- metadata backfill (books without a cover, once per device) ----------
  const TRIED_KEY = "lectern.library.metaTried";
  const tried = new Set<string>(JSON.parse(localStorage.getItem(TRIED_KEY) || "[]"));
  let backfillRunning = false;
  function queueBackfill(list: Book[]) {
    if (backfillRunning) return;
    const todo = list.filter((b) => b.local && !b.cover && !tried.has(b.id));
    if (!todo.length) return;
    backfillRunning = true;
    (async () => {
      for (const b of todo) {
        if (importing) break; // the importer handles its own books
        tried.add(b.id);
        localStorage.setItem(TRIED_KEY, JSON.stringify([...tried].slice(-2000)));
        try {
          const updated = await enrichBook(b);
          replaceBook(updated);
        } catch (e) {
          console.warn("backfill failed", b.file_name, e);
        }
        await new Promise((r) => setTimeout(r, 50));
      }
      backfillRunning = false;
    })();
  }

  function replaceBook(b: Book) {
    const i = books.findIndex((x) => x.id === b.id);
    if (i >= 0) books[i] = b;
    else books = [b, ...books];
  }

  // ---------- import ----------
  async function pickAndImport() {
    if (importing) return;
    let paths: string[] = [];
    try {
      const sel = await openDialog({
        multiple: true,
        directory: false,
        title: "Import books",
        filters: [{ name: "Books (EPUB, PDF)", extensions: ["epub", "pdf", "application/epub+zip", "application/pdf"] }],
      });
      paths = sel == null ? [] : Array.isArray(sel) ? sel : [sel];
    } catch (e) {
      showToast(`Couldn't open file picker: ${e}`, true);
      return;
    }
    await importPaths(paths);
  }

  async function importPaths(paths: string[]) {
    if (!paths.length || importing) return;
    importing = { done: 0, total: paths.length };
    const imported: Book[] = [];
    const errors: string[] = [];
    for (const p of paths) {
      try {
        const b = await api.importBook(p);
        replaceBook(b);
        imported.push(b);
      } catch (e) {
        const name = decodeURIComponent(p.split(/[\\/]/).pop() ?? p);
        errors.push(`${name}: ${e}`);
      }
      importing = { done: importing.done + 1, total: paths.length };
    }
    importing = null;
    if (errors.length) {
      showToast(errors.length === 1 ? `Import failed — ${errors[0]}` : `${errors.length} files failed to import`, true);
    } else if (imported.length) {
      showToast(imported.length === 1 ? `Added “${displayTitle(imported[0])}”` : `Added ${imported.length} books`);
    }
    // Extract metadata after all files are in, so the grid fills in progressively.
    for (const b of imported) {
      if (b.cover && b.author && b.title) continue;
      tried.add(b.id);
      try {
        replaceBook(await enrichBook(b));
      } catch (e) {
        console.warn("metadata failed", b.file_name, e);
      }
    }
    localStorage.setItem(TRIED_KEY, JSON.stringify([...tried].slice(-2000)));
  }

  // Desktop drag & drop (Tauri webview event; no-op where unsupported).
  onMount(() => {
    let unlisten: (() => void) | undefined;
    let dead = false;
    (async () => {
      try {
        const { getCurrentWebview } = await import("@tauri-apps/api/webview");
        const un = await getCurrentWebview().onDragDropEvent((ev) => {
          const p = ev.payload;
          if (p.type === "enter" || p.type === "over") dropping = true;
          else if (p.type === "leave") dropping = false;
          else if (p.type === "drop") {
            dropping = false;
            const files = p.paths.filter((x) => /\.(epub|pdf)$/i.test(x));
            if (files.length) importPaths(files);
            else if (p.paths.length) showToast("Only EPUB and PDF files can be imported", true);
          }
        });
        if (dead) un();
        else unlisten = un;
      } catch {
        /* not running in Tauri, or drag-drop unsupported */
      }
    })();
    return () => {
      dead = true;
      unlisten?.();
    };
  });

  // ---------- derived lists ----------
  const filtered = $derived.by(() => {
    const q = query.trim().toLowerCase();
    let list = books.filter((b) => filter === "all" || b.kind === filter);
    if (q) {
      list = list.filter((b) =>
        `${displayTitle(b)} ${b.author} ${b.file_name}`.toLowerCase().includes(q),
      );
    }
    const by = [...list];
    if (sort === "title") {
      by.sort((a, b) => displayTitle(a).localeCompare(displayTitle(b), undefined, { sensitivity: "base", numeric: true }));
    } else if (sort === "added") {
      by.sort((a, b) => b.added_at - a.added_at);
    } else {
      by.sort((a, b) => b.last_opened - a.last_opened || b.added_at - a.added_at);
    }
    return by;
  });

  const continueReading = $derived(
    books
      .filter((b) => b.last_opened > 0 && b.progress < 0.995)
      .sort((a, b) => b.last_opened - a.last_opened)
      .slice(0, 8),
  );
  const showContinue = $derived(!query.trim() && filter === "all" && continueReading.length > 0 && books.length > 1);
  const counts = $derived({
    all: books.length,
    epub: books.filter((b) => b.kind === "epub").length,
    pdf: books.filter((b) => b.kind === "pdf").length,
  });

  // ---------- actions ----------
  function openBook(b: Book) {
    nav.openBook = b;
  }
  function openMenu(b: Book, p: PressPoint) {
    menu = { book: b, x: p.x, y: p.y };
  }
  const menuItems = $derived<MenuItem[]>(
    menu
      ? [
          { label: "Open", icon: "book-open", action: () => openBook(menu!.book) },
          {
            label: "Edit info",
            icon: "edit",
            action: () => {
              const b = menu!.book;
              editing = { book: b, title: displayTitle(b), author: b.author };
            },
          },
          ...syncItems(menu.book),
          { label: "Delete", icon: "trash", danger: true, action: () => (deleting = menu!.book) },
        ]
      : [],
  );

  // ---------- selective sync ----------
  function syncItems(b: Book): MenuItem[] {
    const items: MenuItem[] =
      b.scope === "local"
        ? [{ label: "Sync to my devices", icon: "cloud", action: () => setScope(b, "synced") }]
        : [{ label: "Keep on this device only", icon: "device", action: () => keepLocal(b) }];
    if (b.local && b.scope === "synced") items.push({ label: "Remove download", icon: "cloud-off", action: () => removeDownload(b) });
    return items;
  }

  async function keepLocal(b: Book) {
    const ok = await confirmDialog({
      title: `Keep “${displayTitle(b)}” on this device only?`,
      message:
        "It stops syncing from now on, along with your reading progress. Copies already on your other devices stay there but won't get updates.",
      confirmLabel: "Keep on this device",
    });
    if (ok) await setScope(b, "local");
  }

  async function setScope(b: Book, scope: Book["scope"]) {
    try {
      await api.setScope("book", b.id, scope);
      showToast(scope === "local" ? "Kept on this device only" : "Syncing to your devices");
      await load();
    } catch (e) {
      showToast(`Couldn't change that: ${errMsg(e)}`, true);
    }
  }

  async function removeDownload(b: Book) {
    const ok = await confirmDialog({
      title: "Remove the download?",
      message: `“${displayTitle(b)}” stays in your library with your progress, and downloads again when you open it.`,
      confirmLabel: "Remove download",
    });
    if (!ok) return;
    try {
      await api.removeDownload(b.id);
      showToast("Download removed");
      await load();
    } catch (e) {
      showToast(errMsg(e), true);
    }
  }

  async function saveEdit(e?: SubmitEvent) {
    e?.preventDefault();
    if (!editing || busy) return;
    const { book, title, author } = editing;
    busy = true;
    try {
      const t = title.trim() || displayTitle(book);
      await api.updateBookMeta(book.id, { title: t, author: author.trim() });
      replaceBook({ ...book, title: t, author: author.trim() });
      editing = null;
    } catch (err) {
      showToast(`Couldn't save: ${err}`, true);
    } finally {
      busy = false;
    }
  }

  async function confirmDelete() {
    if (!deleting || busy) return;
    const b = deleting;
    busy = true;
    try {
      await api.deleteBook(b.id);
      books = books.filter((x) => x.id !== b.id);
      deleting = null;
      showToast(`Deleted “${displayTitle(b)}”`);
    } catch (err) {
      showToast(`Couldn't delete: ${err}`, true);
    } finally {
      busy = false;
    }
  }

  const filters: { id: Filter; label: string }[] = [
    { id: "all", label: "All" },
    { id: "epub", label: "EPUB" },
    { id: "pdf", label: "PDF" },
  ];
</script>

<div class="library">
  <header class="head">
    <div class="titlebar">
      <button class="menu-btn" aria-label="Open navigation" onclick={() => (nav.drawerOpen = true)}>
        <Icon name="menu" />
      </button>
      <h1>Library</h1>
      <div class="tools">
        <label class="search">
          <Icon name="search" size={17} />
          <input
            type="search"
            placeholder="Search title or author"
            bind:value={query}
            autocomplete="off"
            spellcheck="false"
            enterkeyhint="search" />
          {#if query}
            <button class="clear" aria-label="Clear search" onclick={() => (query = "")}><Icon name="x" size={14} stroke={2.2} /></button>
          {/if}
        </label>
        <div class="row">
          <div class="seg" role="tablist" aria-label="Filter by type">
            {#each filters as f}
              <button role="tab" aria-selected={filter === f.id} class:on={filter === f.id} onclick={() => (filter = f.id)}>
                {f.label}
                {#if counts[f.id] && f.id !== "all"}<span class="n">{counts[f.id]}</span>{/if}
              </button>
            {/each}
          </div>
          <label class="sort" title="Sort">
            <Icon name="sort" size={17} />
            <select bind:value={sort} aria-label="Sort by">
              <option value="opened">Recently opened</option>
              <option value="added">Recently added</option>
              <option value="title">Title</option>
            </select>
            <span class="sort-label">{sort === "opened" ? "Recent" : sort === "added" ? "Added" : "Title"}</span>
          </label>
          <button
            class="view-btn"
            aria-label={layout === "grid" ? "Show as list" : "Show as grid"}
            title={layout === "grid" ? "List view" : "Grid view"}
            onclick={() => (layout = layout === "grid" ? "list" : "grid")}>
            <Icon name={layout === "grid" ? "list" : "grid"} size={19} />
          </button>
        </div>
      </div>
      <button class="import" onclick={pickAndImport} disabled={!!importing} aria-label="Import books">
        {#if importing}
          <span class="spinner"></span>
          <span class="import-label">{importing.done}/{importing.total}</span>
        {:else}
          <Icon name="plus" size={18} stroke={2.2} />
          <span class="import-label">Import</span>
        {/if}
      </button>
    </div>
  </header>

  <main class="content">
    {#if loading}
      <div class="grid skeleton" aria-hidden="true">
        {#each Array(8) as _}
          <div><div class="sk-cover"></div><div class="sk-line"></div><div class="sk-line short"></div></div>
        {/each}
      </div>
    {:else if loadError && !books.length}
      <div class="empty">
        <div class="empty-icon err"><Icon name="alert" size={30} /></div>
        <h2>Couldn't load your library</h2>
        <p class="sub">{loadError}</p>
        <button class="btn" onclick={() => { loading = true; load(); }}>Try again</button>
      </div>
    {:else if !books.length}
      <div class="empty">
        <svg class="shelf-art" viewBox="0 0 220 120" aria-hidden="true">
          <rect x="34" y="22" width="26" height="82" rx="3" class="b1" />
          <rect x="64" y="34" width="20" height="70" rx="3" class="b2" />
          <rect x="88" y="16" width="30" height="88" rx="3" class="b3" />
          <rect x="124" y="30" width="22" height="74" rx="3" class="b2" transform="rotate(10 135 104)" />
          <rect x="156" y="40" width="28" height="64" rx="3" class="b1" opacity=".5" stroke-dasharray="5 4" />
          <path d="M18 106h184" class="shelf" />
        </svg>
        <h2>Your shelf is empty</h2>
        <p class="sub">Import EPUB and PDF files to start reading. Your books and reading progress sync across all your devices.</p>
        <button class="btn primary" onclick={pickAndImport} disabled={!!importing}>
          <Icon name="plus" size={18} stroke={2.2} /> Import books
        </button>
        <p class="hint">You can also drag files onto this window.</p>
      </div>
    {:else}
      {#if showContinue}
        <section class="continue">
          <h2 class="section-title">Continue reading</h2>
          <div class="continue-row">
            {#each continueReading as b (b.id)}
              <div class="continue-item"><BookCard book={b} layout="continue" onopen={openBook} onmenu={openMenu} /></div>
            {/each}
          </div>
        </section>
      {/if}

      {#if showContinue}
        <h2 class="section-title all-title">All books <span class="count">{filtered.length}</span></h2>
      {/if}

      {#if !filtered.length}
        <div class="empty small">
          <div class="empty-icon"><Icon name="search" size={26} /></div>
          <h2>No matches</h2>
          <p class="sub">
            {#if query}Nothing in your library matches “{query.trim()}”{:else}No {filter.toUpperCase()} books yet{/if}
          </p>
          <button class="btn" onclick={() => { query = ""; filter = "all"; }}>Show all books</button>
        </div>
      {:else if layout === "grid"}
        <div class="grid">
          {#each filtered as b (b.id)}
            <BookCard book={b} layout="grid" onopen={openBook} onmenu={openMenu} />
          {/each}
        </div>
      {:else}
        <div class="list">
          {#each filtered as b (b.id)}
            <BookCard book={b} layout="list" onopen={openBook} onmenu={openMenu} />
          {/each}
        </div>
      {/if}
    {/if}
  </main>

  {#if dropping}
    <div class="drop-overlay" aria-hidden="true">
      <div class="drop-card"><Icon name="import" size={34} /><span>Drop EPUB or PDF files to import</span></div>
    </div>
  {/if}

  {#if toast}
    <div class="toast" class:error={toast.error} role="status">{toast.text}</div>
  {/if}
</div>

{#if menu}
  <BookMenu book={menu.book} x={menu.x} y={menu.y} items={menuItems} onclose={() => (menu = null)} />
{/if}

{#if editing}
  <Dialog open title="Edit info" onclose={() => (editing = null)}>
    <form class="form" id="edit-form" onsubmit={saveEdit}>
      <label>
        <span>Title</span>
        <input bind:value={editing.title} placeholder={displayTitle(editing.book)} />
      </label>
      <label>
        <span>Author</span>
        <input bind:value={editing.author} placeholder="Unknown author" />
      </label>
      <p class="file">{editing.book.file_name}</p>
    </form>
    {#snippet actions()}
      <button class="btn" onclick={() => (editing = null)}>Cancel</button>
      <button class="btn primary" type="submit" form="edit-form" disabled={busy}>Save</button>
    {/snippet}
  </Dialog>
{/if}

{#if deleting}
  <Dialog open title="Delete book?" onclose={() => (deleting = null)}>
    <p class="confirm">“{displayTitle(deleting)}” and its reading progress will be removed from your library.</p>
    {#snippet actions()}
      <button class="btn" onclick={() => (deleting = null)}>Cancel</button>
      <button class="btn danger" onclick={confirmDelete} disabled={busy}>Delete</button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .library {
    height: 100%; overflow-y: auto; overflow-x: hidden; -webkit-overflow-scrolling: touch;
    position: relative; container-type: inline-size; container-name: lib; background: var(--bg);
  }

  /* ---------- header ---------- */
  .head { padding: calc(var(--safe-top) + 8px) 16px 4px; }
  .titlebar {
    display: grid; align-items: center; column-gap: 4px; row-gap: 10px;
    grid-template-columns: auto 1fr auto;
    grid-template-areas: "menu title import" "tools tools tools";
  }
  .menu-btn { grid-area: menu; width: 44px; height: 44px; display: grid; place-items: center; border-radius: 999px; color: var(--fg-muted); margin-left: -10px; }
  .menu-btn:hover { background: var(--bg-hover); }
  h1 { grid-area: title; margin: 0; font-size: 28px; font-weight: 700; letter-spacing: -.025em; line-height: 1.1; }
  .tools { grid-area: tools; display: flex; flex-direction: column; gap: 10px; min-width: 0; }
  .row { display: flex; gap: 8px; align-items: center; }
  .import {
    grid-area: import; display: inline-flex; align-items: center; gap: 6px; height: 40px; padding: 0 16px 0 13px;
    border-radius: 999px; background: var(--accent); color: var(--accent-fg); font-weight: 600; font-size: 14px;
    transition: transform .1s var(--ease), filter .15s; white-space: nowrap; justify-self: end;
  }
  .import:hover { filter: brightness(1.06); }
  .import:active { transform: scale(.96); }
  .import:disabled { opacity: .8; cursor: progress; }
  .import-label { font-variant-numeric: tabular-nums; }

  .search {
    display: flex; align-items: center; gap: 8px; height: 40px; padding: 0 6px 0 12px;
    background: var(--bg-sunken); border-radius: var(--radius-m); color: var(--fg-faint);
    border: 1px solid transparent; transition: border-color .15s, background-color .15s;
  }
  .search:focus-within { border-color: var(--accent); background: var(--bg-elev); }
  .search input { flex: 1; min-width: 0; border: 0; outline: 0; background: none; height: 100%; font-size: 15px; color: var(--fg); user-select: text; }
  .search input::-webkit-search-cancel-button { display: none; }
  .clear { width: 28px; height: 28px; display: grid; place-items: center; border-radius: 999px; background: var(--fg-faint); color: var(--bg); flex: none; transform: scale(.8); }

  .seg { display: flex; padding: 3px; background: var(--bg-sunken); border-radius: var(--radius-m); flex: 1; max-width: 300px; }
  .seg button {
    flex: 1; height: 34px; border-radius: 7px; font-size: 13.5px; font-weight: 550; color: var(--fg-muted);
    display: inline-flex; align-items: center; justify-content: center; gap: 5px; padding: 0 10px;
    transition: background-color .18s var(--ease), color .18s var(--ease), box-shadow .18s;
  }
  .seg button.on { background: var(--bg-elev); color: var(--fg); box-shadow: 0 1px 3px rgba(0,0,0,.1); }
  .seg .n { font-size: 11px; color: var(--fg-faint); font-variant-numeric: tabular-nums; }

  .sort {
    position: relative; display: inline-flex; align-items: center; gap: 6px; height: 40px; padding: 0 12px;
    border-radius: var(--radius-m); color: var(--fg-muted); font-size: 13.5px; font-weight: 550; cursor: pointer;
    margin-left: auto;
  }
  .sort:hover { background: var(--bg-hover); color: var(--fg); }
  .sort select { position: absolute; inset: 0; opacity: 0; cursor: pointer; width: 100%; font-size: 16px; }
  .sort:focus-within { outline: 2px solid var(--accent); outline-offset: -2px; }
  .view-btn { width: 40px; height: 40px; display: grid; place-items: center; border-radius: var(--radius-m); color: var(--fg-muted); flex: none; }
  .view-btn:hover { background: var(--bg-hover); color: var(--fg); }

  @container lib (min-width: 760px) {
    .head {
      position: sticky; top: 0; z-index: 5; padding: calc(var(--safe-top) + 12px) 28px 12px;
      background: color-mix(in srgb, var(--bg) 82%, transparent);
      backdrop-filter: blur(18px) saturate(1.6); -webkit-backdrop-filter: blur(18px) saturate(1.6);
    }
    .titlebar { grid-template-columns: auto auto 1fr auto; grid-template-areas: "menu title tools import"; column-gap: 16px; }
    .menu-btn { display: none; }
    .tools { flex-direction: row; align-items: center; justify-content: flex-end; gap: 10px; }
    .search { width: min(300px, 100%); flex: 0 1 300px; }
    .row { flex: none; }
    .seg { width: 230px; flex: none; }
    .sort { margin-left: 0; }
    h1 { font-size: 26px; }
  }
  @container lib (max-width: 380px) {
    .sort-label { display: none; }
    .sort { padding: 0 10px; }
  }
  /* The shell may hide our hamburger on desktop; on narrow screens it opens nav.drawerOpen. */

  /* ---------- content ---------- */
  .content { padding: 8px 16px calc(32px + var(--safe-bottom)); }
  @container lib (min-width: 760px) { .content { padding: 8px 28px calc(48px + var(--safe-bottom)); } }

  .section-title { font-size: 13px; font-weight: 650; text-transform: uppercase; letter-spacing: .07em; color: var(--fg-muted); margin: 14px 0 12px; }
  .all-title { margin-top: 26px; display: flex; align-items: baseline; gap: 8px; }
  .count { color: var(--fg-faint); font-weight: 500; letter-spacing: 0; }

  .continue-row {
    display: grid; grid-auto-flow: column; grid-auto-columns: min(300px, 82%); gap: 12px;
    overflow-x: auto; scroll-snap-type: x mandatory; scrollbar-width: none;
    margin: 0 -16px; padding: 2px 16px 10px; scroll-padding-inline: 16px;
  }
  .continue-row::-webkit-scrollbar { display: none; }
  .continue-item { scroll-snap-align: start; min-width: 0; }
  @container lib (min-width: 760px) {
    .continue-row { margin: 0 -28px; padding: 2px 28px 10px; scroll-padding-inline: 28px; grid-auto-columns: 320px; }
  }

  .grid {
    display: grid; gap: 22px 14px;
    grid-template-columns: repeat(auto-fill, minmax(140px, 1fr));
  }
  @container lib (min-width: 520px) { .grid { grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: 28px 20px; } }
  @container lib (min-width: 1100px) { .grid { grid-template-columns: repeat(auto-fill, minmax(168px, 1fr)); gap: 34px 26px; } }

  .list { display: flex; flex-direction: column; margin: 0 -10px; }
  .list > :global(*) + :global(*) { border-top: 1px solid var(--border); }

  /* skeleton */
  .skeleton .sk-cover { aspect-ratio: 2/3; border-radius: 4px 6px 6px 4px; background: var(--bg-sunken); }
  .skeleton .sk-line { height: 11px; border-radius: 4px; background: var(--bg-sunken); margin-top: 10px; width: 85%; }
  .skeleton .sk-line.short { width: 55%; margin-top: 6px; }
  .skeleton > div { animation: pulse 1.4s ease-in-out infinite; }
  @keyframes pulse { 50% { opacity: .5; } }

  /* empty */
  .empty {
    display: flex; flex-direction: column; align-items: center; text-align: center;
    padding: 9vh 12px 40px; max-width: 420px; margin: 0 auto;
  }
  .empty.small { padding-top: 6vh; }
  .empty h2 { margin: 18px 0 6px; font-size: 20px; font-weight: 650; letter-spacing: -.01em; }
  .sub { margin: 0 0 22px; color: var(--fg-muted); line-height: 1.5; user-select: text; overflow-wrap: anywhere; }
  .hint { color: var(--fg-faint); font-size: 13px; margin: 16px 0 0; }
  @media (pointer: coarse) { .hint { display: none; } }
  .empty-icon { width: 64px; height: 64px; border-radius: 20px; display: grid; place-items: center; background: var(--bg-sunken); color: var(--fg-muted); }
  .empty-icon.err { color: var(--accent); background: var(--accent-soft); }
  .shelf-art { width: 220px; max-width: 70%; }
  .shelf-art rect { stroke: var(--fg-faint); stroke-width: 1.5; }
  .shelf-art .b1 { fill: var(--accent-soft); stroke: var(--accent); }
  .shelf-art .b2 { fill: var(--bg-sunken); }
  .shelf-art .b3 { fill: var(--bg-elev); }
  .shelf-art .shelf { stroke: var(--fg-muted); stroke-width: 2.5; stroke-linecap: round; fill: none; }

  .btn {
    display: inline-flex; align-items: center; justify-content: center; gap: 7px; min-height: 44px; padding: 0 18px;
    border-radius: var(--radius-m); font-weight: 600; background: var(--bg-sunken); color: var(--fg);
    transition: filter .15s, transform .1s var(--ease);
  }
  .btn:hover { filter: brightness(.97); }
  .btn:active { transform: scale(.97); }
  .btn.primary { background: var(--accent); color: var(--accent-fg); }
  .btn.danger { background: var(--accent); color: var(--accent-fg); }
  .btn:disabled { opacity: .6; }

  .spinner {
    width: 16px; height: 16px; border-radius: 50%; border: 2px solid currentColor; border-right-color: transparent;
    animation: spin .7s linear infinite;
  }
  @keyframes spin { to { transform: rotate(360deg); } }

  /* drop + toast */
  .drop-overlay {
    position: absolute; inset: 0; z-index: 20; display: grid; place-items: center; padding: 24px;
    background: color-mix(in srgb, var(--bg) 70%, transparent); backdrop-filter: blur(4px);
    animation: fade .15s var(--ease);
  }
  .drop-card {
    display: flex; flex-direction: column; align-items: center; gap: 12px; padding: 40px 48px;
    border: 2px dashed var(--accent); border-radius: var(--radius-l); color: var(--accent); font-weight: 600;
    background: var(--accent-soft);
  }
  .toast {
    position: fixed; left: 50%; bottom: calc(20px + var(--safe-bottom)); transform: translateX(-50%);
    z-index: 70; max-width: min(92vw, 480px); padding: 11px 18px; border-radius: 999px;
    background: var(--fg); color: var(--bg); font-size: 14px; font-weight: 500; box-shadow: var(--shadow);
    animation: toast .25s var(--ease); white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
  }
  .toast.error { background: var(--accent); color: var(--accent-fg); white-space: normal; border-radius: var(--radius-m); }
  @keyframes toast { from { opacity: 0; transform: translate(-50%, 12px); } }
  @keyframes fade { from { opacity: 0; } }

  /* dialogs */
  .form { display: flex; flex-direction: column; gap: 14px; }
  .form label { display: flex; flex-direction: column; gap: 6px; font-size: 13px; color: var(--fg-muted); font-weight: 550; }
  .form input {
    height: 44px; padding: 0 12px; border-radius: var(--radius-m); border: 1px solid var(--border);
    background: var(--bg); font-size: 16px; color: var(--fg); outline: none; user-select: text;
  }
  .form input:focus { border-color: var(--accent); box-shadow: 0 0 0 3px var(--accent-soft); }
  .file { margin: 0; font-size: 12px; color: var(--fg-faint); overflow-wrap: anywhere; }
  .confirm { margin: 0; color: var(--fg-muted); line-height: 1.5; }
</style>
