<script lang="ts">
  // One item-kind symbol. Themes set its colour with CSS `color` and its size with `size`.
  import { SYMBOLS } from "./symbols";
  import type { ItemKind } from "./types";

  let { kind, size = 24, title = false }: { kind: ItemKind; size?: number; title?: boolean } = $props();
  const symbol = $derived(SYMBOLS[kind]);
  // Outlined shapes need a stroke; the star and dot are filled.
  const filled = $derived(kind === "progression" || kind === "filler");
</script>

<svg viewBox="0 0 24 24" width={size} height={size} role={title ? "img" : undefined} aria-hidden={title ? undefined : "true"}
  aria-label={title ? symbol.label : undefined}>
  <path d={symbol.path} fill={filled ? "currentColor" : "none"} stroke="currentColor" stroke-width={filled ? 0 : 1.8}
    stroke-linejoin="round" stroke-linecap="round" />
</svg>
