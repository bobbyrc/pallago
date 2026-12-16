<script lang="ts">
  // Simple recap: a fixed-width card at the bottom of its canvas; lines with nothing to say are left out.
  import { fade } from "svelte/transition";
  import type { RecapProps } from "../../types";

  let { visible, checks, bestGift, longestStuck, topSender, sentOut, motion }: RecapProps = $props();
  const empty = $derived(!checks && !bestGift && !longestStuck && !topSender && !sentOut);
</script>

{#if visible}
  <div class="wrap">
    <section class="recap" transition:fade={{ duration: motion ? 200 : 0 }} aria-labelledby="simple-recap-title">
      <h1 id="simple-recap-title">Session recap</h1>
      {#if empty}
        <p class="empty">Nothing to report yet.</p>
      {:else}
        <dl>
          {#if checks}<dt>Checks</dt><dd>{checks.start} → {checks.now} of {checks.total}</dd>{/if}
          {#if bestGift}<dt>Best gift</dt><dd>{bestGift.item} from {bestGift.from}</dd>{/if}
          {#if longestStuck}<dt>Longest stuck</dt><dd>{longestStuck}</dd>{/if}
          {#if topSender}<dt>Most items from</dt><dd>{topSender.name} ({topSender.count})</dd>{/if}
          {#if sentOut}<dt>Items sent out</dt><dd>{sentOut}</dd>{/if}
        </dl>
      {/if}
    </section>
  </div>
{/if}

<style>
  .wrap { height: 100%; display: flex; flex-direction: column; justify-content: flex-end; }
  .recap {
    box-sizing: border-box; width: 100%; padding: 12px 16px; border-radius: 10px; background: rgb(16 18 22 / 0.78);
    color: #eceef1; font-family: system-ui, sans-serif;
  }
  h1 { margin: 0 0 4px; font-size: 13px; line-height: 24px; font-weight: 600; color: #b9bec6; }
  dl { margin: 0; display: grid; grid-template-columns: 150px minmax(0, 1fr); grid-auto-rows: 26px; align-items: center; font-size: 15px; }
  dt { color: #b9bec6; }
  dd { margin: 0; font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .empty { margin: 0; font-size: 15px; line-height: 26px; color: #b9bec6; }
</style>
