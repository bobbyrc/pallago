<script lang="ts">
  // Plain item cards: a stack of dark panels, newest at the bottom.
  import { fly } from "svelte/transition";
  import ItemSymbol from "../../ItemSymbol.svelte";
  import type { Card, CardsProps } from "../../types";

  let { cards, motion }: CardsProps = $props();
  const lead = { received: "From", sent: "To", found: "You found" };
  const who = (c: Card) => c.role === "found" ? lead.found : [`${lead[c.role]} ${c.otherPlayer}`, c.otherGame].filter(Boolean).join(" · ");
</script>

<ul class="cards">
  {#each cards as card (card.id)}
    <li class="card {card.kind}" transition:fly={{ y: 24, duration: motion ? 250 : 0 }}>
      <span class="symbol"><ItemSymbol kind={card.kind} size={card.kind === "filler" ? 18 : 28} title /></span>
      <div>
        <div class="who">{who(card)}</div>
        <div class="item">{card.item}</div>
        <div class="where">{card.location}</div>
      </div>
    </li>
  {/each}
</ul>

<style>
  .cards { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; justify-content: flex-end; gap: 10px; height: 100%; }
  .card {
    display: flex; gap: 12px; align-items: center; padding: 12px 16px; border-radius: 10px;
    background: rgb(12 14 18 / 0.86); color: #f4f6f8; font-family: system-ui, sans-serif;
    border-left: 5px solid #8a96a6;
  }
  .symbol { flex: none; display: grid; place-items: center; width: 32px; color: #c9d1dc; }
  .who { font-size: 13px; color: #c9d1dc; }
  .item { font-size: 22px; font-weight: 700; line-height: 1.2; }
  .where { font-size: 13px; color: #aab4c0; }
  .progression { border-left-color: #ffc53d; }
  .progression .symbol, .progression .item { color: #ffd666; }
  .useful { border-left-color: #5cb8ff; }
  .useful .symbol { color: #8fcbff; }
  .trap { border-left-color: #ff6b5c; }
  .trap .symbol, .trap .item { color: #ff8f84; }
  .filler { padding: 6px 16px; }
  .filler .item { font-size: 16px; font-weight: 600; }
</style>
