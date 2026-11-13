<script lang="ts">
  // Settings → What syncs: per-device categories, the default for new items, and when
  // book files come to this device. Applies to paired devices and the sync server.
  import { onMount } from "svelte";
  import Switch from "../common/Switch.svelte";
  import { api, type DownloadPolicy, type SyncCategory, type SyncScope, type SyncSettings } from "../../lib/api";
  import { scheduleSync } from "../../lib/sync";
  import { toast } from "../../lib/ui.svelte";
  import { errMsg } from "../../lib/util";

  let settings = $state.raw<SyncSettings | null>(null);

  async function load() {
    try {
      settings = await api.getSyncSettings();
    } catch (e) {
      toast(`Couldn't read sync settings: ${errMsg(e)}`, "error");
    }
  }
  onMount(load);

  const categories: Record<SyncCategory, { label: string; hint: string }> = {
    feed: { label: "Feeds and folders", hint: "Subscriptions, names and folders." },
    article_state: { label: "Read and starred", hint: "Which articles you've read or starred." },
    book: { label: "Library", hint: "Which books you have, with titles and covers." },
    book_progress: { label: "Reading progress", hint: "Where you are in each book." },
  };

  async function setCategory(kind: SyncCategory, on: boolean) {
    try {
      await api.setSyncCategory(kind, on);
      await load();
      // Turning one back on catches up from the other devices right away.
      if (on) scheduleSync(0);
    } catch (e) {
      toast(`Couldn't change that: ${errMsg(e)}`, "error");
    }
  }

  async function setDefaultScope(scope: SyncScope) {
    try {
      await api.setDefaultScope(scope);
      await load();
    } catch (e) {
      toast(`Couldn't change that: ${errMsg(e)}`, "error");
    }
  }

  async function setPolicy(policy: DownloadPolicy) {
    try {
      await api.setDownloadPolicy(policy);
      await load();
      if (policy === "auto") scheduleSync(0);
    } catch (e) {
      toast(`Couldn't change that: ${errMsg(e)}`, "error");
    }
  }

  const policyHint: Record<DownloadPolicy, string> = {
    auto: "Every book is downloaded as soon as another device has it.",
    on_open: "A book downloads the first time you open it here. Saves space.",
    never: "This device keeps the list and your progress, but never the files.",
  };
</script>

<section>
  <h2>What syncs from this device</h2>
  <div class="card">
    {#each Object.entries(categories) as [kind, c] (kind)}
      {@const on = settings?.categories.find(([k]) => k === kind)?.[1] ?? true}
      <div class="row">
        <div class="text"><strong>{c.label}</strong><span>{c.hint}</span></div>
        <Switch label={c.label} checked={on} disabled={!settings} onchange={(v) => setCategory(kind as SyncCategory, v)} />
      </div>
    {/each}
    <p class="hint">
      Turned off, this device stops sending <em>and</em> receiving that kind of data. Your other devices are unaffected.
      To keep a single feed or book here, use <strong>Keep on this device only</strong> in its menu.
    </p>
  </div>

  <div class="card more">
    <div class="row wrap-row">
      <div class="text">
        <strong>New feeds and books</strong>
        <span>{settings?.default_scope === "local" ? "Stay on this device until you choose to sync them." : "Sync to your other devices."}</span>
      </div>
      <div class="seg" role="group" aria-label="New feeds and books">
        <button class:active={settings?.default_scope !== "local"} onclick={() => setDefaultScope("synced")}>Sync</button>
        <button class:active={settings?.default_scope === "local"} onclick={() => setDefaultScope("local")}>This device only</button>
      </div>
    </div>
    <div class="row wrap-row">
      <div class="text">
        <strong>Book files</strong>
        <span>{settings ? policyHint[settings.download_policy] : ""}</span>
      </div>
      <div class="seg" role="group" aria-label="Download book files">
        <button class:active={settings?.download_policy === "auto"} onclick={() => setPolicy("auto")}>Automatically</button>
        <button class:active={settings?.download_policy === "on_open"} onclick={() => setPolicy("on_open")}>When opened</button>
        <button class:active={settings?.download_policy === "never"} onclick={() => setPolicy("never")}>Never</button>
      </div>
    </div>
  </div>
</section>

<style>
  .more { margin-top: 10px; }
  /* Segmented controls keep their labels on one line and drop below the text when tight. */
  .wrap-row { flex-wrap: wrap; }
  .wrap-row .text { flex: 1 1 220px; }
  .wrap-row .seg { flex: none; }
  .wrap-row .seg button { white-space: nowrap; }
</style>
