<script lang="ts">
  // library-frontend: a panel that slides in from the right over the Library, for one game or the ROM folders.
  import type { Snippet } from "svelte";
  import { fade, fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { BASE, FAST, ms } from "./motion";
  import Icon from "./Icon.svelte";

  let { label, onclose, children }: { label: string; onclose: () => void; children: Snippet } = $props();
  let box = $state<HTMLElement>();
  $effect(() => { box?.focus(); });

  const FOCUSABLE = 'button, [href], input, [tabindex]:not([tabindex="-1"])';
  /** Escape closes; Tab and Shift+Tab wrap inside the panel, so focus never lands behind it. */
  function key(e: KeyboardEvent) {
    if (e.key === "Escape") { e.preventDefault(); onclose(); return; }
    if (e.key !== "Tab" || !box) return;
    const items = [...box.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((el) => !(el as HTMLButtonElement).disabled);
    if (items.length === 0) return;
    const first = items[0];
    const last = items[items.length - 1];
    if (e.shiftKey && (document.activeElement === first || document.activeElement === box)) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
  }
</script>

<div class="backdrop" aria-hidden="true" onclick={onclose} transition:fade={{ duration: ms(FAST) }}></div>
<div class="drawer" role="dialog" aria-modal="true" aria-label={label} tabindex="-1" bind:this={box}
  transition:fly={{ x: 24, duration: ms(BASE), easing: cubicOut }} onkeydown={key}>
  <button class="plain close" aria-label="Close" onclick={onclose}><Icon name="xmarkCircle" size={18} /></button>
  {@render children()}
</div>

<style>
  .backdrop { position: absolute; inset: 0; background: color-mix(in srgb, #000 22%, transparent); z-index: 10; }
  .drawer {
    position: absolute; top: 0; right: 0; bottom: 0; width: 340px; z-index: 11; box-sizing: border-box;
    background: var(--panel); border-left: 1px solid var(--separator); box-shadow: var(--shadow-lift);
    padding: 20px; overflow-y: auto; display: flex; flex-direction: column; gap: 14px;
  }
  .close { position: absolute; top: 14px; right: 14px; color: var(--muted); }
  /* The panel scrolls as a whole: its children keep their height rather than squeezing into it. */
  .drawer > :global(*) { flex-shrink: 0; }
</style>
