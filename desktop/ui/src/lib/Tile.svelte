<script lang="ts">
  // The icon chip. polish: brand-coloured, from the nearest colour pair (`.pair-*`, or --c and --c2), else
  // the app's green; it tips and grows when a `.lift-card` around it is hovered. Optional content is the icon.
  import type { Snippet } from "svelte";

  let { size, radius = size * 0.3, children }: { size: number; radius?: number; children?: Snippet } = $props();
</script>

<span class="tile" aria-hidden="true" style:width="{size}px" style:height="{size}px" style:border-radius="{radius}px">
  {@render children?.()}
</span>

<style>
  .tile { display: grid; flex: none; place-items: center; color: #fff; }
</style>
