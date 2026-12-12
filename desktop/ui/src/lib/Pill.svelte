<script lang="ts">
  let { text, style = "accent" }: { text: string; style?: "accent" | "muted" | "hint" | "onDark" } = $props();
</script>

<span class="pill {style}">{text}</span>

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
