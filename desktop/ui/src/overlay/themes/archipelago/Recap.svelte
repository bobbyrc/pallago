<script lang="ts">
  // Archipelago recap: a page from the captain's log, with a wax seal for the checks gained.
  import { backOut } from "svelte/easing";
  import ItemSymbol from "../../ItemSymbol.svelte";
  import type { RecapProps } from "../../types";

  let { visible, checks, bestGift, longestStuck, topSender, sentOut, motion }: RecapProps = $props();
  const empty = $derived(!checks && !bestGift && !longestStuck && !topSender && !sentOut);

  // The page unrolls from its top edge and settles at its tilt.
  function unroll(_node: Element) {
    return {
      duration: motion ? 650 : 0,
      easing: backOut,
      css: (t: number) => `transform: rotate(-1.2deg) translateY(${(1 - t) * -24}px) scaleY(${0.4 + 0.6 * t}); opacity: ${Math.min(1, t * 2)}`,
    };
  }
</script>

{#if visible}
  <section class="log" transition:unroll aria-labelledby="arch-recap-title">
    {#if checks}
      <svg class="seal" viewBox="0 0 72 72" aria-hidden="true">
        <path d="M36 3 l6 5 8-2 4 7 8 2 0 8 6 5-3 8 3 8-6 5 0 8-8 2-4 7-8-2-6 5-6-5-8 2-4-7-8-2 0-8-6-5 3-8-3-8 6-5 0-8 8-2 4-7 8 2z" fill="#b0301f" />
        <circle cx="36" cy="36" r="23" fill="none" stroke="#fff" stroke-opacity="0.55" stroke-width="2" stroke-dasharray="3 4" />
        <text x="36" y="43" text-anchor="middle" font-size={checks.now - checks.start > 99 ? 16 : 20} font-weight="900" fill="#fff">+{Math.max(0, checks.now - checks.start)}</text>
      </svg>
    {/if}
    <h1 id="arch-recap-title">Captain's log</h1>
    <div class="sub">Session recap</div>
    {#if empty}
      <p class="quiet">Calm seas so far. Nothing logged yet.</p>
    {:else}
      <dl>
        {#if checks}<div class="line"><dt>Checks</dt><dd>{checks.start} → {checks.now} of {checks.total}</dd></div>{/if}
        {#if bestGift}
          <div class="line"><dt>Best gift</dt>
            <dd><span class="star"><ItemSymbol kind="progression" size={16} /></span><span class="clip">{bestGift.item}</span><span class="note">from {bestGift.from}</span></dd></div>
        {/if}
        {#if longestStuck}<div class="line"><dt>Longest becalmed</dt><dd>{longestStuck}</dd></div>{/if}
        {#if topSender}
          <div class="line"><dt>Most generous island</dt>
            <dd><span class="clip">{topSender.name}</span><span class="note count">{topSender.count} {topSender.count === 1 ? "parcel" : "parcels"}</span></dd></div>
        {/if}
        {#if sentOut}<div class="line"><dt>You shipped out</dt><dd>{sentOut} {sentOut === 1 ? "item" : "items"}</dd></div>{/if}
      </dl>
    {/if}
  </section>
{/if}

<style>
  .log {
    position: relative; box-sizing: border-box; width: calc(100% - 24px); margin: 14px 12px; padding: 22px 26px 16px;
    border-radius: 10px; color: #2a1c08; transform: rotate(-1.2deg); transform-origin: top center;
    font-family: ui-rounded, "SF Pro Rounded", "Nunito", system-ui, sans-serif;
    background:
      radial-gradient(ellipse at 0% 0%, rgb(160 110 40 / 0.18), transparent 45%),
      radial-gradient(ellipse at 100% 100%, rgb(160 110 40 / 0.22), transparent 50%),
      linear-gradient(180deg, #fbf1d6, #efdcae);
    box-shadow: 0 0 0 1px #d6bd80, 0 12px 36px rgb(0 0 0 / 0.55);
  }
  .seal { position: absolute; right: 16px; top: 12px; width: 70px; height: 70px; filter: drop-shadow(0 2px 2px rgb(0 0 0 / 0.3)); }
  h1 { margin: 0; font-size: 28px; font-weight: 900; letter-spacing: -0.01em; color: #1d1405; }
  .sub { font-size: 12px; font-weight: 800; letter-spacing: 0.12em; text-transform: uppercase; color: #6e5118; margin-bottom: 10px; }
  dl { margin: 0; }
  .line {
    display: flex; justify-content: space-between; align-items: baseline; gap: 16px;
    padding: 8px 0; border-bottom: 1.5px dashed #c6ad6c; font-size: 15px;
  }
  .line:last-child { border-bottom: 0; }
  dt { flex: none; color: #5e4a22; }
  dd { margin: 0; min-width: 0; display: flex; align-items: baseline; gap: 6px; font-size: 17px; font-weight: 900; color: #1d1405; }
  .clip { flex: 0 1 auto; min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .note { flex: 0 1 auto; min-width: 0; max-width: 50%; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; font-size: 14px; font-weight: 700; color: #5e4a22; }
  .note.count { flex: none; max-width: none; }
  .star { flex: none; align-self: center; display: grid; color: #c98200; }
  .quiet { margin: 6px 0 4px; font-size: 16px; color: #5e4a22; font-style: italic; }
</style>
