<script lang="ts">
  import Icon from "./Icon.svelte";
  import type { IconName } from "./icons";

  let {
    icon,
    label,
    onclick,
    active = false,
    disabled = false,
    size = 20,
  }: {
    icon: IconName;
    label: string;
    onclick?: (e: MouseEvent) => void;
    active?: boolean;
    disabled?: boolean;
    size?: number;
  } = $props();
</script>

<button
  type="button"
  class="icon-btn"
  class:active
  {disabled}
  aria-label={label}
  aria-pressed={active ? true : undefined}
  title={label}
  {onclick}>
  <Icon name={icon} {size} />
</button>

<style>
  .icon-btn {
    width: 44px; height: 44px; flex: none;
    display: inline-grid; place-items: center;
    border-radius: var(--radius-m); color: var(--fg-muted);
    transition: background-color .15s var(--ease), color .15s var(--ease), transform .1s var(--ease);
  }
  .icon-btn:hover { background: var(--bg-hover); color: var(--fg); }
  .icon-btn:active { transform: scale(.94); }
  .icon-btn.active { color: var(--accent); background: var(--accent-soft); }
  .icon-btn:disabled { opacity: .35; pointer-events: none; }
  .icon-btn:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
</style>
