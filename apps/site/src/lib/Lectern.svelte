<script lang="ts">
  // The hero: a flat mock of the reader, switchable between the three kinds
  // of thing Lectern opens.
  type Mode = "feed" | "book" | "pdf";

  const modes: { id: Mode; label: string; status: string }[] = [
    { id: "feed", label: "Feeds", status: "14 unread" },
    { id: "book", label: "EPUB", status: "Chapter 1 · 3%" },
    { id: "pdf", label: "PDF", status: "Page 4 of 18" },
  ];

  let mode = $state<Mode>("book");
  const current = $derived(modes.find((m) => m.id === mode)!);

  const tabs: HTMLButtonElement[] = [];

  function onkeydown(e: KeyboardEvent) {
    const i = modes.findIndex((m) => m.id === mode);
    let next = -1;
    if (e.key === "ArrowRight") next = (i + 1) % modes.length;
    else if (e.key === "ArrowLeft") next = (i - 1 + modes.length) % modes.length;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = modes.length - 1;
    if (next < 0) return;
    e.preventDefault();
    mode = modes[next].id;
    tabs[next]?.focus();
  }
</script>

<figure class="app" aria-label="Preview of the Lectern reader">
  <div class="bar">
    <div class="tabs" role="tablist" aria-label="What to read" tabindex="-1" {onkeydown}>
      {#each modes as m, i (m.id)}
        <button
          bind:this={tabs[i]}
          id="tab-{m.id}"
          role="tab"
          aria-selected={mode === m.id}
          aria-controls="panel-{m.id}"
          tabindex={mode === m.id ? 0 : -1}
          onclick={() => (mode = m.id)}
        >
          {m.label}
        </button>
      {/each}
    </div>
  </div>

  <div class="surface">
    <div class={["panel", { on: mode === "feed" }]} id="panel-feed" role="tabpanel" aria-labelledby="tab-feed" hidden={mode !== "feed"}>
      <ul class="feed">
        <li class="unread">
          <span class="src">The Marginalia</span>
          <span class="title">Notes on reading slowly on a fast internet</span>
        </li>
        <li class="unread">
          <span class="src">Low Tech Weekly</span>
          <span class="title">A solar-powered website, five years in</span>
        </li>
        <li>
          <span class="src">Field Notes</span>
          <span class="title">Why your bookshelf should live on your own disk</span>
        </li>
        <li>
          <span class="src">The Marginalia</span>
          <span class="title">Against the infinite scroll</span>
        </li>
      </ul>
    </div>

    <div class={["panel", "book", { on: mode === "book" }]} id="panel-book" role="tabpanel" aria-labelledby="tab-book" hidden={mode !== "book"}>
      <p class="running">Moby-Dick</p>
      <h3>Loomings</h3>
      <p>
        Call me Ishmael. Some years ago, never mind how long precisely, having little or no money in my purse,
        and nothing particular to interest me on shore, I thought I would sail about a little and see the
        watery part of the world.
      </p>
      <p>
        It is a way I have of driving off the spleen and regulating the circulation.
      </p>
    </div>

    <div class={["panel", "pdf", { on: mode === "pdf" }]} id="panel-pdf" role="tabpanel" aria-labelledby="tab-pdf" hidden={mode !== "pdf"}>
      <div class="sheet">
        <p class="paper-title">Local-first software</p>
        <p class="paper-sub">You own your data, in spite of the cloud</p>
        <div class="cols">
          <p><b>Abstract.</b> Cloud apps make collaboration easy, but the data lives on someone else's
          computer. We look at software that keeps the primary copy on your own devices.</p>
          <p>Offline work is the default, and syncing between devices is something you choose to do.</p>
        </div>
      </div>
    </div>
  </div>

  <div class="foot">
    <p class="status" aria-live="polite">{current.status}</p>
    <p class="local"><span class="dot" aria-hidden="true"></span>On this device</p>
  </div>
</figure>

<style>
  .app {
    margin: 0;
    width: 100%;
    max-width: 36rem;
    justify-self: end;
    background: var(--surface-1);
    border: 1px solid var(--border);
    border-radius: 8px;
    overflow: hidden;
  }

  .bar {
    padding: 0.75rem;
    border-bottom: 1px solid var(--border);
  }
  .tabs {
    display: flex;
    gap: 0.5rem;
  }
  .tabs button {
    font: 700 var(--t-sm) / 1 var(--sans);
    color: var(--ink);
    background: var(--surface-3);
    border: 0;
    border-radius: 999px;
    padding: 0.7rem 1.1rem;
    cursor: pointer;
    transition: background-color 0.15s var(--ease);
  }
  .tabs button:hover {
    background: var(--border);
  }
  .tabs button[aria-selected="true"] {
    background: var(--accent);
    color: var(--accent-fg);
  }

  /* Panels share one grid cell, so the surface keeps the tallest panel's height. */
  .surface {
    display: grid;
    padding: clamp(1.25rem, 3.5vw, 2rem);
    min-height: 22rem;
  }
  .panel {
    grid-area: 1 / 1;
    opacity: 0;
    transition: opacity 0.2s var(--ease);
  }
  .panel[hidden] {
    display: block;
    visibility: hidden;
  }
  .panel.on {
    opacity: 1;
  }

  .feed {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 0.5rem;
  }
  .feed li {
    display: grid;
    gap: 0.2rem;
    padding: 0.85rem 1rem;
    border-radius: 8px;
    background: var(--surface-2);
  }
  .feed .src {
    font-size: 0.75rem;
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .feed .title {
    font-weight: 600;
    line-height: 1.3;
    color: var(--muted);
  }
  .feed .unread .title {
    color: var(--ink);
    font-weight: 800;
  }
  .feed .unread {
    box-shadow: inset 4px 0 0 var(--accent);
  }

  .book {
    font-size: 1.0625rem;
    line-height: 1.7;
  }
  .book p + p {
    margin-top: 0.8rem;
  }
  .running {
    font-size: 0.75rem;
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .book h3 {
    font-size: clamp(2rem, 6vw, 2.75rem);
    margin: 0.5rem 0 1.25rem;
  }

  .pdf {
    display: grid;
    place-items: start center;
  }
  .sheet {
    width: 100%;
    max-width: 26rem;
    padding: 1.5rem;
    background: #ffffff;
    color: #0f0f0f;
    border-radius: 8px;
    font-size: 0.8125rem;
    line-height: 1.5;
  }
  .paper-title {
    font-size: 1.375rem;
    font-weight: 800;
    letter-spacing: -0.03em;
    text-align: center;
  }
  .paper-sub {
    text-align: center;
    color: #555555;
    margin: 0.25rem 0 1rem;
  }
  .cols {
    columns: 2;
    column-gap: 1.25rem;
    text-align: justify;
    hyphens: auto;
  }
  .cols p + p {
    margin-top: 0.5rem;
  }

  .foot {
    display: flex;
    justify-content: space-between;
    gap: 1rem;
    padding: 0.85rem 1.25rem;
    border-top: 1px solid var(--border);
    font-size: var(--t-sm);
    font-weight: 600;
    color: var(--muted);
  }
  .local {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }
  .dot {
    width: 0.55rem;
    height: 0.55rem;
    border-radius: 50%;
    background: var(--accent);
  }
</style>
