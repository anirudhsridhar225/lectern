<script lang="ts">
  import { fly } from "svelte/transition";
  import { flip } from "svelte/animate";
  import Icon from "./Icon.svelte";
  import { toasts, dismissToast, media } from "../../lib/ui.svelte";
</script>

<div class="toasts" class:mobile={!media.desktop} aria-live="polite">
  {#each toasts as t (t.id)}
    <div class="toast {t.kind}" animate:flip={{ duration: 200 }} in:fly={{ y: 16, duration: 220 }} out:fly={{ y: 8, duration: 160 }}>
      <Icon name={t.kind === "error" ? "alert" : t.kind === "success" ? "check-circle" : "info"} size={18} />
      <span class="msg">{t.message}</span>
      {#if t.action}
        <button class="act" onclick={() => { t.action!.run(); dismissToast(t.id); }}>{t.action.label}</button>
      {/if}
      <button class="close" onclick={() => dismissToast(t.id)} aria-label="Dismiss"><Icon name="x" size={14} /></button>
    </div>
  {/each}
</div>

<style>
  .toasts {
    position: fixed; z-index: 100; right: 20px; bottom: 20px; display: flex; flex-direction: column; gap: 8px;
    align-items: flex-end; pointer-events: none; max-width: min(420px, calc(100vw - 32px));
  }
  .toasts.mobile { left: 16px; right: 16px; max-width: none; align-items: stretch; bottom: calc(68px + var(--safe-bottom)); }
  .toast {
    pointer-events: auto; display: flex; align-items: center; gap: 10px; padding: 10px 10px 10px 14px;
    border-radius: var(--radius-m); background: var(--fg); color: var(--bg); box-shadow: var(--shadow);
    font-size: 14px; font-weight: 500;
  }
  .toast.error :global(.icon) { color: var(--accent); }
  .msg { flex: 1; min-width: 0; }
  .act { font-weight: 650; color: var(--accent); padding: 4px 6px; }
  .close { opacity: .6; display: grid; place-items: center; width: 24px; height: 24px; border-radius: 6px; }
  .close:hover { opacity: 1; }
</style>
