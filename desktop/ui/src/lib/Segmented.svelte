<script lang="ts" generics="T extends string">
  // Cartridge-styled segmented control: a radio group, so arrow keys move between segments.
  // polish: one highlight slides to the selected segment instead of each segment repainting.
  let { options, label, selected, onSelect, name }:
    { options: T[]; label: (v: T) => string; selected: T; onSelect: (v: T) => void; name: string } = $props();

  let track = $state<HTMLElement>();
  let box = $state<{ left: number; width: number } | null>(null);
  let placed = $state(false);   // no slide into the first position

  function measure() {
    const on = track?.querySelector<HTMLElement>("label.on");
    box = on?.offsetWidth ? { left: on.offsetLeft, width: on.offsetWidth } : null;
  }

  $effect(() => {
    void selected; void options;
    measure();
    const t = requestAnimationFrame(() => (placed = true));
    return () => cancelAnimationFrame(t);
  });
  $effect(() => {
    if (!track || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(measure);
    ro.observe(track);
    return () => ro.disconnect();
  });
</script>

<div class="track" role="radiogroup" aria-label={name} bind:this={track}>
  {#if box}
    <span class="thumb" class:placed aria-hidden="true" style:width="{box.width}px" style:transform="translateX({box.left - 2}px)"></span>
  {/if}
  {#each options as option (option)}
    <label class:on={option === selected} class:measured={box !== null}>
      <input type="radio" class="sr-only" name={name} value={option} checked={option === selected}
        onchange={() => onSelect(option)} />
      {label(option)}
    </label>
  {/each}
</div>

<style>
  .track { position: relative; display: inline-flex; padding: 2px; border-radius: 8px; background: var(--track); align-self: flex-start; }
  .thumb {
    position: absolute; top: 2px; bottom: 2px; left: 2px; border-radius: 6px;
    background: var(--panel); box-shadow: 0 1px 1px var(--shadow), 0 2px 6px color-mix(in srgb, var(--accent) 18%, transparent);
  }
  .thumb.placed { transition: transform var(--dur-slow) var(--ease-spring), width var(--dur-slow) var(--ease-spring); }
  label {
    font-size: 12px; color: var(--muted-on-track); padding: 4px 12px; border-radius: 6px; cursor: pointer; position: relative;
    transition: color var(--dur-base) var(--ease-out);
  }
  label:hover:not(.on) { color: var(--text); }
  label.on { color: var(--text); }
  /* Until the highlight is measured (and in tests without layout), the selected segment draws its own. */
  label.on:not(.measured) { background: var(--panel); box-shadow: 0 1px 1px var(--shadow); }
  label:has(:focus-visible) { outline: 2px solid var(--focus); outline-offset: 1px; }
</style>
