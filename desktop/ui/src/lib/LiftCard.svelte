<script lang="ts">
  // polish: the mockup's card, for a destination or any big choice: a wash of its colour pair, a lift and a
  // coloured shadow on hover, a tilt toward the pointer, a squeeze on press, and its icon chip tips and grows.
  // `pair` is a `.pair-*` class from app.css. Equal sizes come from the grid it sits in.
  import Icon from "./Icon.svelte";
  import Tile from "./Tile.svelte";
  import { tilt } from "./motion";

  let { title, detail, icon, pair, onclick }:
    { title: string; detail: string; icon: string; pair: string; onclick: () => void } = $props();
</script>

<button class="lift-card {pair}" use:tilt {onclick}>
  <Tile size={44} radius={13}><Icon name={icon} size={20} /></Tile>
  <span class="title">{title}</span>
  <span class="detail">{detail}</span>
</button>

<style>
  .lift-card {
    --lift: 0px;
    display: flex; flex-direction: column; align-items: flex-start; gap: 4px; min-width: 0;
    padding: 14px 14px 16px; text-align: left; cursor: pointer; color: var(--text);
    border-radius: 14px; border: 1px solid color-mix(in srgb, var(--c) 28%, var(--separator));
    background: linear-gradient(135deg, color-mix(in srgb, var(--c) 16%, var(--panel)), var(--panel) 62%);
    box-shadow: var(--shadow-rest);
    transform: perspective(600px) rotateX(var(--tilt-x, 0deg)) rotateY(var(--tilt-y, 0deg)) translateY(var(--lift));
    transition: transform var(--dur-base) var(--ease-out), box-shadow var(--dur-base) var(--ease-out),
      border-color var(--dur-base) var(--ease-out);
  }
  .lift-card :global(.tile) { margin-bottom: 8px; }
  .lift-card:hover {
    --lift: -4px;
    border-color: var(--c);
    box-shadow: 0 14px 34px color-mix(in srgb, var(--c) 38%, transparent), var(--shadow-rest);
  }
  .lift-card:hover :global(.tile) { transform: rotate(-10deg) scale(1.16); }
  .lift-card:active { transform: perspective(600px) rotateX(var(--tilt-x, 0deg)) rotateY(var(--tilt-y, 0deg)) scale(0.97); transition-duration: var(--dur-fast); }
  .title { font-size: 13.5px; font-weight: 600; white-space: nowrap; }
  .detail { font-size: 11.5px; line-height: 1.35; color: var(--muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 100%; }
  @media (prefers-reduced-motion: reduce) {   /* hover still recolours, but nothing moves */
    .lift-card:hover { --lift: 0px; }
    .lift-card:hover :global(.tile), .lift-card:active { transform: none; }
  }
</style>
