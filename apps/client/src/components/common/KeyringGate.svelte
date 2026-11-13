<script lang="ts">
  // Shown instead of the app on Linux when no Secret Service keyring is running.
  // Lectern keeps this device's sync identity and sign-in there, never in its database.
  import { onMount } from "svelte";
  import { api, type SecretStoreStatus } from "../../lib/api";

  let { status, onready }: { status: SecretStoreStatus; onready: () => void } = $props();
  let latest = $state<string | null>(null);
  const detail = $derived(latest ?? status.detail);
  let checking = $state(false);
  let stillMissing = $state(false);

  async function check() {
    if (checking) return;
    checking = true;
    try {
      const s = await api.secretStoreStatus();
      if (s.available) return onready();
      latest = s.detail;
      stillMissing = true;
    } finally {
      checking = false;
    }
  }

  // Coming back from a terminal or settings app is the usual moment it starts working.
  onMount(() => {
    const onFocus = () => check();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  });
</script>

<div class="gate" role="alertdialog" aria-labelledby="gate-title" aria-describedby="gate-why">
  <div class="card">
    <h1 id="gate-title">Start your system keyring to use Lectern</h1>
    <p id="gate-why">
      Lectern keeps this device's sync identity and your sign-in in the system keyring, not in its
      own files, so a copied library can't impersonate this device. No keyring is running right now.
    </p>

    <h2>Any one of these works</h2>
    <ul>
      <li><strong>GNOME Keyring</strong>: <code>gnome-keyring-daemon --start --components=secrets</code></li>
      <li><strong>KWallet</strong> (KDE): enable it in System Settings → KDE Wallet</li>
      <li><strong>KeePassXC</strong>: Settings → Secret Service Integration → enable</li>
    </ul>
    <p class="hint">It needs an unlocked default collection. Lectern checks again when you come back to this window.</p>

    {#if detail}
      <details>
        <summary>Technical details</summary>
        <pre>{detail}</pre>
      </details>
    {/if}

    <div class="actions">
      {#if stillMissing && !checking}<span class="still" role="status">Still not available</span>{/if}
      <button class="btn btn-primary" onclick={check} disabled={checking}>
        {checking ? "Checking…" : "Check again"}
      </button>
    </div>
  </div>
</div>

<style>
  .gate {
    position: fixed; inset: 0; z-index: 100; display: grid; place-items: center; overflow-y: auto;
    padding: calc(24px + var(--safe-top)) 16px calc(24px + var(--safe-bottom)); background: var(--bg);
  }
  .card {
    width: 100%; max-width: 520px; padding: 28px; border-radius: var(--radius-l);
    background: var(--bg-elev); border: 1px solid var(--border); box-shadow: var(--shadow);
  }
  h1 { margin: 0 0 10px; font-size: 21px; font-weight: 700; letter-spacing: -.02em; text-wrap: balance; }
  h2 { margin: 20px 0 8px; font-size: 13px; font-weight: 650; color: var(--fg-muted); }
  p { margin: 0; color: var(--fg-muted); line-height: 1.55; }
  ul { margin: 0; padding-left: 18px; display: grid; gap: 8px; line-height: 1.5; }
  code, pre {
    font-family: ui-monospace, "SF Mono", Menlo, monospace; font-size: 12.5px;
    background: var(--bg-sunken); border-radius: var(--radius-s); user-select: text;
  }
  code { padding: 1px 6px; overflow-wrap: anywhere; }
  .hint { margin-top: 12px; font-size: 13px; }
  details { margin-top: 16px; font-size: 13px; color: var(--fg-muted); }
  summary { cursor: pointer; }
  pre { margin: 8px 0 0; padding: 10px 12px; white-space: pre-wrap; overflow-wrap: anywhere; }
  .actions { margin-top: 22px; display: flex; align-items: center; justify-content: flex-end; gap: 12px; }
  .still { font-size: 13px; color: var(--fg-faint); }
</style>
