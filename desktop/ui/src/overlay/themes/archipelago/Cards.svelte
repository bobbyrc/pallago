<script lang="ts">
  // Archipelago item cards: stamped parcels that wash in from the right, newest at the bottom.
  // Progression is a gold "key item" parcel with a shine; a trap is a pirate's black parcel; filler is a small slip.
  import { cubicOut, backOut } from "svelte/easing";
  import ItemSymbol from "../../ItemSymbol.svelte";
  import type { Card, CardsProps } from "../../types";

  let { cards, motion }: CardsProps = $props();

  const label = (c: Card) =>
    c.role === "found" ? "Washed up on your shore"
    : c.role === "sent" ? `Shipped to ${c.otherPlayer}'s island`
    : c.kind === "trap" ? `Pirates from ${c.otherPlayer}'s island`
    : `Delivered from ${c.otherPlayer}'s island`;
  const where = (c: Card) => [c.otherGame, c.location].filter(Boolean).join(" · ");
  const postmark = { progression: ["Key", "item"], trap: ["Beware", "!"], useful: ["Handle", "w/ care"], filler: null };

  // Sails in from the right with a little roll, and floats back out the same way.
  function arrive(_node: Element, { incoming }: { incoming: boolean }) {
    return {
      duration: motion ? (incoming ? 520 : 320) : 0,
      easing: incoming ? backOut : cubicOut,
      css: (t: number, u: number) =>
        `transform: translateX(${u * 70}px) rotate(${u * 5}deg) scale(${0.92 + 0.08 * t}); opacity: ${Math.min(1, t * 1.6)}`,
    };
  }
</script>

