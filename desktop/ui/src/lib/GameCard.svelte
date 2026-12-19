<script lang="ts">
  // library-frontend: one game in the Library grid. Arrow keys move between cards in Library.svelte.
  import type { Cover, Platform } from "./api";
  import CoverArt from "./CoverArt.svelte";
  import Pill from "./Pill.svelte";
  import type { Status } from "./platforms";

  let { name, title, platform, status, load, tabindex, onopen, onkey, el = $bindable() }: {
    name: string; title: string; platform: Platform; status: Status;
    load: (game: string) => Promise<Cover | null>;
    tabindex: number; onopen: () => void; onkey: (e: KeyboardEvent) => void;
    el?: HTMLButtonElement;
  } = $props();
</script>

<button class="game-card" bind:this={el} {tabindex} onclick={onopen} onkeydown={onkey}>
  <CoverArt {name} {title} {platform} {load} dim={status.kind === "off"} />
  <span class="name">{title}</span>
  <Pill text={status.text} style={status.kind === "ready" ? "accent" : "muted"} />
</button>

<style>
  .game-card {
    display: flex; flex-direction: column; gap: 6px; align-items: flex-start; padding: 6px; border: 0; border-radius: 10px;
    background: none; text-align: left; cursor: pointer; color: var(--text); min-width: 0; width: 100%; box-sizing: border-box;
    content-visibility: auto; contain-intrinsic-size: auto 240px;
    transition: background-color var(--dur-base) var(--ease-out);
  }
  .game-card:hover { background: color-mix(in srgb, var(--text) 5%, transparent); }
  .game-card :global(.cover) { transition: transform var(--dur-base) var(--ease-out); }
  .game-card:hover :global(.cover) { transform: translateY(-3px); }
  .game-card:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .name {
    font-size: 12.5px; font-weight: 600; line-height: 1.25; min-height: 2.5em; max-width: 100%;
    display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden;
  }
  @media (prefers-reduced-motion: reduce) { .game-card :global(.cover) { transition: none; } .game-card:hover :global(.cover) { transform: none; } }
</style>
