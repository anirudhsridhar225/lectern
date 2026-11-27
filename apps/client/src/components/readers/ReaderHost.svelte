<script lang="ts">
  import { api, type Book } from "../../lib/api";
  import BookCover from "../library/BookCover.svelte";
  import Icon from "../common/Icon.svelte";
  import { displayTitle } from "../library/util";
  import ReaderTopBar from "./ReaderTopBar.svelte";
  import PdfReader from "./PdfReader.svelte";
  import EpubReader from "./EpubReader.svelte";

  let { book, onclose }: { book: Book; onclose: () => void } = $props();

  let data = $state.raw<Uint8Array | null>(null);
  let error = $state<string | null>(null);
  let slow = $state(false);
  let attempt = $state(0);

  $effect(() => {
    const id = book.id;
    attempt;
    let cancelled = false;
    data = null;
    error = null;
    slow = false;
    const slowTimer = setTimeout(() => (slow = true), 400); // avoid flashing a spinner for fast loads
    api
      .bookFile(id)
      .then((bytes) => {
        if (cancelled) return;
        if (!bytes.byteLength) throw new Error("The file is empty.");
        data = bytes;
      })
      .catch((e) => {
        if (!cancelled) error = String(e?.message ?? e);
      })
      .finally(() => clearTimeout(slowTimer));
    return () => {
      cancelled = true;
      clearTimeout(slowTimer);
    };
  });

  function onkey(e: KeyboardEvent) {
    if (!data && e.key === "Escape") onclose();
  }
</script>

<svelte:window onkeydown={onkey} />

<div class="host">
  {#if data}
    {#if book.kind === "pdf"}
      <PdfReader {book} {data} {onclose} />
    {:else}
      <EpubReader {book} {data} {onclose} />
    {/if}
  {:else}
    <ReaderTopBar title={displayTitle(book)} onback={onclose} />
    <div class="center">
      {#if error}
        <div class="state">
          <div class="err-icon"><Icon name="alert" size={30} /></div>
          <h2>Couldn't open this book</h2>
          <p>{error}</p>
          {#if !book.local}<p class="hint">The file is on another of your devices. Open Lectern on it, on the same Wi-Fi, and try again.</p>{/if}
          <div class="actions">
            <button class="btn" onclick={onclose}>Back to library</button>
            <button class="btn primary" onclick={() => attempt++}>Try again</button>
          </div>
        </div>
      {:else}
        <div class="state loading" class:visible={slow || !book.local}>
          <div class="cover"><BookCover {book} showCloud={false} /></div>
          <div class="msg">
            <span class="spinner"></span>
            {book.local ? "Opening…" : "Getting it from your other device…"}
          </div>
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .host {
    position: fixed; inset: 0; z-index: 50; background: var(--bg); color: var(--fg);
    overflow: hidden; animation: enter .28s var(--ease);
  }
  @keyframes enter { from { opacity: 0; transform: scale(.985); } }
  .center { position: absolute; inset: 0; display: grid; place-items: center; padding: 80px 24px; }
  .state { display: flex; flex-direction: column; align-items: center; text-align: center; max-width: 380px; }
  .loading { opacity: 0; transition: opacity .3s var(--ease); }
  .loading.visible { opacity: 1; }
  .cover { width: 132px; margin-bottom: 26px; animation: breathe 2.4s ease-in-out infinite; }
  @keyframes breathe { 50% { transform: translateY(-4px); } }
  .msg { display: flex; align-items: center; gap: 10px; color: var(--fg-muted); font-size: 14px; }
  .spinner {
    width: 16px; height: 16px; border-radius: 50%; border: 2px solid var(--fg-faint); border-top-color: var(--accent);
    animation: spin .8s linear infinite;
  }
  @keyframes spin { to { transform: rotate(360deg); } }
  .err-icon { width: 64px; height: 64px; display: grid; place-items: center; border-radius: var(--radius-l); background: var(--danger-soft); color: var(--danger); }
  h2 { margin: 18px 0 6px; font-size: 19px; font-weight: 650; }
  p { margin: 0 0 8px; color: var(--fg-muted); line-height: 1.5; user-select: text; overflow-wrap: anywhere; }
  .hint { font-size: 13px; color: var(--fg-faint); }
  .actions { display: flex; gap: 10px; margin-top: 16px; flex-wrap: wrap; justify-content: center; }
  .btn { min-height: 44px; padding: 0 18px; border-radius: var(--radius-m); font-weight: 600; background: var(--bg-sunken); }
  .btn.primary { background: var(--accent); color: var(--accent-fg); }
</style>