<ul class="cards" class:motion>
  {#each cards as card (card.id)}
    <li class="parcel {card.kind}" in:arrive={{ incoming: true }} out:arrive={{ incoming: false }}>
      <span class="stamp"><ItemSymbol kind={card.kind} size={card.kind === "filler" ? 16 : 30} title /></span>
      {#if card.kind === "filler"}
        <div class="text">
          <span class="item">{card.item}</span>
          <span class="from">{card.role === "found" ? "on your shore" : card.role === "sent" ? `to ${card.otherPlayer}` : `from ${card.otherPlayer}`}</span>
        </div>
      {:else}
        <div class="text">
          <div class="from">{label(card)}</div>
          <div class="item">{card.item}</div>
          {#if where(card)}<div class="where">{where(card)}</div>{/if}
        </div>
        {#if postmark[card.kind]}
          {@const [a, b] = postmark[card.kind]!}
          <span class="postmark" aria-hidden="true">{a}<br />{b}</span>
        {/if}
      {/if}
    </li>
  {/each}
</ul>

<style>
  .cards {
    list-style: none; margin: 0; padding: 14px 16px; box-sizing: border-box; height: 100%;
    display: flex; flex-direction: column; justify-content: flex-end; align-items: flex-end; gap: 12px;
    font-family: ui-rounded, "SF Pro Rounded", "Nunito", system-ui, sans-serif;
  }
  .parcel {
    position: relative; box-sizing: border-box; width: 100%; display: flex; align-items: center; gap: 14px;
    padding: 13px 64px 13px 14px; border-radius: 16px; overflow: hidden; color: #1d1405;
    background: linear-gradient(180deg, #fff6df, #f1deb0);
    box-shadow: 0 0 0 2px #d9bf80, 0 8px 22px rgb(0 0 0 / 0.5);
  }
  .stamp {
    flex: none; display: grid; place-items: center; width: 54px; height: 54px; border-radius: 12px;
    background: #fff; color: #1b6f8c;
    box-shadow: inset 0 0 0 3px #e1c98c, 0 2px 0 rgb(0 0 0 / 0.12);
    /* Perforated stamp edge. */
    outline: 3px dotted #fff; outline-offset: -1px;
  }
  .text { min-width: 0; flex: 1; }
  .from {
    font-size: 11.5px; letter-spacing: 0.09em; text-transform: uppercase; font-weight: 800; color: #6e5118;
    white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
  }
  .item {
    font-size: 22px; font-weight: 900; line-height: 1.12; letter-spacing: -0.01em; color: #1d1405;
    display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; overflow-wrap: anywhere;
  }
  .where {
    font-size: 12.5px; color: #5e4a22; margin-top: 2px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
  }
  .postmark {
    position: absolute; right: 9px; top: 50%; margin-top: -24px; width: 46px; height: 46px; border-radius: 50%;
    display: grid; place-items: center; text-align: center; line-height: 1.05;
    font-size: 9px; font-weight: 900; letter-spacing: 0.08em; text-transform: uppercase;
    color: #b0301f; border: 2px solid #b0301f; box-shadow: inset 0 0 0 2px rgb(176 48 31 / 0.25);
    transform: rotate(14deg); opacity: 0.8;
  }

  /* Progression: the gold key-item parcel, glowing, with a shine running across. */
  .progression {
    background-image: linear-gradient(180deg, #fff3c4, #ffd766);
    box-shadow: 0 0 0 2px #ffb52e, 0 0 30px rgb(255 181 46 / 0.6), 0 8px 22px rgb(0 0 0 / 0.5);
  }
  .progression .stamp { color: #d98a00; box-shadow: inset 0 0 0 3px #ffb52e, 0 2px 0 rgb(0 0 0 / 0.12); }
  .progression .from { color: #6b4200; }
  .progression .where { color: #5c3d06; }
  .progression .item { font-size: 24px; }
  .motion .progression::before {
    content: ""; position: absolute; top: 0; bottom: 0; left: 0; width: 70px; pointer-events: none;
    background: linear-gradient(90deg, transparent, rgb(255 255 255 / 0.8), transparent);
    animation: shine 2.8s ease-in-out infinite;
  }
  .motion .progression .stamp { animation: bob 2.4s ease-in-out infinite; }

  /* Useful: a parchment parcel with a blue gem stamp. */
  .useful .stamp { color: #1477b8; }

  /* Trap: a pirate's black parcel, red trim, the stamp rocking. */
  .trap {
    color: #fbeee6;
    background-image: repeating-linear-gradient(90deg, #2b1d22 0 22px, #312126 22px 44px);
    box-shadow: 0 0 0 2px #e0483a, 0 0 22px rgb(224 72 58 / 0.45), 0 8px 22px rgb(0 0 0 / 0.5);
  }
  .trap .stamp { background: #1a1114; color: #ff7b6b; box-shadow: inset 0 0 0 3px #e0483a; outline-color: #1a1114; }
  .trap .from { color: #ffb3a8; }
  .trap .item { color: #fff; }
  .trap .where { color: #e9cfc7; }
  .trap .postmark { color: #ff8f84; border-color: #ff8f84; box-shadow: none; }
  .motion .trap .stamp { animation: rock 0.9s ease-in-out infinite; }

  /* Filler: a small slip, one line. */
  .filler {
    width: 72%; padding: 7px 14px 7px 9px; gap: 10px; border-radius: 12px;
    box-shadow: 0 0 0 1.5px #d9bf80, 0 6px 16px rgb(0 0 0 / 0.45);
  }
  .filler .stamp { width: 28px; height: 28px; border-radius: 8px; color: #7d6a43; outline: none; }
  .filler .text { display: flex; align-items: baseline; gap: 8px; white-space: nowrap; overflow: hidden; }
  .filler .item { display: block; flex: 0 1 auto; font-size: 15px; font-weight: 800; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .filler .from { flex: 0 1 auto; font-size: 11px; }

  @keyframes shine { 0% { transform: translateX(-120%) skewX(-20deg); } 60%, 100% { transform: translateX(620%) skewX(-20deg); } }
  @keyframes bob { 0%, 100% { transform: translateY(0); } 50% { transform: translateY(-3px) rotate(-3deg); } }
  @keyframes rock { 0%, 100% { transform: rotate(-6deg); } 50% { transform: rotate(6deg); } }
</style>
