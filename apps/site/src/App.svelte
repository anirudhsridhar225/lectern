<script lang="ts">
  import Lectern from "./lib/Lectern.svelte";
  import { links } from "./lib/links";
  import { accents, isLight, prefs, setAccent, setMode, type Mode } from "./lib/prefs.svelte";

  const kinds = [
    {
      id: "feeds",
      title: "Feeds",
      items: [
        "RSS and Atom, sorted into folders",
        "Paste a website address and Lectern finds its feed",
        "Unread and starred, with search across everything",
        "A clean reader view without scripts or clutter",
        "OPML import and export",
      ],
    },
    {
      id: "books",
      title: "EPUBs",
      items: [
        "Paginated or scrolling, with a table of contents",
        "Your choice of font, size and line spacing",
        "Covers and progress for every book",
        "Picks up where you stopped",
      ],
    },
    {
      id: "pdfs",
      title: "PDFs",
      items: [
        "Continuous scroll that loads pages as you reach them",
        "Zoom, jump to a page, follow the outline",
        "Filed in the same library as your books",
        "Dark pages for reading at night",
      ],
    },
  ];

  const shortcuts = [
    { key: "j", does: "next" },
    { key: "k", does: "previous" },
    { key: "s", does: "star" },
    { key: "m", does: "mark read" },
    { key: "o", does: "open original" },
    { key: "r", does: "refresh" },
  ];

  const steps = [
    { title: "Join the same Wi-Fi", body: "Both devices on your home or office network. That's the whole setup." },
    {
      title: "Pair once, like Bluetooth",
      body: "Check that the same 6-digit code shows on both screens, or scan a QR code or paste a key instead.",
    },
    { title: "Tap Sync", body: "Devices swap changes directly. Nothing happens in the background until you ask." },
  ];

  const categories = [
    { name: "Feeds and folders", on: true },
    { name: "Read and starred", on: true },
    { name: "Books", on: true },
    { name: "PDFs", on: false },
    { name: "Reading positions", on: true },
  ];

  const modes: { id: Mode; label: string }[] = [
    { id: "system", label: "System" },
    { id: "light", label: "Light" },
    { id: "dark", label: "Dark" },
  ];

  // Representative swatches of the app's palettes (page background, text, accent).
  const palettes = [
    { name: "Graphite", bg: "#121212", ink: "#ffffff", dot: "#ff7a33" },
    { name: "Paper", bg: "#faf8f3", ink: "#1a1a1a", dot: "#c2410c" },
    { name: "Sepia", bg: "#f1e7d0", ink: "#3b2f25", dot: "#9a3412" },
    { name: "Forest", bg: "#13201a", ink: "#e6efe9", dot: "#1ed760" },
    { name: "Ocean", bg: "#0e1a26", ink: "#e5eef7", dot: "#4da3ff" },
    { name: "Riso", bg: "#f7efe4", ink: "#1f2a6b", dot: "#ff4f8b" },
  ];

  const light = $derived(isLight());
  const year = new Date().getFullYear();
</script>

<a class="skip" href="#main">Skip to content</a>

