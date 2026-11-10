<script lang="ts">
  // Global overlays: toasts and the promise-based confirm dialog (see lib/ui.svelte.ts).
  import Dialog from "./Dialog.svelte";
  import Toasts from "./Toasts.svelte";
  import { confirmState } from "../../lib/ui.svelte";

  function done(ok: boolean) {
    const r = confirmState.req;
    confirmState.req = null;
    r?.resolve(ok);
  }
</script>

<Dialog open={!!confirmState.req} title={confirmState.req?.title ?? ""} onclose={() => done(false)} width={400}>
  {#if confirmState.req?.message}<p class="msg">{confirmState.req.message}</p>{/if}
  {#snippet actions()}
    <button class="btn" onclick={() => done(false)}>Cancel</button>
    <button class="btn btn-primary" class:btn-danger={confirmState.req?.danger} onclick={() => done(true)} data-autofocus>
      {confirmState.req?.confirmLabel ?? "OK"}
    </button>
  {/snippet}
</Dialog>

<Toasts />

<style>
  .msg { margin: 0; color: var(--fg-muted); line-height: 1.5; }
</style>
