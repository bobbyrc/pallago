<script lang="ts">
  // Ribbons item cards: glass panels with a swoosh in the item kind's colours, newest at the bottom.
  // Key items glow and shine, traps shake, filler is a slim pill.
  import { backOut } from "svelte/easing";
  import { fly } from "svelte/transition";
  import ItemSymbol from "../../ItemSymbol.svelte";
  import type { Card, CardsProps } from "../../types";
  import { KIND } from "./ribbon";
  import "./ribbons.css";

  let { cards, motion }: CardsProps = $props();

  const whose = (c: Card) => c.role === "received" ? `from ${c.otherPlayer}` : c.role === "sent" ? `to ${c.otherPlayer}` : "in your world";
  // Received: found in the sender's game. Sent: found in the streamer's game, going to the other's.
  const meta = (c: Card) =>
    (c.role === "received" ? [c.otherGame, c.location] : c.role === "sent" ? [c.location, c.otherGame && `for ${c.otherGame}`] : [c.location])
      .filter(Boolean).join(" · ");
  // Four at once: one-line item names, so four fit. More: tighter cards, so the newest stay in view.
  const tight = $derived(cards.length >= 4);
  const dense = $derived(cards.length > 4);
</script>

<ul class="cards" class:tight class:dense class:ribbons-still={!motion}>
  {#each cards as card (card.id)}
    {@const k = KIND[card.kind]}
    <li class="ribbons-glass card {card.kind}" style:--a={k.a} style:--b={k.b}
      in:fly={{ x: 80, duration: motion ? 450 : 0, easing: backOut }} out:fly={{ x: 80, duration: motion ? 280 : 0 }}>
      {#if card.kind === "filler"}
        <span class="dot"><ItemSymbol kind="filler" size={12} title /></span>
        <span class="item">{card.item}</span>
        <span class="whose">{whose(card)}</span>
      {:else}
        <svg class="swoosh" viewBox="0 0 150 150" aria-hidden="true">
          <path d="M10 120 C 40 20, 120 20, 140 60 C 110 40, 60 60, 40 140z" fill="var(--a)" />
          <path d="M0 100 C 30 30, 100 10, 130 40 C 100 30, 50 50, 25 125z" fill="var(--b)" opacity=".85" />
        </svg>
        <span class="glyph"><ItemSymbol kind={card.kind} size={34} title /></span>
        <div class="body">
          <div class="kicker">{k.label} · {whose(card)}</div>
          <div class="item">{card.item}</div>
          {#if meta(card)}<div class="meta">{meta(card)}</div>{/if}
        </div>
        <span class="shine" aria-hidden="true"></span>
      {/if}
    </li>
  {/each}
</ul>

<style>
  .cards {
    list-style: none; margin: 0; padding: 6px 8px 6px 14px; box-sizing: border-box; height: 100%;
    display: flex; flex-direction: column; justify-content: flex-end; align-items: flex-end; gap: 12px; overflow: hidden;
  }
  .card { flex: none; width: 100%; display: flex; align-items: center; overflow: hidden; }
  .card:not(.filler) { min-height: 86px; padding: 12px 18px 12px 92px; }

  .swoosh { position: absolute; left: -26px; top: -30px; width: 104px; height: 104px; opacity: 0.9; }
  .glyph {
    position: absolute; left: 18px; top: 50%; width: 58px; height: 58px; margin-top: -29px; border-radius: 50%;
    display: grid; place-items: center; color: #fff; background: rgb(10 14 22 / 0.9);
    box-shadow: 0 0 0 3px var(--a), 0 6px 16px rgb(0 0 0 / 0.5);
    animation: bob 2.4s ease-in-out infinite;
  }
  .body { position: relative; min-width: 0; flex: 1; }
  .kicker {
    font-size: 11.5px; font-weight: 800; letter-spacing: 0.14em; text-transform: uppercase;
    white-space: nowrap; overflow: hidden; text-overflow: ellipsis; color: var(--a);
  }
  .item {
    font-size: 24px; font-weight: 900; line-height: 1.1; color: #fff; margin-top: 2px;
    display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; overflow-wrap: anywhere;
  }
  .meta { font-size: 12.5px; color: #b9c2cf; margin-top: 3px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }

  /* A streak of light across the card as it lands; key items keep shining. */
  .shine {
    position: absolute; top: 0; bottom: 0; left: 0; width: 70px; pointer-events: none;
    background: linear-gradient(90deg, transparent, rgb(255 255 255 / 0.28), transparent);
    transform: translateX(-120%) skewX(-20deg); animation: shine 1.1s ease-out 0.25s 1;
  }
  .progression { box-shadow: 0 0 0 1px rgb(255 181 46 / 0.6), 0 0 34px rgb(255 181 46 / 0.5), 0 10px 30px rgb(0 0 0 / 0.45); }
  .progression .item { color: #ffe3a3; }
  .progression .shine { animation: shine 2.8s ease-in-out 0.25s infinite; }
  .trap { box-shadow: 0 0 0 1px rgb(255 77 109 / 0.7), 0 0 30px rgb(255 77 109 / 0.45), 0 10px 30px rgb(0 0 0 / 0.45); animation: shake 0.55s ease-in-out 0.45s 1; }
  .trap .item { color: #ffb3c0; }
  .trap .glyph { animation: alarm 1s ease-in-out infinite; }

  .filler { width: auto; max-width: 100%; gap: 8px; padding: 7px 16px; border-radius: 999px; font-size: 14px; }
  .filler .dot { flex: none; display: grid; color: #d5dbe3; }
  .filler .item { flex: 0 1 auto; min-width: 0; font-size: 15px; font-weight: 700; margin: 0; -webkit-line-clamp: 1; line-clamp: 1; }
  .filler .whose { flex: none; max-width: 170px; color: #b9c2cf; font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }

  .tight .item { -webkit-line-clamp: 1; line-clamp: 1; }
  /* Past four the oldest slide off the top: fade them out rather than cut them. */
  .dense { gap: 8px; -webkit-mask-image: linear-gradient(transparent, #000 48px); mask-image: linear-gradient(transparent, #000 48px); }
  .dense .card:not(.filler) { min-height: 0; padding-top: 8px; padding-bottom: 8px; }
  .dense .item { font-size: 19px; -webkit-line-clamp: 1; line-clamp: 1; }
  .dense .meta { display: none; }
  .dense .glyph { width: 46px; height: 46px; margin-top: -23px; left: 24px; }

  @keyframes bob { 50% { transform: translateY(-3px); } }
  @keyframes shine { 0% { transform: translateX(-120%) skewX(-20deg); } 45%, 100% { transform: translateX(700%) skewX(-20deg); } }
  @keyframes shake { 20%, 60% { transform: translateX(-6px); } 40%, 80% { transform: translateX(6px); } }
  @keyframes alarm { 50% { box-shadow: 0 0 0 3px var(--a), 0 0 22px var(--a), 0 6px 16px rgb(0 0 0 / 0.5); } }
</style>
