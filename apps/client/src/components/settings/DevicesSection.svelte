<script lang="ts">
  // Settings → Devices: pair devices directly (no account), see how each one is
  // reached, and choose which network paths Lectern may use.
  import { onMount } from "svelte";
  import Icon from "../common/Icon.svelte";
  import Dialog from "../common/Dialog.svelte";
  import Switch from "../common/Switch.svelte";
  import {
    api, onPairEvent, type DevicesStatus, type Invite, type NearbyDevice, type NetConfig, type PeerInfo,
  } from "../../lib/api";
  import { onSyncDone, syncNow } from "../../lib/sync";
  import { toast, confirmDialog } from "../../lib/ui.svelte";
  import { errMsg, timeAgo, fullDate } from "../../lib/util";
  import { scan, Format, checkPermissions, requestPermissions } from "@tauri-apps/plugin-barcode-scanner";

  // The camera scanner exists on phones only (tauri-plugin-barcode-scanner).
  const canScan = /Android|iPhone|iPad/i.test(navigator.userAgent);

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
    const unlisten = onPairEvent((e) => {
      if (e.type === "code") {
        // Someone on the network picked this device while "Pair a device" is open.
        if (e.host && inviteOpen) {
          pairError = "";
          compare = { session: e.session, name: e.name, code: e.code, host: true, waiting: false };
        }
      } else if (compare?.session === e.session) {
        if (e.error) {
          compare = null;
          pairError = e.error;
        } else {
          paired(e.name);
        }
      }
    });
    return () => { off(); clearInterval(t); unlisten.then((u) => u()); };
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

  // ---- compare codes (both dialogs) ----
  // Both screens show the same 6 digits; each user confirms they match.
  type Compare = { session: number; name: string; code: string; host: boolean; waiting: boolean };
  let compare = $state.raw<Compare | null>(null);
  let pairError = $state("");

  async function decide(accept: boolean) {
    const c = compare;
    if (!c) return;
    compare = accept ? { ...c, waiting: true } : null;
    await api.p2pPairDecide(c.session, accept).catch(() => {});
  }

  function paired(name: string) {
    compare = null;
    inviteOpen = false;
    joinOpen = false;
    ticket = "";
    toast(`Paired with ${name || "your device"}`, "success");
    load();
  }

  // ---- show a pairing key ----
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
    compare = null;
    pairError = "";
    inviteOpen = true;
    await newInvite();
    await load(); // P2P may have just started: show this device's id
  }

  // Visible to "Join a device" on other devices only while this dialog is open.
  $effect(() => {
    if (!inviteOpen) return;
    api.p2pSetPairingOpen(true).catch((e) => (pairError = errMsg(e)));
    return () => { api.p2pSetPairingOpen(false).catch(() => {}); };
  });

  // While the key is showing, watch for the other device to join with it.
  $effect(() => {
    if (!inviteOpen) return;
    const t = setInterval(async () => {
      const s = await api.p2pStatus().catch(() => null);
      if (!s) return;
      status = s;
      // Code pairing reports its own result.
      if (!compare && s.peers.length > peersAtInvite) {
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
      toast("Pairing key copied", "success");
    } catch {
      toast("Couldn't access the clipboard", "error");
    }
  }

  function mmss(ms: number) {
    const s = Math.floor(ms / 1000);
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  }

  // ---- join a device ----
  let joinOpen = $state(false);
  let ticket = $state("");
  let joining = $state(false);
  let joinError = $state("");
  let nearby = $state.raw<NearbyDevice[]>([]);
  let nearbyLoaded = $state(false);
  let reaching = $state<string | null>(null);
  let useKey = $state(false);

  function openJoin() {
    joinError = "";
    pairError = "";
    compare = null;
    nearby = [];
    nearbyLoaded = false;
    useKey = false;
    joinOpen = true;
  }

  function closeJoin() {
    // Backing out while the code is up says no to the other device too.
    if (compare && !compare.waiting) decide(false);
    compare = null;
    joinOpen = false;
  }

  // Look for devices with "Pair a device" open while the list is showing.
  $effect(() => {
    if (!joinOpen || compare) return;
    let alive = true;
    const poll = async () => {
      try {
        const list = await api.p2pNearby();
        if (alive) nearby = list;
      } catch (e) {
        if (alive) pairError = errMsg(e);
      } finally {
        if (alive) nearbyLoaded = true;
      }
    };
    poll();
    const t = setInterval(poll, 1500);
    return () => { alive = false; clearInterval(t); };
  });

  async function pickNearby(d: NearbyDevice) {
    reaching = d.node_id;
    pairError = "";
    try {
      const s = await api.p2pPairNearby(d.node_id);
      compare = { ...s, host: false, waiting: false };
    } catch (e) {
      pairError = errMsg(e);
    } finally {
      reaching = null;
    }
  }

  async function scanCode() {
    joinError = "";
    try {
      let perm = await checkPermissions();
      if (perm !== "granted") perm = await requestPermissions();
      if (perm !== "granted") {
        joinError = "Lectern needs the camera to scan the QR code. You can paste the pairing key instead.";
        return;
      }
      const result = await scan({ formats: [Format.QRCode], windowed: false });
      ticket = result.content.trim();
      if (ticket) await join();
    } catch (err) {
      // Backing out of the scanner isn't an error worth showing.
      const msg = errMsg(err);
      if (!/cancel/i.test(msg)) joinError = msg;
    }
  }

  async function join(e?: Event) {
    e?.preventDefault();
    joining = true;
    joinError = "";
    try {
      paired(await api.p2pPair(ticket.trim()));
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
      <button class="btn" type="button" onclick={openJoin}>Join a device</button>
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

{#snippet compareView(c: Compare)}
  <div class="compare">
    <p class="hint">
      {#if c.host}<strong>{c.name || "A device"}</strong> wants to pair with this one.{:else}Pairing with <strong>{c.name || "your device"}</strong>.{/if}
      Check that both screens show the same code.
    </p>
    <div class="code" role="status" aria-label="Pairing code">{c.code}</div>
    {#if c.waiting}
      <p class="expiry" role="status"><Icon name="refresh" size={14} class="spin" /> Waiting for {c.name || "the other device"} to confirm…</p>
    {:else}
      <div class="buttons">
        <button class="btn" type="button" onclick={() => decide(false)}>Doesn't match</button>
        <button class="btn btn-primary" type="button" onclick={() => decide(true)} data-autofocus>Codes match</button>
      </div>
    {/if}
  </div>
{/snippet}

<Dialog open={inviteOpen} title="Pair a device" onclose={() => (inviteOpen = false)}>
  {#if compare}
    {@render compareView(compare)}
  {:else}
    <div class="invite">
      <p class="hint">
        On the other device, open <strong>Settings → Devices → Join a device</strong> and pick
        <strong>{status?.name ?? "this device"}</strong>. Not on the same Wi-Fi? Scan this QR code or paste the key.
      </p>
      {#if pairError}<div class="err" role="alert"><Icon name="alert" size={15} /> {pairError}</div>{/if}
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
            This key expired.
            <button class="link" type="button" onclick={newInvite} disabled={inviteBusy}>Make a new one</button>
          {:else}
            Key works once · expires in {mmss(remaining)} · waiting for the other device…
          {/if}
        </p>
      {/if}
    </div>
  {/if}
</Dialog>

<Dialog open={joinOpen} title="Join a device" onclose={closeJoin}>
  {#if compare}
    {@render compareView(compare)}
  {:else}
    <div class="nearby">
      <p class="hint">On the other device, open <strong>Settings → Devices → Pair a device</strong>. It shows up here when it's on the same network.</p>
      {#if pairError}<div class="err" role="alert"><Icon name="alert" size={15} /> {pairError}</div>{/if}
      {#if nearby.length}
        <ul class="nearby-list" aria-label="Nearby devices">
          {#each nearby as d (d.node_id)}
            <li>
              <button class="btn device" type="button" onclick={() => pickNearby(d)} disabled={!!reaching}>
                <Icon name="device" size={18} />
                <span>{d.name || "Unnamed device"}</span>
                {#if reaching === d.node_id}<Icon name="refresh" size={15} class="spin" />{/if}
              </button>
            </li>
          {/each}
        </ul>
      {:else}
        <p class="looking" role="status"><Icon name="refresh" size={14} class="spin" /> {nearbyLoaded ? "Looking for devices on this network…" : "Starting…"}</p>
      {/if}
    </div>

    {#if !useKey}
      <button class="link other" type="button" onclick={() => (useKey = true)}>Use a QR code or pairing key instead</button>
    {:else}
      <form class="join" onsubmit={join} id="join-form">
        <label class="field">
          <span>Pairing key from the other device</span>
          <textarea class="input" rows="3" spellcheck="false" autocapitalize="off" placeholder="lectern1:…"
            bind:value={ticket} disabled={joining} data-autofocus></textarea>
          <small>Shown under the QR code in Pair a device.</small>
        </label>
        {#if canScan}
          <button class="btn scan" type="button" onclick={scanCode} disabled={joining}>Scan the QR code</button>
        {/if}
        {#if joinError}
          <div class="err" role="alert"><Icon name="alert" size={15} /> {joinError}</div>
        {/if}
      </form>
    {/if}
  {/if}
  {#snippet actions()}
    {#if !compare}
      <button class="btn" type="button" onclick={closeJoin}>Cancel</button>
      {#if useKey}
        <button class="btn btn-primary" type="submit" form="join-form" disabled={joining || !ticket.trim()}>
          {joining ? "Pairing…" : "Pair"}
        </button>
      {/if}
    {/if}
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
  .join .scan { width: 100%; margin-top: 10px; }
  .join .err { display: flex; gap: 6px; align-items: flex-start; margin-top: 10px; }
  .link { font: inherit; color: var(--accent); text-decoration: underline; }
  .err { display: flex; gap: 6px; align-items: flex-start; color: var(--accent); }
  .invite .err { width: 100%; }

  .compare { display: flex; flex-direction: column; align-items: center; gap: 16px; text-align: center; }
  .compare .hint { margin: 0; }
  .code {
    font-family: ui-monospace, "SF Mono", Menlo, monospace; font-size: 40px; font-weight: 650;
    letter-spacing: .08em; font-variant-numeric: tabular-nums; padding: 8px 18px;
    border-radius: var(--radius-m); background: var(--bg-sunken); border: 1px solid var(--border);
  }
  .compare .buttons { display: flex; gap: 8px; flex-wrap: wrap; justify-content: center; }
  .compare .expiry { display: inline-flex; gap: 6px; align-items: center; }

  .nearby { display: flex; flex-direction: column; gap: 12px; }
  .nearby .hint { margin: 0; }
  .nearby-list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; }
  .device { width: 100%; justify-content: flex-start; gap: 10px; }
  .device span { flex: 1; text-align: left; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .looking { display: inline-flex; gap: 6px; align-items: center; margin: 4px 0; font-size: 13px; color: var(--fg-muted); }
  .other { display: block; margin-top: 14px; font-size: 13px; }
  .join { margin-top: 14px; }
</style>
