<script lang="ts">
  import Icon from "../common/Icon.svelte";
  import DevicesSection from "./DevicesSection.svelte";
  import SyncSection from "./SyncSection.svelte";
  import type { IconName } from "../common/icons";
  import { nav, applyTheme, type Theme } from "../../lib/nav.svelte";
  import { importOpmlFlow, exportOpmlFlow } from "../../lib/opml";
  import { feeds } from "../../lib/feeds.svelte";
  // The release preflight keeps package.json's version equal to the app's (tauri.conf.json).
  import { version } from "../../../package.json";

  const themes: { id: Theme; label: string; icon: IconName }[] = [
    { id: "system", label: "System", icon: "monitor" },
    { id: "light", label: "Light", icon: "sun" },
    { id: "dark", label: "Dark", icon: "moon" },
    { id: "sepia", label: "Sepia", icon: "coffee" },
  ];
  function setTheme(t: Theme) {
    nav.theme = t;
    applyTheme();
  }
</script>

<div class="settings scroll">
  <div class="wrap">
    <h1>Settings</h1>

    <section>
      <h2>Appearance</h2>
      <div class="card">
        <div class="row">
          <div class="text"><strong>Theme</strong><span>Applies to the app and to the readers.</span></div>
        </div>
        <div class="themes">
          {#each themes as t}
            <button class="theme {t.id}" class:active={nav.theme === t.id} onclick={() => setTheme(t.id)} aria-pressed={nav.theme === t.id}>
              <span class="swatch"><Icon name={t.icon} size={18} /></span>
              <span>{t.label}</span>
            </button>
          {/each}
        </div>
      </div>
    </section>

    <DevicesSection />

    <SyncSection />

    <section>
      <h2>Subscriptions</h2>
      <div class="card">
        <div class="row">
          <div class="text"><strong>OPML</strong><span>Move your {feeds.list.length || ""} feed{feeds.list.length === 1 ? "" : "s"} to or from another reader.</span></div>
        </div>
        <div class="buttons">
          <button class="btn" onclick={importOpmlFlow}><Icon name="upload" size={16} /> Import…</button>
          <button class="btn" onclick={exportOpmlFlow} disabled={!feeds.list.length}><Icon name="download" size={16} /> Export…</button>
        </div>
      </div>
    </section>

    <section>
      <h2>About</h2>
      <div class="card about">
        <span class="logo"><Icon name="book" size={20} stroke={2} /></span>
        <div>
          <strong>Lectern</strong> <span class="ver">{version}</span>
          <p>A calm place to read — your feeds, books and papers in one app. Everything is stored on your device and works offline. Pair your devices and they sync directly with each other over your Wi-Fi when you ask. No account, and nothing goes to a server.</p>
        </div>
      </div>
    </section>
  </div>
</div>

<style>
  .settings { height: 100%; }
  .wrap { max-width: 640px; margin: 0 auto; padding: 32px 24px calc(48px + var(--safe-bottom)); }
  h1 { margin: 0 0 24px; font-size: 28px; font-weight: 750; letter-spacing: -.025em; }
  /* Shared with the section components rendered inside (DevicesSection, SyncSection). */
  .wrap :global {
    section { margin-bottom: 28px; }
    /* Only section headings: dialogs opened from these sections have their own <h2>. */
    section > h2 { margin: 0 0 8px 4px; font-size: 12px; font-weight: 650; letter-spacing: .06em; text-transform: uppercase; color: var(--fg-faint); }
    .card { background: var(--bg-elev); border: 1px solid var(--border); border-radius: var(--radius-l); padding: 16px; display: flex; flex-direction: column; gap: 14px; }
    .row { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
    .text { display: flex; flex-direction: column; gap: 2px; }
    .text span, .hint { color: var(--fg-muted); font-size: 13.5px; }
    .hint { margin: 0; line-height: 1.5; }
    .tag { font-size: 11px; font-weight: 650; color: var(--accent); background: var(--accent-soft); padding: 2px 6px; border-radius: var(--radius-s); margin-left: 4px; }
    .btn.small { padding: 4px 10px; font-size: 13px; }
    .buttons { display: flex; flex-wrap: wrap; gap: 8px; }
    .err { margin-top: 4px; color: var(--danger); user-select: text; word-break: break-word; }
  }
  .themes { display: grid; grid-template-columns: repeat(4, 1fr); gap: 8px; }
  .theme {
    display: flex; flex-direction: column; align-items: center; gap: 8px; padding: 12px 6px 10px; border-radius: var(--radius-m);
    border: 1px solid var(--border); font-size: 13px; font-weight: 550; color: var(--fg-muted); transition: border-color .15s, background .15s, color .15s;
  }
  .theme:hover { background: var(--bg-hover); color: var(--fg); }
  .theme.active { border-color: var(--accent); box-shadow: 0 0 0 3px var(--accent-soft); color: var(--fg); }
  .swatch { display: grid; place-items: center; width: 44px; height: 32px; border-radius: var(--radius-m); border: 1px solid var(--border); }
  /* Swatches preview each theme, so they intentionally show that theme's own paper/ink. */
  .system .swatch { background: linear-gradient(135deg, #ffffff 50%, #000000 50%); color: #ffffff; }
  /* White ink blended by difference: black on the light half, white on the dark half. */
  .system .swatch :global(.icon) { mix-blend-mode: difference; }
  .light .swatch { background: #ffffff; color: #000000; }
  .dark .swatch { background: #000000; color: #ededed; }
  .sepia .swatch { background: #f4ecd8; color: #3b2f25; }
  .about { flex-direction: row; align-items: flex-start; }
  .logo { flex: none; display: grid; place-items: center; width: 40px; height: 40px; border-radius: var(--radius-m); background: var(--accent); color: var(--accent-fg); }
  .ver { color: var(--fg-faint); font-size: 13px; }
  .about p { margin: 4px 0 0; color: var(--fg-muted); font-size: 14px; line-height: 1.55; }
  @media (max-width: 899px) {
    .wrap { padding: 16px 16px calc(32px + var(--safe-bottom)); }
    h1 { display: none; }
    .themes { grid-template-columns: repeat(2, 1fr); }
    .wrap :global(.buttons > .btn) { flex: 1; }
  }
</style>
