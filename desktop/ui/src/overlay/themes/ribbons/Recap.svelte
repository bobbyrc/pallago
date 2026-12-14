<script lang="ts">
  // Ribbons recap: a glass board of stat tiles that rise in one after another; lines with nothing to say are left out.
  import { fade } from "svelte/transition";
  import ItemSymbol from "../../ItemSymbol.svelte";
  import type { RecapProps } from "../../types";
  import "./ribbons.css";

  let { visible, checks, bestGift, longestStuck, topSender, sentOut, motion }: RecapProps = $props();
  const empty = $derived(!checks && !bestGift && !longestStuck && !topSender && !sentOut);
</script>

{#if visible}
  <section class="ribbons-glass board" class:ribbons-still={!motion} transition:fade={{ duration: motion ? 350 : 0 }}
    aria-labelledby="ribbons-recap-title">
    <h1 id="ribbons-recap-title">Session recap</h1>
    <div class="tiles">
      {#if checks}
        <div class="tile"><div class="n">+{checks.now - checks.start}</div><div class="l">checks · {checks.start} → {checks.now} of {checks.total}</div></div>
      {/if}
      {#if longestStuck}
        <div class="tile warm"><div class="n">{longestStuck}</div><div class="l">longest drought</div></div>
      {/if}
      {#if bestGift}
        <div class="tile wide gift">
          <span class="star"><ItemSymbol kind="progression" size={30} title /></span>
          <div class="grow">
            <div class="l">Best gift</div>
            <div class="n">{bestGift.item}</div>
          </div>
          <div class="l from">from {bestGift.from}</div>
        </div>
      {/if}
      {#if topSender}
        <div class="tile"><div class="n">{topSender.count}</div><div class="l">items from {topSender.name}, your MVP</div></div>
      {/if}
      {#if sentOut}
        <div class="tile warm"><div class="n">{sentOut}</div><div class="l">items you sent out</div></div>
      {/if}
      {#if empty}<p class="quiet">Nothing to report yet.</p>{/if}
    </div>
  </section>
{/if}

<style>
  .board { margin: 8px; padding: 22px 24px 24px; }
  h1 { margin: 0 0 14px; font-size: 13px; font-weight: 800; letter-spacing: 0.18em; text-transform: uppercase; color: #c4ccd8; }
  .tiles { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .tile {
    min-width: 0; border-radius: 12px; padding: 12px 14px; background: rgb(255 255 255 / 0.07);
    box-shadow: inset 0 0 0 1px rgb(255 255 255 / 0.06); animation: rise 0.5s cubic-bezier(0.2, 0.9, 0.3, 1.3) backwards;
  }
  .tile:nth-child(2) { animation-delay: 0.1s; }
  .tile:nth-child(3) { animation-delay: 0.2s; }
  .tile:nth-child(4) { animation-delay: 0.3s; }
  .tile:nth-child(5) { animation-delay: 0.4s; }
  .n {
    font-size: 30px; font-weight: 900; line-height: 1.05; color: #4fc3ff; font-variant-numeric: tabular-nums;
    overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
  }
  .warm .n { color: #ffa25c; }
  .l {
    font-size: 12.5px; color: #c4ccd8; margin-top: 4px; overflow-wrap: anywhere;
    display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden;
  }
  .wide { grid-column: span 2; display: flex; align-items: center; gap: 14px; }
  .gift { background: linear-gradient(100deg, rgb(255 181 46 / 0.16), rgb(255 255 255 / 0.05)); box-shadow: inset 0 0 0 1px rgb(255 181 46 / 0.35); }
  .gift .star { flex: none; display: grid; color: #ffc65c; animation: twinkle 2.6s ease-in-out infinite; }
  .gift .grow { flex: 1; min-width: 0; }
  .gift .l { margin: 0 0 2px; }
  .gift .n { font-size: 22px; color: #ffe3a3; white-space: normal; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow-wrap: anywhere; }
  .gift .from { flex: none; max-width: 40%; margin: 0; text-align: right; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .quiet { grid-column: span 2; margin: 0; color: #c4ccd8; font-size: 15px; }
  @keyframes rise { from { opacity: 0; transform: translateY(14px) scale(0.96); } }
  @keyframes twinkle { 50% { transform: rotate(18deg) scale(1.12); filter: drop-shadow(0 0 6px #ffb52e); } }
</style>
