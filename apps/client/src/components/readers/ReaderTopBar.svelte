<script lang="ts">
  import type { Snippet } from "svelte";
  import IconButton from "../common/IconButton.svelte";

  let {
    title,
    subtitle = "",
    visible = true,
    onback,
    actions,
  }: { title: string; subtitle?: string; visible?: boolean; onback: () => void; actions?: Snippet } = $props();
</script>

<header class="topbar" class:hidden={!visible} inert={!visible}>
  <IconButton icon="chevron-left" label="Back to library" onclick={onback} size={22} />
  <div class="titles">
    <div class="t">{title}</div>
    {#if subtitle}<div class="s">{subtitle}</div>{/if}
  </div>
  <div class="actions">{@render actions?.()}</div>
</header>

<style>
  .topbar {
    position: absolute; top: 0; left: 0; right: 0; z-index: 30;
    display: flex; align-items: center; gap: 4px;
    padding: var(--safe-top) max(6px, env(safe-area-inset-right)) 0 max(6px, env(safe-area-inset-left));
    height: calc(52px + var(--safe-top));
    background: color-mix(in srgb, var(--bg-elev) 86%, transparent);
    backdrop-filter: blur(20px) saturate(1.6); -webkit-backdrop-filter: blur(20px) saturate(1.6);
    border-bottom: 1px solid var(--border); color: var(--fg);
    transition: transform .28s var(--ease), opacity .2s var(--ease);
  }
  .topbar.hidden { transform: translateY(-100%); opacity: 0; pointer-events: none; }
  .titles { flex: 1; min-width: 0; text-align: center; padding: 0 4px; }
  .t { font-weight: 600; font-size: 15px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; letter-spacing: -.005em; }
  .s { font-size: 12px; color: var(--fg-muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .actions { display: flex; align-items: center; min-width: 44px; justify-content: flex-end; }
</style>
