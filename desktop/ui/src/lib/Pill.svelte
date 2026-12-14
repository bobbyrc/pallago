<script lang="ts">
  import { pop } from "./motion";

  let { text, style = "accent" }: { text: string; style?: "accent" | "muted" | "hint" | "onDark" } = $props();

  // polish: a small pop when the text (its number) changes, never on the first render.
  let el = $state<HTMLElement>();
  let last: string | undefined;
  $effect(() => {
    if (last !== undefined && last !== text) pop(el);
    last = text;
  });
</script>

<span class="pill {style}" bind:this={el}>{text}</span>

<style>
  .pill {
    flex: none; display: inline-block; white-space: nowrap;
    font-size: 11px; font-weight: 500; padding: 2px 9px; border-radius: 999px;
  }
  .accent { color: var(--pill-accent); background: color-mix(in srgb, var(--accent) 16%, transparent); }
  .muted { color: var(--muted-on-track); background: color-mix(in srgb, var(--muted) 16%, transparent); }
  .hint { color: var(--pill-hint); background: color-mix(in srgb, var(--hint) 16%, transparent); }
  .onDark { color: var(--sidebar-text); background: color-mix(in srgb, var(--sidebar-text) 16%, transparent); }
</style>
