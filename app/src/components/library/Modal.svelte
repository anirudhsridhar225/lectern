<script lang="ts">
  import type { Snippet } from "svelte";

  let {
    title,
    onclose,
    children,
    actions,
  }: { title: string; onclose: () => void; children: Snippet; actions?: Snippet } = $props();

  let card: HTMLDivElement;
  $effect(() => {
    const el = card.querySelector<HTMLElement>("input, textarea, button.primary");
    el?.focus();
  });
  function onkey(e: KeyboardEvent) {
    if (e.key === "Escape") { e.stopPropagation(); onclose(); }
  }
</script>

<svelte:window onkeydown={onkey} />

<div class="backdrop" role="presentation" onclick={onclose}></div>
<div class="wrap" role="presentation">
  <div class="card" role="dialog" aria-modal="true" aria-label={title} bind:this={card}>
    <h2>{title}</h2>
    <div class="body">{@render children()}</div>
    {#if actions}<div class="actions">{@render actions()}</div>{/if}
  </div>
</div>

<style>
  .backdrop {
    position: fixed; inset: 0; z-index: 90; background: rgba(0,0,0,.36);
    animation: fade .18s var(--ease);
  }
  .wrap {
    position: fixed; inset: 0; z-index: 91; display: grid; place-items: center; pointer-events: none;
    padding: calc(16px + var(--safe-top)) 16px calc(16px + var(--safe-bottom));
  }
  .card {
    pointer-events: auto; width: min(420px, 100%); background: var(--bg-elev); color: var(--fg);
    border-radius: var(--radius-l); box-shadow: var(--shadow), 0 24px 60px rgba(0,0,0,.2);
    padding: 20px; animation: pop .22s var(--ease); border: 1px solid var(--border);
  }
  h2 { margin: 0 0 14px; font-size: 18px; font-weight: 650; letter-spacing: -.01em; }
  .body { user-select: text; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; margin-top: 20px; }
  @keyframes fade { from { opacity: 0; } }
  @keyframes pop { from { opacity: 0; transform: translateY(8px) scale(.97); } }
</style>
