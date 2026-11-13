<script lang="ts">
  import Lectern from "./lib/Lectern.svelte";
  import { links } from "./lib/links";

  const kinds = [
    {
      id: "feeds",
      title: "Feeds",
      items: [
        "RSS, Atom and JSON Feed, sorted into folders",
        "Paste a website address and Lectern finds its feed",
        "Unread and starred, with search across everything",
        "A clean reader view that strips scripts and clutter",
        "Bring your subscriptions over with OPML",
      ],
    },
    {
      id: "books",
      title: "EPUBs",
      items: [
        "Paginated or scrolling, with a table of contents",
        "Your choice of font, size and line spacing",
        "Light, sepia and dark pages",
        "Covers and progress for every book in your library",
      ],
    },
    {
      id: "pdfs",
      title: "PDFs",
      items: [
        "Continuous scroll that loads pages as you reach them",
        "Pinch or zoom, jump to a page, follow the outline",
        "Dark pages for reading at night",
        "Filed in the same library as your books",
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

  const synced = [
    "Your feeds, folders, and what you have read or starred",
    "Your library, with covers and metadata",
    "The book and PDF files themselves",
    "Where you stopped in every one of them",
  ];

  const year = new Date().getFullYear();
</script>

<a class="skip" href="#main">Skip to content</a>

<header class="top">
  <a class="brand" href="./" aria-label="Lectern home">
    <svg class="mark" viewBox="0 0 1024 1024" aria-hidden="true">
      <g fill="none" stroke="currentColor" stroke-linecap="round" stroke-width="64" class="arcs">
        <path d="M 392 392 A 170 170 0 0 1 632 392" pathLength="1" />
        <path d="M 296 300 A 300 300 0 0 1 728 300" pathLength="1" />
      </g>
      <circle cx="512" cy="478" r="44" fill="currentColor" />
      <path
        fill="currentColor"
        d="M512 600C430 556 320 540 200 552L200 792C320 780 430 796 512 840C594 796 704 780 824 792L824 552C704 540 594 556 512 600Z"
      />
      <path d="M512 616L512 820" stroke="var(--paper)" stroke-width="20" stroke-linecap="round" />
    </svg>
    <span>Lectern</span>
  </a>
  <nav aria-label="Sections">
    <a href="#reading">Reading</a>
    <a href="#sync">Sync</a>
    <a href="#self-host">Self-host</a>
  </nav>
</header>

<main id="main">
  <section class="hero">
    <div class="hero-copy">
      <h1>Your feeds, books and PDFs in one reader.</h1>
      <p class="lede">
        Lectern follows RSS feeds and opens EPUBs and PDFs on desktop, Android and iOS. Wherever you stop
        reading, your other devices open to the same page, synced through a server you run yourself.
      </p>
      <div class="actions">
        <a class="btn primary" href={links.building}>Build Lectern</a>
        <a class="btn" href="#self-host">Set up a sync server</a>
      </div>
      <p class="platforms">Linux, macOS, Windows, Android and iOS.</p>
    </div>
    <Lectern />
  </section>

  <section id="reading" class="reading" aria-labelledby="reading-h">
    <div class="section-head">
      <h2 id="reading-h">Each kind of reading gets its own reader.</h2>
      <p>
        Articles, novels and papers ask for different things. Lectern gives each the controls it needs and
        keeps them in one library.
      </p>
    </div>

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
      <p class="keys-label">Get through your feeds from the keyboard:</p>
      <ul>
        {#each shortcuts as s (s.key)}
          <li><kbd>{s.key}</kbd> {s.does}</li>
        {/each}
      </ul>
    </div>
  </section>

  <section id="sync" class="sync" aria-labelledby="sync-h">
    <div class="sync-copy">
      <h2 id="sync-h">Open it anywhere and keep your place.</h2>
      <p>
        Every device keeps a full copy, so Lectern works offline and catches up when it reconnects. If two
        devices change the same thing, the most recent change wins.
      </p>
      <h3>What syncs</h3>
      <ul class="ticks">
        {#each synced as s (s)}
          <li>{s}</li>
        {/each}
      </ul>
      <p class="aside">
        Sign in with email and password, a passkey, Google or Apple. You can see every signed-in device and
        sign any of them out.
      </p>
    </div>

    <svg class="diagram" viewBox="0 0 420 340" role="img" aria-labelledby="diagram-t">
      <title id="diagram-t">A laptop, a phone and a tablet all sync through one server that you host.</title>
      <g class="links" fill="none" stroke-width="2">
        <path d="M152 64 C 230 64, 230 170, 290 170" />
        <path d="M128 175 L 290 170" />
        <path d="M144 272 C 230 272, 230 170, 290 170" />
      </g>
      <g class="dev" fill="none" stroke-width="2.5" stroke-linejoin="round">
        <rect x="42" y="30" width="96" height="62" rx="6" />
        <path d="M28 100 H152" stroke-linecap="round" />
        <rect x="74" y="140" width="44" height="72" rx="9" />
        <rect x="56" y="244" width="80" height="58" rx="8" />
      </g>
      <g class="srv">
        <rect x="290" y="128" width="104" height="84" rx="10" />
        <path d="M306 156 H378 M306 184 H378" stroke-width="2" />
        <circle cx="314" cy="170" r="3.5" />
        <circle cx="314" cy="198" r="3.5" />
      </g>
      <g class="labels">
        <text x="90" y="122" text-anchor="middle">Laptop</text>
        <text x="96" y="232" text-anchor="middle">Phone</text>
        <text x="96" y="324" text-anchor="middle">Tablet</text>
        <text x="342" y="236" text-anchor="middle">Your server</text>
      </g>
    </svg>
  </section>

  <section id="self-host" class="host" aria-labelledby="host-h">
    <div class="section-head">
      <h2 id="host-h">Run the sync server yourself.</h2>
      <p>
        The server is one Rust binary with Postgres. It stores your files by content, so the same book is
        only kept once. It ships with a Docker setup.
      </p>
    </div>

    <ol class="steps">
      <li>
        <h3>Fill in the settings</h3>
        <p>Set your public URL, a secret, and an SMTP server for sign-in emails.</p>
        <pre><code>cp deploy/.env.prod.example deploy/.env.prod</code></pre>
      </li>
      <li>
        <h3>Start the server</h3>
        <p>This starts the server and Postgres, and keeps your data in Docker volumes.</p>
        <pre><code>docker compose -f deploy/compose.prod.yaml \
  --env-file deploy/.env.prod up -d</code></pre>
      </li>
      <li>
        <h3>Put HTTPS in front</h3>
        <p>
          Use Caddy, nginx or Traefik. Passkeys and Google or Apple sign-in only work over HTTPS.
        </p>
      </li>
      <li>
        <h3>Sign in from the app</h3>
        <p>
          On each device, open <b>Settings</b>, then <b>Account &amp; sync</b>, enter your server's address
          and sign in.
        </p>
      </li>
    </ol>
    <p class="more">
      <a href={links.serverDocs}>Read the server guide</a> for Google and Apple sign-in, signup controls and
      running without Docker.
    </p>
  </section>
</main>

<footer class="foot">
  <p>
    Lectern, {year}. <a href={links.repo}>Source on GitHub</a>. iOS builds need a Mac:
    <a href={links.ios}>see the iOS guide</a>.
  </p>
</footer>

<style>
  .skip {
    position: absolute;
    left: var(--gutter);
    top: -3rem;
    background: var(--ink);
    color: var(--paper);
    padding: 0.5rem 0.9rem;
    border-radius: 6px;
    z-index: 10;
  }
  .skip:focus {
    top: 0.75rem;
  }

  .top,
  main > section,
  .foot {
    width: 100%;
    max-width: 75rem;
    margin-inline: auto;
    padding-inline: var(--gutter);
  }

  /* Header */
  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    padding-block: 1.25rem;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    text-decoration: none;
    font: 600 1.375rem / 1 var(--serif);
    font-variation-settings: "opsz" 30;
  }
  .mark {
    width: 2rem;
    height: 2rem;
    color: var(--rust);
  }
  /* The one unprompted motion on the page: the icon's signal arcs draw in. */
  .arcs path {
    stroke-dasharray: 1;
    stroke-dashoffset: 1;
    animation: draw 0.7s var(--ease) forwards;
  }
  .arcs path:nth-child(2) {
    animation-delay: 0.25s;
  }
  @keyframes draw {
    to {
      stroke-dashoffset: 0;
    }
  }
  nav {
    display: flex;
    gap: clamp(0.75rem, 3vw, 2rem);
    font-size: var(--t-sm);
    font-weight: 500;
  }
  nav a {
    text-decoration: none;
    color: var(--ink-2);
    padding-block: 0.5rem;
  }
  nav a:hover {
    color: var(--ink);
  }

  /* Hero */
  .hero {
    display: grid;
    gap: clamp(2.5rem, 6vw, 4.5rem);
    align-items: center;
    padding-block: clamp(2.5rem, 8vw, 6.5rem) clamp(4rem, 10vw, 8rem);
  }
  @media (min-width: 60rem) {
    .hero {
      grid-template-columns: 1.05fr 1fr;
    }
  }
  h1 {
    font-size: var(--t-hero);
    font-variation-settings: "opsz" 72;
    font-weight: 560;
    letter-spacing: -0.02em;
    line-height: 1.02;
    max-width: 12ch;
  }
  .lede {
    font-family: var(--serif);
    font-size: 1.25rem;
    line-height: 1.6;
    color: var(--ink-2);
    max-width: var(--measure);
    margin-top: 1.5rem;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.75rem;
    margin-top: 2rem;
  }
  .btn {
    display: inline-flex;
    align-items: center;
    min-height: 2.9rem;
    padding: 0 1.25rem;
    border-radius: 8px;
    font-size: 1rem;
    font-weight: 600;
    text-decoration: none;
    border: 1.5px solid var(--rule);
    transition:
      background-color 0.15s var(--ease),
      border-color 0.15s var(--ease);
  }
  .btn:hover {
    border-color: var(--ink-3);
  }
  .btn.primary {
    background: var(--ink);
    color: var(--paper);
    border-color: var(--ink);
  }
  .btn.primary:hover {
    background: var(--rust);
    border-color: var(--rust);
    color: #fff;
  }
  .platforms {
    margin-top: 1.25rem;
    font-size: var(--t-sm);
    color: var(--ink-3);
  }

  /* Shared section rhythm */
  main > section + section {
    border-top: 1px solid var(--rule);
  }
  .reading,
  .sync,
  .host {
    padding-block: clamp(3.5rem, 8vw, 6.5rem);
  }
  h2 {
    font-size: var(--t-xl);
    font-variation-settings: "opsz" 60;
    font-weight: 560;
    letter-spacing: -0.015em;
    max-width: 18ch;
  }
  .section-head p,
  .sync-copy > p {
    color: var(--ink-2);
    max-width: var(--measure);
    margin-top: 1rem;
  }

  /* Reading */
  .kinds {
    display: grid;
    gap: 2.5rem clamp(2rem, 4vw, 3.5rem);
    margin-top: clamp(2.5rem, 5vw, 4rem);
  }
  @media (min-width: 48rem) {
    .kinds {
      grid-template-columns: repeat(3, 1fr);
    }
  }
  .kind h3 {
    font-size: var(--t-md);
    font-variation-settings: "opsz" 32;
    padding-bottom: 0.75rem;
    border-bottom: 2px solid var(--rust);
  }
  .kind ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .kind li {
    padding: 0.7rem 0;
    border-bottom: 1px solid var(--rule);
    font-size: 1rem;
  }

  .keys {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.75rem 1.5rem;
    margin-top: 2.5rem;
    font-size: var(--t-sm);
    color: var(--ink-2);
  }
  .keys ul {
    display: flex;
    flex-wrap: wrap;
    gap: 0.6rem 1.25rem;
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .keys li {
    display: flex;
    align-items: center;
    gap: 0.4rem;
  }

  /* Sync */
  .sync {
    display: grid;
    gap: 3rem;
    align-items: center;
  }
  @media (min-width: 56rem) {
    .sync {
      grid-template-columns: 1fr 1fr;
    }
  }
  .sync-copy h3 {
    font-size: 1.125rem;
    margin-top: 2rem;
  }
  .ticks {
    list-style: none;
    margin: 0.75rem 0 0;
    padding: 0;
  }
  .ticks li {
    position: relative;
    padding: 0.3rem 0 0.3rem 1.6rem;
  }
  .ticks li::before {
    content: "";
    position: absolute;
    left: 0.15rem;
    top: 0.8em;
    width: 0.7rem;
    height: 0.38rem;
    border: solid var(--rust);
    border-width: 0 0 2px 2px;
    transform: rotate(-45deg);
  }
  .sync-copy .aside {
    font-size: 1rem;
    margin-top: 1.5rem;
  }
  .diagram {
    width: 100%;
    max-width: 30rem;
    justify-self: center;
  }
  .links {
    stroke: var(--rust);
    stroke-dasharray: 5 6;
  }
  .dev {
    stroke: var(--ink);
  }
  .srv rect {
    fill: var(--rust);
  }
  .srv path {
    stroke: var(--paper);
  }
  .srv circle {
    fill: var(--paper);
  }
  .labels {
    font: 500 13px var(--sans);
    fill: var(--ink-2);
  }

  /* Self-host */
  .steps {
    list-style: none;
    counter-reset: step;
    margin: clamp(2.5rem, 5vw, 3.5rem) 0 0;
    padding: 0;
    display: grid;
    gap: 2.5rem clamp(2rem, 4vw, 3.5rem);
  }
  @media (min-width: 48rem) {
    .steps {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
  .steps li {
    counter-increment: step;
    display: grid;
    grid-template-columns: 2.5rem minmax(0, 1fr);
    column-gap: 0.5rem;
    align-content: start;
  }
  .steps li::before {
    content: counter(step);
    grid-row: span 3;
    font: 500 2rem / 1 var(--serif);
    font-variation-settings: "opsz" 48;
    color: var(--rust);
  }
  .steps h3 {
    font-size: 1.25rem;
    font-variation-settings: "opsz" 24;
    align-self: end;
  }
  .steps p {
    color: var(--ink-2);
    font-size: 1rem;
    margin-top: 0.4rem;
  }
  pre {
    grid-column: 2;
    margin: 0.9rem 0 0;
    padding: 0.9rem 1.1rem;
    background: var(--code-bg);
    color: var(--code-fg);
    border-radius: 8px;
    overflow-x: auto;
    font: 0.875rem / 1.6 var(--mono);
  }
  .more {
    margin-top: 2.5rem;
    color: var(--ink-2);
    font-size: 1rem;
  }
  .more a {
    color: var(--rust-ink);
    font-weight: 600;
  }

  /* Footer */
  .foot {
    border-top: 1px solid var(--rule);
    padding-block: 2rem 3rem;
    font-size: var(--t-sm);
    color: var(--ink-3);
  }
</style>
