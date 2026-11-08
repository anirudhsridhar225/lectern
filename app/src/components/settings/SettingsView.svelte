<script lang="ts">
  import { onMount } from "svelte";
  import Icon from "../common/Icon.svelte";
  import type { IconName } from "../common/icons";
  import { api, type SyncConfig } from "../../lib/api";
  import { nav, applyTheme, type Theme } from "../../lib/nav.svelte";
  import { importOpmlFlow, exportOpmlFlow } from "../../lib/opml";
  import { syncNow, invalidateSyncConfig, onSyncDone } from "../../lib/sync";
  import { feeds } from "../../lib/feeds.svelte";
  import { toast } from "../../lib/ui.svelte";
  import { errMsg, timeAgo, fullDate } from "../../lib/util";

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

  let cfg = $state<SyncConfig | null>(null);
  let serverUrl = $state("");
  let token = $state("");
  let showToken = $state(false);
  let saving = $state(false);
  let syncing = $state(false);
  let now = $state(Date.now());

  async function loadCfg(fillForm = false) {
    try {
      cfg = await api.getSyncConfig();
      if (fillForm) {
        serverUrl = cfg.server_url;
        token = cfg.token;
      }
    } catch (e) {
      toast(`Couldn't read sync settings: ${errMsg(e)}`, "error");
    }
  }

  onMount(() => {
    loadCfg(true);
    const off = onSyncDone(() => loadCfg());
    const t = setInterval(() => (now = Date.now()), 30_000);
    return () => { off(); clearInterval(t); };
  });

  const dirty = $derived(!!cfg && (serverUrl.trim() !== cfg.server_url || token !== cfg.token));
  const configured = $derived(!!cfg?.server_url);

  async function save(e?: Event) {
    e?.preventDefault();
    saving = true;
    try {
      let url = serverUrl.trim().replace(/\/+$/, "");
      if (url && !/^https?:\/\//i.test(url)) url = `https://${url}`;
      serverUrl = url;
      await api.setSyncConfig(url, token.trim());
      invalidateSyncConfig();
      await loadCfg();
      toast(url ? "Sync settings saved" : "Sync turned off", "success");
      if (url) await doSync();
    } catch (err) {
      toast(`Couldn't save: ${errMsg(err)}`, "error");
    } finally {
      saving = false;
    }
  }

  async function doSync() {
    syncing = true;
    try {
      const r = await syncNow();
      if (r) toast(`Synced — ${r.pushed} sent, ${r.pulled} received${r.uploaded ? `, ${r.uploaded} files uploaded` : ""}`, "success");
    } catch (err) {
      toast(`Sync failed: ${errMsg(err)}`, "error");
    } finally {
      syncing = false;
      await loadCfg();
    }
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

    <section>
      <h2>Sync</h2>
      <div class="card">
        <p class="hint">Keep feeds, read state, books and reading progress in sync across your devices with a Lectern sync server.</p>
        <form class="form" onsubmit={save}>
          <label class="field">
            <span>Server URL</span>
            <input class="input" type="url" inputmode="url" autocapitalize="off" spellcheck="false" placeholder="https://sync.example.com" bind:value={serverUrl} />
          </label>
          <label class="field">
            <span>Token</span>
            <div class="pw">
              <input class="input" type={showToken ? "text" : "password"} autocapitalize="off" spellcheck="false" autocomplete="off" placeholder="Access token" bind:value={token} />
              <button type="button" class="icon-btn" onclick={() => (showToken = !showToken)} aria-label={showToken ? "Hide token" : "Show token"}>
                <Icon name={showToken ? "eye-off" : "eye"} size={18} />
              </button>
            </div>
          </label>
          <div class="buttons">
            <button class="btn btn-primary" type="submit" disabled={saving || !dirty}>{saving ? "Saving…" : "Save"}</button>
            <button class="btn" type="button" onclick={doSync} disabled={!configured || syncing || dirty}>
              <Icon name="refresh" size={16} class={syncing ? "spin" : ""} /> {syncing ? "Syncing…" : "Sync now"}
            </button>
          </div>
        </form>
        {#if cfg}
          <div class="status" class:bad={!!cfg.last_error}>
            <Icon name={cfg.last_error ? "alert" : configured ? "cloud" : "info"} size={16} />
            <div>
              {#if !configured}
                Sync is off. Everything stays on this device.
              {:else if cfg.last_sync}
                <span title={fullDate(cfg.last_sync)}>Last synced {timeAgo(cfg.last_sync, now)}</span>
              {:else}
                Not synced yet.
              {/if}
              {#if cfg.last_error}<div class="err">{cfg.last_error}</div>{/if}
            </div>
          </div>
        {/if}
      </div>
    </section>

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
          <strong>Lectern</strong> <span class="ver">0.1.0</span>
          <p>A calm place to read — your feeds, books and papers in one app. Everything is stored on your device and works offline; sync is optional and goes only to the server you choose.</p>
        </div>
      </div>
    </section>
  </div>
</div>

<style>
  .settings { height: 100%; }
  .wrap { max-width: 640px; margin: 0 auto; padding: 32px 24px calc(48px + var(--safe-bottom)); }
  h1 { margin: 0 0 24px; font-size: 28px; font-weight: 750; letter-spacing: -.025em; }
  section { margin-bottom: 28px; }
  h2 { margin: 0 0 8px 4px; font-size: 12px; font-weight: 650; letter-spacing: .06em; text-transform: uppercase; color: var(--fg-faint); }
  .card { background: var(--bg-elev); border: 1px solid var(--border); border-radius: var(--radius-l); padding: 16px; display: flex; flex-direction: column; gap: 14px; }
  .row { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
  .text { display: flex; flex-direction: column; gap: 2px; }
  .text span, .hint { color: var(--fg-muted); font-size: 13.5px; }
  .hint { margin: 0; line-height: 1.5; }
  .themes { display: grid; grid-template-columns: repeat(4, 1fr); gap: 8px; }
  .theme {
    display: flex; flex-direction: column; align-items: center; gap: 8px; padding: 12px 6px 10px; border-radius: var(--radius-m);
    border: 1px solid var(--border); font-size: 13px; font-weight: 550; color: var(--fg-muted); transition: border-color .15s, background .15s, color .15s;
  }
  .theme:hover { background: var(--bg-hover); color: var(--fg); }
  .theme.active { border-color: var(--accent); box-shadow: 0 0 0 3px var(--accent-soft); color: var(--fg); }
  .swatch { display: grid; place-items: center; width: 44px; height: 32px; border-radius: 8px; border: 1px solid rgba(0,0,0,.1); }
  /* Swatches preview each theme, so they intentionally show that theme's own paper/ink. */
  .system .swatch { background: linear-gradient(135deg, #f7f6f3 50%, #1c1c1a 50%); color: #c2410c; }
  .light .swatch { background: #ffffff; color: #1d1c1a; }
  .dark .swatch { background: #1c1c1a; color: #ecebe7; }
  .sepia .swatch { background: #f4ecd8; color: #3b2f25; }
  .form { display: flex; flex-direction: column; gap: 12px; }
  .pw { position: relative; display: flex; }
  .pw .input { padding-right: 44px; }
  .pw .icon-btn { position: absolute; right: 2px; top: 50%; translate: 0 -50%; }
  .buttons { display: flex; flex-wrap: wrap; gap: 8px; }
  .status { display: flex; gap: 10px; align-items: flex-start; padding: 10px 12px; border-radius: var(--radius-m); background: var(--bg-sunken); font-size: 13.5px; color: var(--fg-muted); }
  .status :global(.icon) { margin-top: 1px; }
  .status.bad :global(.icon) { color: var(--accent); }
  .err { margin-top: 4px; color: var(--accent); user-select: text; word-break: break-word; }
  .about { flex-direction: row; align-items: flex-start; }
  .logo { flex: none; display: grid; place-items: center; width: 40px; height: 40px; border-radius: 11px; background: var(--accent); color: var(--accent-fg); }
  .ver { color: var(--fg-faint); font-size: 13px; }
  .about p { margin: 4px 0 0; color: var(--fg-muted); font-size: 14px; line-height: 1.55; }
  @media (max-width: 899px) {
    .wrap { padding: 16px 16px calc(32px + var(--safe-bottom)); }
    h1 { display: none; }
    .themes { grid-template-columns: repeat(2, 1fr); }
    .buttons > :global(.btn) { flex: 1; }
  }
</style>
