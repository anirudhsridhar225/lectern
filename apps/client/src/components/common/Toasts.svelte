<script lang="ts">
  import { fly } from "svelte/transition";
  import { flip } from "svelte/animate";
  import Icon from "./Icon.svelte";
  import { toasts, dismissToast, media } from "../../lib/ui.svelte";
</script>

<div class="toasts" class:mobile={!media.desktop} aria-live="polite">
  {#each toasts as t (t.id)}
    <div class="toast {t.kind}" animate:flip={{ duration: 200 }} in:fly={{ y: media.desktop ? 16 : -16, duration: 220 }} out:fly={{ y: media.desktop ? 8 : -8, duration: 160 }} role={t.kind === "error" ? "alert" : undefined}>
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
  /* Phones: at the top, under the status bar. At the bottom they sat right above the tab
     bar, where a thumb or the keyboard covers them. */
  .toasts.mobile {
    left: 12px; right: 12px; max-width: none; align-items: stretch;
    top: calc(var(--safe-top) + 8px); bottom: auto;
  }
  .toasts.mobile .toast { align-items: flex-start; padding: 12px 10px 12px 14px; font-size: 15px; line-height: 1.35; }
  .toasts.mobile .toast :global(.icon) { flex: none; margin-top: 1px; }
  .toast {
    pointer-events: auto; display: flex; align-items: center; gap: 10px; padding: 10px 10px 10px 14px;
    border-radius: var(--radius-m); background: var(--bg-elev); color: var(--fg); border: 1px solid var(--border); box-shadow: var(--shadow);
    font-size: 14px; font-weight: 500;
  }
  .toast.error :global(.icon) { color: var(--danger); }
  /* Error text can hold a long file name or path with no spaces: let it wrap anywhere. */
  .msg { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .act { font-weight: 650; color: var(--fg); padding: 4px 6px; text-decoration: underline; text-decoration-thickness: 1px; text-underline-offset: 2px; }
  .close { flex: none; opacity: .6; display: grid; place-items: center; width: 24px; height: 24px; border-radius: var(--radius-s); }
  .close:hover { opacity: 1; }
</style>