<header class="top wrap">
  <a class="brand" href="./" aria-label="Lectern home">
    <svg class="mark" viewBox="0 0 1024 1024" aria-hidden="true">
      <g fill="none" stroke="currentColor" stroke-linecap="round" stroke-width="72">
        <path d="M 392 392 A 170 170 0 0 1 632 392" />
        <path d="M 296 300 A 300 300 0 0 1 728 300" />
      </g>
      <circle cx="512" cy="478" r="48" fill="currentColor" />
      <path
        fill="currentColor"
        d="M512 600C430 556 320 540 200 552L200 792C320 780 430 796 512 840C594 796 704 780 824 792L824 552C704 540 594 556 512 600Z"
      />
    </svg>
    <span>Lectern</span>
  </a>
  <nav aria-label="Sections">
    <a href="#reading">Reading</a>
    <a href="#sync">Sync</a>
    <a href="#colour">Colour</a>
  </nav>
  <button
    class="theme"
    type="button"
    aria-label={light ? "Switch to dark theme" : "Switch to light theme"}
    onclick={() => setMode(light ? "dark" : "light")}
  >
    {#if light}
      <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5Z" /></svg>
    {:else}
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <circle cx="12" cy="12" r="4.5" />
        <path
          d="M12 2v2.5M12 19.5V22M2 12h2.5M19.5 12H22M4.9 4.9l1.8 1.8M17.3 17.3l1.8 1.8M4.9 19.1l1.8-1.8M17.3 6.7l1.8-1.8"
          fill="none"
          stroke="currentColor"
          stroke-width="2"
          stroke-linecap="round"
        />
      </svg>
    {/if}
  </button>
</header>

<main id="main">
  <section class="hero wrap">
    <div class="hero-copy">
      <span class="label">Local-first reader</span>
      <h1>Feeds, books and PDFs. <span class="hl">Yours.</span></h1>
      <p class="lede">
        Lectern reads RSS feeds, EPUBs and PDFs on desktop, Android and iOS. Everything lives on your device
        and works offline. Your devices sync with each other over your own Wi-Fi, only when you tap Sync.
      </p>
      <div class="actions">
        <a class="btn primary" href={links.building}>Build Lectern</a>
        <a class="btn" href={links.repo}>View the source</a>
      </div>
      <p class="platforms">Linux · macOS · Windows · Android · iOS</p>
    </div>
    <Lectern />
  </section>

  <section id="reading" class="reading" aria-labelledby="reading-h">
    <div class="wrap">
      <span class="label">One library</span>
      <h2 id="reading-h">A reader for each kind of reading.</h2>
      <p class="intro">
        Articles, novels and papers ask for different things. Lectern gives each the controls it needs and
        keeps them all in one place.
      </p>

      <div class="kinds">
        {#each kinds as k (k.id)}
          <div class="kind">
            <h3>{k.title}</h3>
            <ul>
              {#each k.items as item (item)}
                <li>{item}</li>
              {/each}
            </ul>
          </div>
        {/each}
      </div>

      <div class="keys">
        <p>Get through your feeds from the keyboard</p>
        <ul>
          {#each shortcuts as s (s.key)}
            <li><kbd>{s.key}</kbd> {s.does}</li>
          {/each}
        </ul>
      </div>
    </div>
  </section>

  <section class="block" aria-labelledby="local-h">
    <div class="wrap">
      <h2 id="local-h">No account.<br />No server.<br />No cloud.</h2>
      <p>
        There is nothing to sign up for and nothing to host. Your feeds, books and PDFs stay on your devices,
        and when they sync they talk straight to each other, so nothing leaves your network.
      </p>
    </div>
  </section>

  <section id="sync" class="sync wrap" aria-labelledby="sync-h">
    <div class="sync-copy">
      <span class="label">Sync on your terms</span>
      <h2 id="sync-h">Device to device, when you say so.</h2>
      <ol class="steps">
        {#each steps as s, i (s.title)}
          <li>
            <span class="n" aria-hidden="true">{i + 1}</span>
            <div>
              <h3>{s.title}</h3>
              <p>{s.body}</p>
            </div>
          </li>
        {/each}
      </ol>
    </div>

    <div class="sync-demo">
      <figure class="pair" aria-label="Pairing a laptop and a phone: both screens show the code 482 913.">
        <div class="device">
          <span class="label">Laptop</span>
          <p class="code" aria-hidden="true">482 913</p>
        </div>
        <div class="device">
          <span class="label">Phone</span>
          <p class="code" aria-hidden="true">482 913</p>
        </div>
        <figcaption>Same code on both? Tap <b>Pair</b>.</figcaption>
      </figure>

      <div class="choose">
        <h3>You pick what syncs</h3>
        <p>Choose the categories for each device, and keep any single item local-only.</p>
        <ul aria-label="Example: what this phone syncs">
          {#each categories as c (c.name)}
            <li>
              <span>{c.name}</span>
              <span class={["switch", { on: c.on }]}><span class="visually-hidden">{c.on ? "syncs" : "stays on this device"}</span></span>
            </li>
          {/each}
        </ul>
      </div>
    </div>
  </section>

  <section id="colour" class="colour" aria-labelledby="colour-h">
    <div class="wrap">
      <span class="label">Make it yours</span>
      <h2 id="colour-h">Pick a colour. Watch this page change.</h2>
      <p class="intro">
        Lectern lets you choose a mode, a palette and an accent. Try the accents here: this page uses the same
        ones.
      </p>

      <div class="controls">
        <fieldset>
          <legend class="label">Accent</legend>
          <div class="dots">
            {#each accents as a (a.id)}
              <label class="dot" style:--d={a.dark} style:--l={a.light}>
                <input
                  type="radio"
                  name="accent"
                  value={a.id}
                  checked={prefs.accent === a.id}
                  onchange={() => setAccent(a.id)}
                />
                <span class="visually-hidden">{a.label}</span>
              </label>
            {/each}
          </div>
        </fieldset>

        <fieldset>
          <legend class="label">Mode</legend>
          <div class="seg">
            {#each modes as m (m.id)}
              <label>
                <input
                  type="radio"
                  name="mode"
                  value={m.id}
                  checked={prefs.mode === m.id}
                  onchange={() => setMode(m.id)}
                />
                <span>{m.label}</span>
              </label>
            {/each}
          </div>
        </fieldset>
      </div>

      <div class="palettes">
        <p class="label">Palettes in the app</p>
        <ul>
          {#each palettes as p (p.name)}
            <li style:background={p.bg} style:color={p.ink}>
              <span class="pdot" style:background={p.dot} aria-hidden="true"></span>
              {p.name}
            </li>
          {/each}
        </ul>
      </div>
    </div>
  </section>

  <section class="cta wrap" aria-labelledby="cta-h">
    <h2 id="cta-h">Start reading.</h2>
    <p>There are no public releases yet. Build it from source for your desktop or phone.</p>
    <div class="actions">
      <a class="btn primary" href={links.building}>Build Lectern</a>
      <a class="btn" href={links.ios}>iOS guide</a>
    </div>
  </section>
</main>

<footer class="foot wrap">
  <p>Lectern, {year}</p>
  <p><a href={links.repo}>Source on GitHub</a></p>
</footer>

<style>
  .wrap {
    width: 100%;
    max-width: var(--max);
    margin-inline: auto;
    padding-inline: var(--gutter);
  }

  .skip {
    position: absolute;
    left: var(--gutter);
    top: -4rem;
    z-index: 10;
    background: var(--accent);
    color: var(--accent-fg);
    font-weight: 700;
    padding: 0.7rem 1.2rem;
    border-radius: 999px;
    text-decoration: none;
  }
  .skip:focus {
    top: 0.75rem;
  }

  /* Header */
  .top {
    display: flex;
    align-items: center;
    gap: 1rem;
    padding-block: 1.25rem;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 0.55rem;
    text-decoration: none;
    font-size: 1.375rem;
    font-weight: 800;
    letter-spacing: -0.04em;
    margin-right: auto;
  }
  .mark {
    width: 2rem;
    height: 2rem;
    color: var(--accent);
  }
  nav {
    display: flex;
    gap: 0.25rem;
  }
  nav a {
    font-size: var(--t-sm);
    font-weight: 700;
    color: var(--muted);
    text-decoration: none;
    padding: 0.6rem 0.8rem;
    border-radius: 999px;
  }
  nav a:hover {
    color: var(--ink);
    background: var(--surface-2);
  }
  @media (max-width: 34rem) {
    nav {
      display: none;
    }
  }
  .theme {
    display: grid;
    place-items: center;
    width: 2.75rem;
    height: 2.75rem;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--surface-1);
    color: var(--ink);
    cursor: pointer;
  }
  .theme:hover {
    background: var(--surface-3);
  }
  .theme svg {
    width: 1.25rem;
    height: 1.25rem;
    fill: currentColor;
  }

  /* Hero */
  .hero {
    display: grid;
    gap: clamp(2.5rem, 6vw, 4rem);
    align-items: center;
    padding-block: clamp(2.5rem, 7vw, 6rem) clamp(4rem, 9vw, 7rem);
  }
  @media (min-width: 62rem) {
    .hero {
      grid-template-columns: 1.15fr 1fr;
    }
  }
  h1 {
    font-size: var(--t-hero);
    line-height: 0.95;
    margin-top: 1rem;
  }
  .hl {
    color: var(--accent);
  }
  .lede {
    font-size: 1.1875rem;
    color: var(--muted);
    max-width: var(--measure);
    margin-top: 1.75rem;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.75rem;
    margin-top: 2.25rem;
  }
  .platforms {
    margin-top: 1.5rem;
    font-size: var(--t-sm);
    font-weight: 600;
    color: var(--muted);
  }

  h2 {
    font-size: var(--t-xl);
    max-width: 16ch;
    margin-top: 1rem;
  }
  .intro {
    color: var(--muted);
    max-width: var(--measure);
    margin-top: 1.25rem;
    font-size: 1.125rem;
  }

  /* Reading */
  .reading {
    background: var(--surface-1);
    border-block: 1px solid var(--border);
    padding-block: clamp(4rem, 9vw, 7rem);
  }
  .kinds {
    display: grid;
    gap: 1rem;
    margin-top: clamp(2.5rem, 5vw, 3.5rem);
  }
  @media (min-width: 50rem) {
    .kinds {
      grid-template-columns: repeat(3, 1fr);
    }
  }
  .kind {
    background: var(--surface-2);
    border-radius: 8px;
    padding: 1.75rem 1.5rem;
  }
  .kind h3 {
    font-size: 2.25rem;
  }
  .kind ul {
    list-style: none;
    margin: 1.25rem 0 0;
    padding: 0;
  }
  .kind li {
    padding: 0.7rem 0;
    border-top: 1px solid var(--border);
    font-size: 1rem;
    color: var(--muted);
  }
  .keys {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 1rem 1.5rem;
    margin-top: 2rem;
    font-size: var(--t-sm);
    font-weight: 600;
    color: var(--muted);
  }
  .keys ul {
    display: flex;
    flex-wrap: wrap;
    gap: 0.6rem 1.1rem;
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .keys li {
    display: flex;
    align-items: center;
    gap: 0.45rem;
  }

  /* Solid accent block */
  .block {
    background: var(--accent);
    color: var(--accent-fg);
    padding-block: clamp(4rem, 10vw, 8rem);
  }
  .block h2 {
    font-size: var(--t-hero);
    line-height: 0.95;
    max-width: none;
    margin: 0;
  }
  .block p {
    font-size: clamp(1.125rem, 1rem + 0.5vw, 1.375rem);
    font-weight: 600;
    max-width: 38rem;
    margin-top: 2rem;
  }

  /* Sync */
  .sync {
    display: grid;
    gap: clamp(2.5rem, 6vw, 4rem);
    padding-block: clamp(4rem, 9vw, 7rem);
  }
  @media (min-width: 62rem) {
    .sync {
      grid-template-columns: 1fr 1fr;
      align-items: start;
    }
  }
  .steps {
    list-style: none;
    margin: 2.5rem 0 0;
    padding: 0;
    display: grid;
    gap: 1.75rem;
  }
  .steps li {
    display: grid;
    grid-template-columns: 3rem minmax(0, 1fr);
    gap: 1rem;
    align-items: start;
  }
  .n {
    display: grid;
    place-items: center;
    width: 3rem;
    height: 3rem;
    border-radius: 999px;
    background: var(--ink);
    color: var(--bg);
    font-weight: 800;
    font-size: 1.25rem;
  }
  .steps h3 {
    font-size: 1.5rem;
    letter-spacing: -0.03em;
    margin-top: 0.35rem;
  }
  .steps p {
    color: var(--muted);
    margin-top: 0.4rem;
  }

  .sync-demo {
    display: grid;
    gap: 1rem;
  }
  .pair {
    margin: 0;
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.75rem;
    padding: 0.75rem;
    background: var(--surface-1);
    border: 1px solid var(--border);
    border-radius: 8px;
  }
  .device {
    background: var(--surface-2);
    border-radius: 8px;
    padding: 1.25rem 1rem;
  }
  .code {
    font-size: clamp(1.5rem, 1rem + 2.4vw, 2.5rem);
    font-weight: 800;
    letter-spacing: -0.02em;
    font-variant-numeric: tabular-nums;
    margin-top: 0.5rem;
    white-space: nowrap;
  }
  .pair figcaption {
    grid-column: 1 / -1;
    padding: 0.4rem 0.4rem 0.2rem;
    font-weight: 600;
    color: var(--muted);
  }
  .pair figcaption b {
    color: var(--ink);
  }
  .choose {
    background: var(--surface-1);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 1.5rem;
  }
  .choose h3 {
    font-size: 1.75rem;
    letter-spacing: -0.03em;
  }
  .choose > p {
    color: var(--muted);
    margin-top: 0.5rem;
  }
  .choose ul {
    list-style: none;
    margin: 1.25rem 0 0;
    padding: 0;
  }
  .choose li {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 1rem;
    padding: 0.7rem 0;
    border-top: 1px solid var(--border);
    font-weight: 600;
  }
  .switch {
    flex: none;
    position: relative;
    width: 2.75rem;
    height: 1.6rem;
    border-radius: 999px;
    background: var(--surface-3);
    border: 1px solid var(--faint);
  }
  .switch::after {
    content: "";
    position: absolute;
    top: 0.2rem;
    left: 0.2rem;
    width: 1.1rem;
    height: 1.1rem;
    border-radius: 50%;
    background: var(--muted);
  }
  .switch.on {
    background: var(--accent);
    border-color: var(--accent);
  }
  .switch.on::after {
    left: auto;
    right: 0.2rem;
    background: var(--accent-fg);
  }

  /* Colour */
  .colour {
    background: var(--surface-1);
    border-block: 1px solid var(--border);
    padding-block: clamp(4rem, 9vw, 7rem);
  }
  .controls {
    display: flex;
    flex-wrap: wrap;
    gap: 2rem 3rem;
    margin-top: 2.5rem;
  }
  fieldset {
    border: 0;
    margin: 0;
    padding: 0;
    min-width: 0;
  }
  legend {
    padding: 0;
    margin-bottom: 0.9rem;
  }
  .dots {
    display: flex;
    flex-wrap: wrap;
    gap: 0.75rem;
  }
  .dot {
    position: relative;
    width: 2.75rem;
    height: 2.75rem;
    border-radius: 999px;
    background: var(--d);
    cursor: pointer;
    transition: transform 0.15s var(--ease);
  }
  :global(:root[data-theme="light"]) .dot {
    background: var(--l);
  }
  @media (prefers-color-scheme: light) {
    :global(:root:not([data-theme="dark"])) .dot {
      background: var(--l);
    }
  }
  .dot:hover {
    transform: scale(1.08);
  }
  .dot input {
    position: absolute;
    inset: 0;
    margin: 0;
    opacity: 0;
    cursor: pointer;
  }
  .dot:has(input:checked) {
    outline: 3px solid var(--ink);
    outline-offset: 3px;
  }
  .dot:has(input:focus-visible) {
    outline: 3px dashed var(--ink);
    outline-offset: 3px;
  }

  .seg {
    display: inline-flex;
    padding: 0.3rem;
    gap: 0.25rem;
    border-radius: 999px;
    background: var(--surface-3);
  }
  .seg label {
    position: relative;
  }
  .seg input {
    position: absolute;
    inset: 0;
    margin: 0;
    opacity: 0;
    cursor: pointer;
  }
  .seg span {
    display: block;
    padding: 0.65rem 1.1rem;
    border-radius: 999px;
    font-weight: 700;
    font-size: var(--t-sm);
    color: var(--muted);
  }
  .seg input:checked + span {
    background: var(--ink);
    color: var(--bg);
  }
  .seg input:focus-visible + span {
    outline: 2px solid var(--ink);
    outline-offset: 2px;
  }

  .palettes {
    margin-top: 2.5rem;
  }
  .palettes ul {
    list-style: none;
    margin: 0.9rem 0 0;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(9rem, 1fr));
    gap: 0.75rem;
  }
  .palettes li {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    padding: 1.1rem 1rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    font-weight: 800;
    letter-spacing: -0.02em;
    font-size: 1.125rem;
  }
  .pdot {
    width: 0.8rem;
    height: 0.8rem;
    border-radius: 50%;
    flex: none;
  }

  /* Closing call to action */
  .cta {
    padding-block: clamp(4rem, 10vw, 8rem);
  }
  .cta h2 {
    font-size: var(--t-hero);
    margin: 0;
  }
  .cta p {
    color: var(--muted);
    margin-top: 1.25rem;
    font-size: 1.125rem;
    max-width: var(--measure);
  }

  /* Footer */
  .foot {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 0.5rem 1rem;
    border-top: 1px solid var(--border);
    padding-block: 2rem 3rem;
    font-size: var(--t-sm);
    font-weight: 600;
    color: var(--muted);
  }
</style>
