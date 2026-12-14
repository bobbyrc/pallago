<script lang="ts">
  import { EASE_OUT, SLOW, play } from "./motion";

  // 10 px bar with round ends. Hidden from assistive tech: the text beside it says the same thing.
  // polish: a green-to-cyan fill whose width eases; `flow` adds the moving gradient (headline bars only,
  // never rows of a list), and the fill shines once each time it grows.
  let { done, total, flow = false }: { done: number; total: number; flow?: boolean } = $props();

  const width = $derived(total > 0 ? (100 * done) / total : 0);
  let shine = $state<HTMLElement>();
  let last: number | undefined;
  $effect(() => {
    if (last !== undefined && width > last) {
      play(shine, [{ transform: "translateX(-100%)" }, { transform: "translateX(100%)" }], { duration: SLOW * 2, easing: EASE_OUT });
    }
    last = width;
  });
</script>

<div class="bar" aria-hidden="true">
  <div class="fill" class:flow style:width="{width}%"><span class="shine" bind:this={shine}></span></div>
</div>

<style>
  .bar { flex: 1; min-width: 40px; height: 10px; border-radius: 5px; background: var(--track); overflow: hidden; }
  .fill {
    position: relative; height: 100%; border-radius: 5px; overflow: hidden;
    background: linear-gradient(90deg, var(--green), var(--cyan));
    transition: width var(--dur-slow) var(--ease-out);
  }
  .fill.flow {
    background: linear-gradient(90deg, var(--green), var(--lime), var(--cyan), var(--blue), var(--green));
    background-size: 240px 100%;
    animation: flow 3s linear infinite;
  }
  .shine {
    position: absolute; inset: 0; transform: translateX(-100%);
    background: linear-gradient(100deg, transparent 30%, rgb(255 255 255 / 0.55) 50%, transparent 70%);
  }
  @keyframes flow { to { background-position: 240px 0; } }
</style>
