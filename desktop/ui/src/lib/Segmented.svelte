<script lang="ts" generics="T extends string">
  // Cartridge-styled segmented control: a radio group, so arrow keys move between segments.
  let { options, label, selected, onSelect, name }:
    { options: T[]; label: (v: T) => string; selected: T; onSelect: (v: T) => void; name: string } = $props();
</script>

<div class="track" role="radiogroup" aria-label={name}>
  {#each options as option (option)}
    <label class:on={option === selected}>
      <input type="radio" class="sr-only" name={name} value={option} checked={option === selected}
        onchange={() => onSelect(option)} />
      {label(option)}
    </label>
  {/each}
</div>

<style>
  .track { display: inline-flex; padding: 2px; border-radius: 8px; background: var(--track); align-self: flex-start; }
  label { font-size: 12px; color: var(--muted-on-track); padding: 4px 12px; border-radius: 6px; cursor: pointer; position: relative; }
  label.on { color: var(--text); background: var(--panel); box-shadow: 0 1px 1px var(--shadow); }
  label:has(:focus-visible) { outline: 2px solid var(--focus); outline-offset: 1px; }
</style>
