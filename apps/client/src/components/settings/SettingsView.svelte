<script lang="ts">
  import { onMount } from "svelte";
  import Icon from "../common/Icon.svelte";
  import DevicesSection from "./DevicesSection.svelte";
  import SyncSection from "./SyncSection.svelte";
  import type { IconName } from "../common/icons";
  import { api, onAuthChanged, type AccountInfo, type SessionInfo } from "../../lib/api";
  import { nav, applyTheme, type Theme } from "../../lib/nav.svelte";
  import { importOpmlFlow, exportOpmlFlow } from "../../lib/opml";
  import { syncNow, invalidateSyncConfig, onSyncDone } from "../../lib/sync";
  import { feeds } from "../../lib/feeds.svelte";
  import { toast, confirmDialog } from "../../lib/ui.svelte";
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

  let acct = $state<AccountInfo | null>(null);
  let serverUrl = $state("");
  let saving = $state(false);
  let waiting = $state(false); // browser open, waiting for the redirect
  let syncing = $state(false);
  let sessions = $state<SessionInfo[] | null>(null);
  let now = $state(Date.now());

  async function load(fillForm = false) {
    try {
      acct = await api.getAccount();
      if (fillForm) serverUrl = acct.server_url;
      if (acct.signed_in && sessions === null) loadSessions();
      if (!acct.signed_in) sessions = null;
    } catch (e) {
      toast(`Couldn't read account settings: ${errMsg(e)}`, "error");
    }
  }

  async function loadSessions() {
    try {
      sessions = await api.listSessions();
    } catch {
      sessions = null;
    }
  }

  onMount(() => {
    load(true);
    const offSync = onSyncDone(() => load());
    let offAuth: (() => void) | undefined;
    onAuthChanged(() => {
      waiting = false;
      sessions = null;
      load(true);
    }).then((u) => (offAuth = u));
    const t = setInterval(() => (now = Date.now()), 30_000);
    return () => { offSync(); offAuth?.(); clearInterval(t); };
  });

  const urlDirty = $derived(!!acct && normalizeUrl(serverUrl) !== acct.server_url);
  const signedIn = $derived(!!acct?.signed_in);

  function normalizeUrl(u: string) {
    let url = u.trim().replace(/\/+$/, "");
    if (url && !/^https?:\/\//i.test(url)) url = `https://${url}`;
    return url;
  }

  async function saveUrl() {
    const url = normalizeUrl(serverUrl);
    serverUrl = url;
    await api.setServerUrl(url);
    invalidateSyncConfig();
    await load();
  }

  async function signIn(e?: Event) {
    e?.preventDefault();
    saving = true;
    try {
      if (urlDirty) await saveUrl();
      if (!acct?.server_url) {
        toast("Enter your server URL first", "error");
        return;
      }
      await api.signIn();
      waiting = true;
    } catch (err) {
      toast(`Couldn't start sign-in: ${errMsg(err)}`, "error");
    } finally {
      saving = false;
    }
  }

  async function signOut() {
    const ok = await confirmDialog({
      title: "Sign out of sync?",
      message: "Your feeds and books stay on this device. Sign in again any time to resume syncing.",
      confirmLabel: "Sign out",
    });
    if (!ok) return;
    try {
      await api.signOut();
    } catch (err) {
      toast(`Couldn't sign out: ${errMsg(err)}`, "error");
    }
  }

  async function removeDevice(s: SessionInfo) {
    const ok = await confirmDialog({
      title: `Sign out ${s.device_name || "that device"}?`,
      message: "It stops syncing right away. Its local data stays on it.",
      confirmLabel: "Sign out device",
      danger: true,
    });
    if (!ok) return;
    try {
      await api.revokeSession(s.id);
      await loadSessions();
    } catch (err) {
      toast(`Couldn't sign out the device: ${errMsg(err)}`, "error");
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
      await load();
    }
  }

  const who = $derived(acct?.user ? acct.user.display_name || acct.user.email || "Your account" : "");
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
      <h2>Sync server</h2>
      <div class="card">
        {#if acct && signedIn}
          <div class="row">
            <div class="who">
              <span class="avatar">{who.slice(0, 1).toUpperCase()}</span>
              <div class="text">
                <strong>{who}</strong>
                <span>{acct.user?.email && acct.user.email !== who ? `${acct.user.email} · ` : ""}{acct.server_url.replace(/^https?:\/\//, "")}</span>
              </div>
            </div>
          </div>
          <div class="buttons">
            <button class="btn" type="button" onclick={doSync} disabled={syncing}>
              <Icon name="refresh" size={16} class={syncing ? "spin" : ""} /> {syncing ? "Syncing…" : "Sync now"}
            </button>
            <button class="btn" type="button" onclick={() => api.openAccountPage()}><Icon name="external" size={16} /> Manage account</button>
            <button class="btn" type="button" onclick={signOut}>Sign out</button>
          </div>
        {:else}
          <p class="hint">Optional. Paired devices already sync with each other directly; a Lectern server adds an always-on copy.</p>
          <form class="form" onsubmit={signIn}>
            <label class="field">
              <span>Server URL</span>
              <input class="input" type="url" inputmode="url" autocapitalize="off" spellcheck="false" placeholder="https://lectern.example.com" bind:value={serverUrl} />
            </label>
            {#if acct?.user}
              <p class="hint">Last signed in as {who}.</p>
            {/if}
            <div class="buttons">
              <button class="btn btn-primary" type="submit" disabled={saving || !serverUrl.trim()}>
                {waiting ? "Open browser again" : saving ? "Opening…" : "Sign in"}
              </button>
              {#if waiting}
                <button class="btn" type="button" onclick={() => (waiting = false)}>Cancel</button>
              {/if}
            </div>
            {#if waiting}
              <p class="hint">Finish signing in in your browser, then come back here.</p>
            {/if}
          </form>
        {/if}
        {#if acct}
          <div class="status" class:bad={!!acct.last_error}>
            <Icon name={acct.last_error ? "alert" : signedIn ? "cloud" : "info"} size={16} />
            <div>
              {#if !signedIn}
                Not using a sync server.
              {:else if acct.last_sync}
                <span title={fullDate(acct.last_sync)}>Last synced {timeAgo(acct.last_sync, now)}</span>
              {:else}
                Not synced yet.
              {/if}
              {#if acct.last_error && signedIn}<div class="err">{acct.last_error}</div>{/if}
            </div>
          </div>
        {/if}
      </div>
    </section>

    {#if signedIn && sessions}
      <section>
        <h2>Signed-in devices</h2>
        <div class="card devices">
          {#each sessions as s (s.id)}
            <div class="row">
              <div class="text">
                <strong>{s.device_name || "Unnamed device"}{#if s.current} <span class="tag">This device</span>{/if}</strong>
                <span title={fullDate(s.last_used_at)}>Active {timeAgo(s.last_used_at, now)} · signed in {fullDate(s.created_at)}</span>
              </div>
              {#if !s.current}
                <button class="btn small" type="button" onclick={() => removeDevice(s)}>Sign out</button>
              {/if}
            </div>
          {/each}
          <button class="link danger" type="button" onclick={() => api.openAccountPage("delete")}>Delete account…</button>
        </div>
      </section>
    {/if}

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
          <p>A calm place to read — your feeds, books and papers in one app. Everything is stored on your device and works offline. Your devices sync directly with each other; nothing goes to a server unless you add one.</p>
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
    h2 { margin: 0 0 8px 4px; font-size: 12px; font-weight: 650; letter-spacing: .06em; text-transform: uppercase; color: var(--fg-faint); }
    .card { background: var(--bg-elev); border: 1px solid var(--border); border-radius: var(--radius-l); padding: 16px; display: flex; flex-direction: column; gap: 14px; }
    .row { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
    .text { display: flex; flex-direction: column; gap: 2px; }
    .text span, .hint { color: var(--fg-muted); font-size: 13.5px; }
    .hint { margin: 0; line-height: 1.5; }
    .tag { font-size: 11px; font-weight: 650; color: var(--accent); background: var(--accent-soft); padding: 2px 6px; border-radius: 999px; margin-left: 4px; }
    .btn.small { padding: 4px 10px; font-size: 13px; }
    .buttons { display: flex; flex-wrap: wrap; gap: 8px; }
    .err { margin-top: 4px; color: var(--accent); user-select: text; word-break: break-word; }
  }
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
  .who { display: flex; align-items: center; gap: 12px; min-width: 0; }
  .who .text { min-width: 0; }
  .who .text span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .avatar { flex: none; display: grid; place-items: center; width: 40px; height: 40px; border-radius: 50%; background: var(--accent-soft); color: var(--accent); font-weight: 700; }
  .devices { gap: 0; padding-top: 6px; padding-bottom: 10px; }
  .devices .row { padding: 10px 0; border-bottom: 1px solid var(--border); }
  .link { align-self: flex-start; margin-top: 12px; font-size: 13.5px; color: var(--fg-muted); text-decoration: underline; }
  .link.danger { color: var(--accent); }
  .status { display: flex; gap: 10px; align-items: flex-start; padding: 10px 12px; border-radius: var(--radius-m); background: var(--bg-sunken); font-size: 13.5px; color: var(--fg-muted); }
  .status :global(.icon) { margin-top: 1px; }
  .status.bad :global(.icon) { color: var(--accent); }
  .about { flex-direction: row; align-items: flex-start; }
  .logo { flex: none; display: grid; place-items: center; width: 40px; height: 40px; border-radius: 11px; background: var(--accent); color: var(--accent-fg); }
  .ver { color: var(--fg-faint); font-size: 13px; }
  .about p { margin: 4px 0 0; color: var(--fg-muted); font-size: 14px; line-height: 1.55; }
  @media (max-width: 899px) {
    .wrap { padding: 16px 16px calc(32px + var(--safe-bottom)); }
    h1 { display: none; }
    .themes { grid-template-columns: repeat(2, 1fr); }
    .wrap :global(.buttons > .btn) { flex: 1; }
  }
</style>
