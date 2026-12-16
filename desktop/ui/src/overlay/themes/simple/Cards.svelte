<script lang="ts">
  // Simple item cards: equal one-line cards, newest at the bottom; only whole cards, so at most nine.
  import { fade } from "svelte/transition";
  import ItemSymbol from "../../ItemSymbol.svelte";
  import type { Card, CardsProps } from "../../types";

  let { cards, motion }: CardsProps = $props();
  const FIT = 9; // 9 cards of 40 px with 6 px gaps fill the 420 px canvas
  // At nine cards a leaving card would fade above the newest nine and be cut by the canvas top, so it leaves at once.
  const shown = $derived(cards.slice(-FIT));
  const SIZE = { progression: 18, useful: 16, trap: 16, filler: 10 };
  const who = (c: Card) => c.role === "received" ? `from ${c.otherPlayer}` : c.role === "sent" ? `to ${c.otherPlayer}` : "found";
</script>

<ul class="cards">
  {#each shown as card (card.id)}
    <li class="card {card.kind}" in:fade={{ duration: motion ? 200 : 0 }} out:fade={{ duration: motion && cards.length < FIT ? 200 : 0 }}>
      <span class="symbol"><ItemSymbol kind={card.kind} size={SIZE[card.kind]} title /></span>
      <span class="item">{card.item}</span>
      <span class="who">{who(card)}</span>
      <span class="sr-only">{[card.otherGame, card.location].filter(Boolean).join(" · ")}</span>
    </li>
  {/each}
</ul>

<style>
  .cards { list-style: none; margin: 0; padding: 0; height: 100%; display: flex; flex-direction: column; justify-content: flex-end; gap: 6px; }
  .card {
    box-sizing: border-box; flex: none; height: 40px; width: 100%; display: flex; align-items: center; gap: 6px;
    padding: 0 14px 0 10px; border-radius: 10px; background: rgb(16 18 22 / 0.78); color: #eceef1;
    font: 16px/20px system-ui, sans-serif; white-space: nowrap; position: relative;
  }
  .symbol { flex: none; width: 22px; display: grid; place-items: center; margin-right: 4px; color: #b9bec6; }
  .item { min-width: 0; overflow: hidden; text-overflow: ellipsis; font-weight: 600; }
  .who { flex: none; color: #b9bec6; }
  .progression .symbol, .progression .item { color: #f0d48a; }
  .trap .symbol { color: #e9a097; }
  .filler .item { font-weight: 400; }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; }
</style>
