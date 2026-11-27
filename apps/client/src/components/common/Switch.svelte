<script lang="ts">
  // On/off toggle. A button with role="switch", so it works with keyboard and screen readers.
  let {
    checked,
    onchange,
    label,
    disabled = false,
  }: { checked: boolean; onchange: (on: boolean) => void; label: string; disabled?: boolean } = $props();
</script>

<button
  type="button"
  class="switch"
  role="switch"
  aria-checked={checked}
  aria-label={label}
  {disabled}
  onclick={() => onchange(!checked)}>
  <span class="knob"></span>
</button>

<style>
  .switch {
    flex: none; position: relative; width: 40px; height: 24px; border-radius: var(--radius-m);
    background: var(--bg-sunken); border: 1px solid var(--border);
    transition: background .18s var(--ease), border-color .18s var(--ease);
  }
  .switch[aria-checked="true"] { background: var(--accent); border-color: transparent; }
  .switch:disabled { opacity: .5; }
  .switch:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .knob {
    position: absolute; top: 2px; left: 2px; width: 18px; height: 18px; border-radius: var(--radius-s);
    background: var(--fg-faint);
    transition: transform .18s var(--ease), background .18s var(--ease);
  }
  .switch[aria-checked="true"] .knob { transform: translateX(16px); background: var(--accent-fg); }
  @media (pointer: coarse) {
    .switch { width: 48px; height: 28px; }
    .knob { width: 22px; height: 22px; }
    .switch[aria-checked="true"] .knob { transform: translateX(20px); }
  }
</style>
