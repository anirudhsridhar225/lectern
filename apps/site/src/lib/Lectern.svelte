<script lang="ts">
  // The hero: one reading surface on a stand, switchable between the three
  // kinds of thing Lectern opens. The switcher sits on the stand's ledge.
  type Mode = "feed" | "book" | "pdf";

  const modes: { id: Mode; label: string; status: string }[] = [
    { id: "feed", label: "Feed", status: "14 unread in your feeds" },
    { id: "book", label: "EPUB", status: "Chapter 1, 3% read" },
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

<figure class="stand" aria-label="Preview of the Lectern reader">
  <div class="surface">
    <div
      class={["panel", "feed", { on: mode === "feed" }]}
      id="panel-feed"
      role="tabpanel"
      aria-labelledby="tab-feed"
      hidden={mode !== "feed"}
    >
      <p class="meta"><span class="source">The Marginalia</span><span>12 Nov</span></p>
      <h3>Notes on reading slowly on a fast internet</h3>
      <p>
        The feed reader is an old idea that keeps coming back. You choose the sources, they arrive in order,
        and nothing decides for you what deserves attention.
      </p>
      <p class="fade">
        What changes is where we read. A long essay saved on a laptop at lunch should be waiting, at the same
        paragraph, on the phone at night.
      </p>
    </div>

    <div
      class={["panel", "book", { on: mode === "book" }]}
      id="panel-book"
      role="tabpanel"
      aria-labelledby="tab-book"
      hidden={mode !== "book"}
    >
      <p class="running">Moby-Dick</p>
      <h3>Chapter 1. Loomings</h3>
      <p class="dropcap">
        Call me Ishmael. Some years ago, never mind how long precisely, having little or no money in my purse,
        and nothing particular to interest me on shore, I thought I would sail about a little and see the
        watery part of the world.
      </p>
      <p class="fade">
        It is a way I have of driving off the spleen and regulating the circulation. Whenever I find myself
        growing grim about the mouth.
      </p>
    </div>

    <div
      class={["panel", "pdf", { on: mode === "pdf" }]}
      id="panel-pdf"
      role="tabpanel"
      aria-labelledby="tab-pdf"
      hidden={mode !== "pdf"}
    >
      <div class="sheet">
        <p class="paper-title">Last-writer-wins replication for personal libraries</p>
        <p class="paper-authors">A. Reader, B. Margin</p>
        <div class="cols">
          <p><b>Abstract.</b> We describe a sync model for a single person's reading state across devices
          that are often offline. Each record carries a timestamp; the newest write wins.</p>
          <p>Positions, highlights and files replicate independently, so a large book never blocks a
          small change to where you stopped.</p>
        </div>
      </div>
    </div>
  </div>

  <div class="ledge">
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
    <p class="status" aria-live="polite">
      <span class="dot" aria-hidden="true"></span>{current.status}, synced
    </p>
  </div>
</figure>

<style>
  .stand {
    margin: 0;
    width: 100%;
    max-width: 38rem;
    justify-self: end;
    filter: drop-shadow(0 30px 40px rgba(60, 40, 20, 0.14));
  }

  @media (min-width: 60rem) {
    .stand {
      transform: perspective(1800px) rotateX(7deg) rotateY(-6deg);
      transform-origin: 50% 100%;
    }
  }

  .surface {
    display: grid;
    background: var(--vellum);
    color: var(--vellum-ink);
    border-radius: 14px 14px 4px 4px;
    padding: clamp(1.25rem, 3.5vw, 2.25rem) clamp(1.25rem, 4vw, 2.5rem) 1.5rem;
    min-height: 25rem;
    overflow: hidden;
  }

  /* Panels share one grid cell, so the surface keeps the tallest panel's height
     and switching only crossfades. */
  .panel {
    grid-area: 1 / 1;
    font-family: var(--serif);
    font-size: 1.0625rem;
    line-height: 1.65;
    opacity: 0;
    transform: translateY(6px);
    transition:
      opacity 0.28s var(--ease),
      transform 0.28s var(--ease);
  }
  .panel[hidden] {
    display: block;
    visibility: hidden;
  }
  .panel.on {
    opacity: 1;
    transform: none;
  }

  .panel h3 {
    font-size: 1.5rem;
    font-variation-settings: "opsz" 36;
    margin: 0.4rem 0 1rem;
  }
  .panel p + p {
    margin-top: 0.75rem;
  }
  .fade {
    -webkit-mask-image: linear-gradient(to bottom, #000 30%, transparent);
    mask-image: linear-gradient(to bottom, #000 30%, transparent);
  }

  .meta {
    display: flex;
    justify-content: space-between;
    font-family: var(--sans);
    font-size: var(--t-sm);
    color: var(--vellum-ink-2);
  }
  .source {
    color: var(--rust-ink);
    font-weight: 600;
  }

  .running {
    font-family: var(--sans);
    font-size: var(--t-sm);
    color: var(--vellum-ink-2);
    text-align: center;
    font-style: italic;
  }
  .book h3 {
    text-align: center;
    font-weight: 500;
    font-style: italic;
  }
  .dropcap::first-letter {
    float: left;
    font-size: 3.4em;
    line-height: 0.85;
    padding: 0.06em 0.1em 0 0;
    color: var(--rust);
    font-weight: 600;
  }

  .pdf {
    display: grid;
    place-items: start center;
  }
  .sheet {
    background: var(--sheet);
    color: var(--ink);
    width: 100%;
    max-width: 26rem;
    padding: 1.5rem 1.5rem 2rem;
    border-radius: 2px;
    box-shadow:
      0 1px 2px rgba(0, 0, 0, 0.08),
      0 6px 18px rgba(60, 40, 20, 0.1);
    font-size: 0.8125rem;
    line-height: 1.5;
  }
  .paper-title {
    font-size: 1.125rem;
    font-weight: 600;
    text-align: center;
    line-height: 1.3;
  }
  .paper-authors {
    text-align: center;
    color: var(--ink-3);
    margin: 0.4rem 0 1rem;
    font-style: italic;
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

  /* The lip of the lectern that holds the page. */
  .ledge {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem 1rem;
    background: var(--rust);
    color: #fff;
    padding: 0.55rem 0.6rem 0.55rem 0.55rem;
    border-radius: 4px 4px 12px 12px;
  }
  @media (prefers-color-scheme: dark) {
    .ledge {
      background: #9a3412;
    }
  }

  .tabs {
    display: flex;
    gap: 0.25rem;
  }
  .tabs button {
    font: 600 var(--t-sm) / 1 var(--sans);
    color: inherit;
    background: transparent;
    border: 0;
    border-radius: 7px;
    padding: 0.6rem 0.9rem;
    cursor: pointer;
    transition: background-color 0.15s var(--ease);
  }
  .tabs button:hover {
    background: rgba(255, 255, 255, 0.14);
  }
  .tabs button[aria-selected="true"] {
    background: var(--vellum);
    color: var(--vellum-ink);
  }
  .tabs button:focus-visible {
    outline-color: #fff;
    outline-offset: 2px;
  }

  .status {
    font-size: var(--t-sm);
    padding-right: 0.4rem;
    display: flex;
    align-items: center;
    gap: 0.5rem;
    opacity: 0.92;
  }
  .dot {
    width: 0.5rem;
    height: 0.5rem;
    border-radius: 50%;
    background: #fde7d6;
  }
</style>
