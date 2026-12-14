<script lang="ts">
  // Plain recap card: a titled list; lines with nothing to say are left out.
  import { fade } from "svelte/transition";
  import type { RecapProps } from "../../types";

  let { visible, checks, bestGift, longestStuck, topSender, sentOut, motion }: RecapProps = $props();
</script>

{#if visible}
  <section class="recap" transition:fade={{ duration: motion ? 300 : 0 }} aria-labelledby="recap-title">
    <h1 id="recap-title">Session recap</h1>
    <dl>
      {#if checks}<dt>Checks</dt><dd>{checks.start} → {checks.now} of {checks.total}</dd>{/if}
      {#if bestGift}<dt>Best gift</dt><dd>{bestGift.item} from {bestGift.from}</dd>{/if}
      {#if longestStuck}<dt>Longest stuck</dt><dd>{longestStuck}</dd>{/if}
      {#if topSender}<dt>Most items from</dt><dd>{topSender.name} ({topSender.count})</dd>{/if}
      {#if sentOut}<dt>Items sent out</dt><dd>{sentOut}</dd>{/if}
    </dl>
  </section>
{/if}

<style>
  .recap {
    padding: 18px 22px; border-radius: 12px; background: rgb(12 14 18 / 0.88); color: #f4f6f8;
    font-family: system-ui, sans-serif;
  }
  h1 { margin: 0 0 10px; font-size: 22px; }
  dl { margin: 0; display: grid; grid-template-columns: auto 1fr; gap: 8px 18px; font-size: 17px; }
  dt { color: #aab4c0; }
  dd { margin: 0; font-weight: 600; }
</style>
