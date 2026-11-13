<script lang="ts">
  // Settings → Devices: pair devices directly (no account), see how each one is
  // reached, and choose which network paths Lectern may use.
  import { onMount } from "svelte";
  import Icon from "../common/Icon.svelte";
  import Dialog from "../common/Dialog.svelte";
  import Switch from "../common/Switch.svelte";
  import { api, type DevicesStatus, type Invite, type NetConfig, type PeerInfo } from "../../lib/api";
  import { onSyncDone, syncNow } from "../../lib/sync";
  import { toast, confirmDialog } from "../../lib/ui.svelte";
  import { errMsg, timeAgo, fullDate } from "../../lib/util";

  let status = $state.raw<DevicesStatus | null>(null);
  let now = $state(Date.now());

  async function load() {
    try {
      status = await api.p2pStatus();
    } catch (e) {
      toast(`Couldn't read devices: ${errMsg(e)}`, "error");
    }
  }

  onMount(() => {
    load();
    const off = onSyncDone(load);
    const t = setInterval(() => (now = Date.now()), 1000);
    return () => { off(); clearInterval(t); };
  });

  const peers = $derived(status?.peers ?? []);

  // ---- this device's name ----
  let renaming = $state(false);
  let nameDraft = $state("");
  function startRename() {
    nameDraft = status?.name ?? "";
    renaming = true;
  }
  async function saveName(e: Event) {
    e.preventDefault();
    const name = nameDraft.trim();
    if (!name) return;
    try {
      await api.p2pSetDeviceName(name);
      renaming = false;
      await load();
    } catch (err) {
      toast(`Couldn't rename: ${errMsg(err)}`, "error");
    }
  }

  // ---- show a pairing code ----
  let invite = $state.raw<Invite | null>(null);
  let inviteOpen = $state(false);
  let inviteBusy = $state(false);
  let peersAtInvite = 0;
  const remaining = $derived(invite ? Math.max(0, invite.expires_at - now) : 0);
  const expired = $derived(!!invite && remaining === 0);

  async function newInvite() {
    inviteBusy = true;
    try {
      invite = await api.p2pCreateInvite();
    } catch (e) {
      toast(`Couldn't start pairing: ${errMsg(e)}`, "error");
      inviteOpen = false;
    } finally {
      inviteBusy = false;
    }
  }

  async function openInvite() {
    peersAtInvite = peers.length;
    invite = null;
    inviteOpen = true;
    await newInvite();
    await load(); // P2P may have just started: show this device's id
  }

  // While the code is showing, watch for the other device to join.
  $effect(() => {
    if (!inviteOpen) return;
    const t = setInterval(async () => {
      const s = await api.p2pStatus().catch(() => null);
      if (!s) return;
      status = s;
      if (s.peers.length > peersAtInvite) {
        const joined = s.peers.reduce((a, b) => (a.added_at > b.added_at ? a : b));
        inviteOpen = false;
        toast(`Paired with ${joined.name || "your device"}`, "success");
      }
    }, 2000);
    return () => clearInterval(t);
  });

  async function copyTicket() {
    if (!invite) return;
    try {
      await navigator.clipboard.writeText(invite.ticket);
      toast("Pairing code copied", "success");
    } catch {
      toast("Couldn't access the clipboard", "error");
    }
  }

  function mmss(ms: number) {
    const s = Math.floor(ms / 1000);
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  }

  // ---- enter a pairing code ----
  let joinOpen = $state(false);
  let ticket = $state("");
  let joining = $state(false);
  let joinError = $state("");

  async function join(e: Event) {
    e.preventDefault();
    joining = true;
    joinError = "";
    try {
      const name = await api.p2pPair(ticket.trim());
      joinOpen = false;
      ticket = "";
      toast(`Paired with ${name || "your device"}`, "success");
      await load();
    } catch (err) {
      joinError = errMsg(err);
    } finally {
      joining = false;
    }
  }

  // ---- paired devices ----
  let syncing = $state(false);
  async function syncAll() {
    syncing = true;
    try {
      await syncNow();
    } catch {
      // Server errors show under Sync server; device errors show per device below.
    } finally {
      syncing = false;
      await load();
    }
  }

  async function revoke(p: PeerInfo) {
    const ok = await confirmDialog({
      title: `Remove ${p.name || "this device"}?`,
      message:
        "It stops syncing with all of your devices. What's already on it stays there. You can pair it again later.",
      confirmLabel: "Remove device",
      danger: true,
    });
    if (!ok) return;
    try {
      await api.p2pRevoke(p.node_id);
      await load();
    } catch (err) {
      toast(`Couldn't remove the device: ${errMsg(err)}`, "error");
    }
  }

  const pathLabel: Record<PeerInfo["path"], string> = {
    lan: "Same network",
    direct: "Direct",
    relay: "Via relay",
    "": "",
  };

  // ---- network ----
  const internetMode = $derived(status?.net.internet.mode ?? "public");
  let relayDraft = $state("");
  let editingRelay = $state(false);

  async function saveNet(net: NetConfig) {
    try {
      await api.p2pSetNet(net);
      await load();
    } catch (err) {
      toast(`Couldn't change network settings: ${errMsg(err)}`, "error");
    }
  }

  function setLan(lan: boolean) {
    if (status) saveNet({ ...status.net, lan });
  }

  function setInternet(mode: "public" | "custom" | "off") {
    if (!status) return;
    if (mode === "custom") {
      const cur = status.net.internet;
      relayDraft = cur.mode === "custom" ? cur.url : "";
      editingRelay = true;
      return;
    }
    editingRelay = false;
    saveNet({ ...status.net, internet: { mode } });
  }

  async function saveRelay(e: Event) {
    e.preventDefault();
    if (!status) return;
    await saveNet({ ...status.net, internet: { mode: "custom", url: relayDraft.trim() } });
    editingRelay = false;
  }

  const relayUrl = $derived(status?.net.internet.mode === "custom" ? status.net.internet.url : "");
</script>

<section>
  <h2>Devices</h2>
  <div class="card">
    <div class="row">
      {#if renaming}
        <form class="rename" onsubmit={saveName}>
          <input class="input" bind:value={nameDraft} maxlength="60" aria-label="This device's name" data-autofocus />
          <button class="btn small btn-primary" type="submit" disabled={!nameDraft.trim()}>Save</button>
          <button class="btn small" type="button" onclick={() => (renaming = false)}>Cancel</button>
        </form>
      {:else}
        <div class="text">
          <strong>{status?.name ?? "This device"} <span class="tag">This device</span></strong>
          <span>
            {#if !peers.length}
              Not paired with anything yet.
            {:else}
              Syncs directly with {peers.length} other device{peers.length === 1 ? "" : "s"}.
            {/if}
          </span>
        </div>
        <button class="btn small" type="button" onclick={startRename}>Rename</button>
      {/if}
    </div>

    {#if peers.length}
      <ul class="peers">
        {#each peers as p (p.node_id)}
          <li class="row">
            <div class="text">
              <strong>
                {p.name || "Unnamed device"}
                {#if p.path}<span class="path {p.path}">{pathLabel[p.path]}</span>{/if}
              </strong>
              <span title={p.last_seen ? fullDate(p.last_seen) : undefined}>
                {p.last_seen ? `Synced ${timeAgo(p.last_seen, now)}` : "Not synced yet"}
              </span>
              {#if p.last_error}<span class="err">Last attempt failed: {p.last_error}</span>{/if}
            </div>
            <button class="btn small" type="button" onclick={() => revoke(p)}>Remove</button>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="hint">
        Pair your phone, tablet or another computer and they keep each other up to date: directly over your
        Wi-Fi, or across the internet through an encrypted relay. No account, and nothing stored on a server.
      </p>
    {/if}

    <div class="buttons">
      <button class="btn btn-primary" type="button" onclick={openInvite}><Icon name="plus" size={16} /> Pair a device</button>
      <button class="btn" type="button" onclick={() => { joinError = ""; joinOpen = true; }}>Enter a pairing code</button>
      {#if peers.length}
        <button class="btn" type="button" onclick={syncAll} disabled={syncing}>
          <Icon name="refresh" size={16} class={syncing ? "spin" : ""} /> {syncing ? "Syncing…" : "Sync now"}
        </button>
      {/if}
    </div>
  </div>

  <div class="card net">
    <div class="row">
      <div class="text">
        <strong>Local network</strong>
        <span>Find your devices on the same Wi-Fi. Works without internet.</span>
      </div>
      <Switch label="Local network" checked={status?.net.lan ?? true} onchange={setLan} disabled={!status} />
    </div>
    <div class="row wrap-row">
      <div class="text">
        <strong>Internet</strong>
        <span>
          {#if internetMode === "off"}
            Off: devices only sync on the same network.
          {:else if internetMode === "custom"}
            Through your own relay{relayUrl ? ` (${relayUrl.replace(/^https?:\/\//, "")})` : ""}.
          {:else}
            Reach your devices anywhere. Relayed traffic is end-to-end encrypted.
          {/if}
        </span>
      </div>
      <div class="seg" role="group" aria-label="Internet connections">
        <button class:active={internetMode === "public" && !editingRelay} onclick={() => setInternet("public")}>Public relays</button>
        <button class:active={internetMode === "custom" || editingRelay} onclick={() => setInternet("custom")}>Own relay</button>
        <button class:active={internetMode === "off" && !editingRelay} onclick={() => setInternet("off")}>Off</button>
      </div>
    </div>
    {#if editingRelay}
      <form class="relay" onsubmit={saveRelay}>
        <label class="field">
          <span>Relay URL</span>
          <input class="input" type="url" inputmode="url" autocapitalize="off" spellcheck="false"
            placeholder="https://relay.example.com" bind:value={relayDraft} data-autofocus />
          <small>An <code>iroh-relay</code> server you run. Every device needs the same setting.</small>
        </label>
        <div class="buttons">
          <button class="btn btn-primary small" type="submit" disabled={!relayDraft.trim()}>Use this relay</button>
          <button class="btn small" type="button" onclick={() => (editingRelay = false)}>Cancel</button>
        </div>
      </form>
    {/if}
  </div>
</section>

<Dialog open={inviteOpen} title="Pair a device" onclose={() => (inviteOpen = false)}>
  <div class="invite">
    <p class="hint">On the other device, open <strong>Settings → Devices → Enter a pairing code</strong> and paste this code.</p>
    <div class="qr" class:faded={expired || !invite}>
      {#if invite}
        <!-- SVG generated by the Rust core (qrcode crate) from the ticket; contains no user input. -->
        {@html invite.qr_svg}
      {:else}
        <Icon name="refresh" size={22} class="spin" />
      {/if}
    </div>
    {#if invite}
      <div class="ticket">
        <code title={invite.ticket}>{invite.ticket}</code>
        <button class="btn small" type="button" onclick={copyTicket} disabled={expired}><Icon name="copy" size={15} /> Copy</button>
      </div>
      <p class="expiry" role="status">
        {#if expired}
          This code expired.
          <button class="link" type="button" onclick={newInvite} disabled={inviteBusy}>Make a new one</button>
        {:else}
          Works once · expires in {mmss(remaining)} · waiting for the other device…
        {/if}
      </p>
    {/if}
  </div>
</Dialog>

<Dialog open={joinOpen} title="Enter a pairing code" onclose={() => (joinOpen = false)}>
  <form class="join" onsubmit={join} id="join-form">
    <label class="field">
      <span>Pairing code from your other device</span>
      <textarea class="input" rows="4" spellcheck="false" autocapitalize="off" placeholder="lectern1:…"
        bind:value={ticket} disabled={joining} data-autofocus></textarea>
      <small>On that device: Settings → Devices → Pair a device.</small>
    </label>
    {#if joinError}
      <div class="err" role="alert"><Icon name="alert" size={15} /> {joinError}</div>
    {/if}
  </form>
  {#snippet actions()}
    <button class="btn" type="button" onclick={() => (joinOpen = false)}>Cancel</button>
    <button class="btn btn-primary" type="submit" form="join-form" disabled={joining || !ticket.trim()}>
      {joining ? "Pairing…" : "Pair"}
    </button>
  {/snippet}
</Dialog>

<style>
  .net { margin-top: 10px; }
  .peers { list-style: none; margin: 0; padding: 0; border-top: 1px solid var(--border); }
  .peers .row { padding: 12px 0; border-bottom: 1px solid var(--border); }
  .peers .row:last-child { border-bottom: none; padding-bottom: 0; }
  .text strong { display: inline-flex; align-items: center; gap: 6px; flex-wrap: wrap; }
  .path {
    font-size: 11px; font-weight: 650; padding: 2px 7px; border-radius: 999px;
    background: var(--bg-sunken); color: var(--fg-muted); border: 1px solid var(--border);
  }
  .path.lan { color: var(--fg); }
  .path.relay { border-style: dashed; }
  .rename { display: flex; gap: 8px; align-items: center; flex: 1; }
  .rename .input { flex: 1; min-width: 0; }
  /* Segmented controls keep their labels on one line and drop below the text when tight. */
  .wrap-row { flex-wrap: wrap; }
  .wrap-row .text { flex: 1 1 220px; }
  .wrap-row .seg { flex: none; }
  .wrap-row .seg button { white-space: nowrap; }
  .relay { display: flex; flex-direction: column; gap: 10px; }
  .relay code { font-size: 11.5px; }

  .invite { display: flex; flex-direction: column; align-items: center; gap: 14px; }
  .invite .hint { text-align: center; }
  /* Always dark-on-white: scanners need the contrast, whatever the theme. */
  .qr {
    display: grid; place-items: center; width: 232px; height: 232px; padding: 8px; border-radius: var(--radius-m);
    background: #fff; color: #111; transition: opacity .2s;
  }
  .qr :global(svg) { width: 100%; height: 100%; }
  .qr.faded { opacity: .35; }
  .ticket { display: flex; gap: 8px; align-items: center; width: 100%; }
  .ticket code {
    flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; user-select: all;
    font-family: ui-monospace, "SF Mono", Menlo, monospace; font-size: 12px;
    padding: 8px 10px; border-radius: var(--radius-s); background: var(--bg-sunken); border: 1px solid var(--border);
  }
  .expiry { margin: 0; font-size: 13px; color: var(--fg-muted); text-align: center; }
  .join textarea { resize: vertical; font-family: ui-monospace, "SF Mono", Menlo, monospace; font-size: 12.5px; word-break: break-all; }
  .join .err { display: flex; gap: 6px; align-items: flex-start; margin-top: 10px; }
  .link { font: inherit; color: var(--accent); text-decoration: underline; }
</style>
