<script lang="ts">
  // Plain multiworld map: players on a ring, items as dots travelling along the line between them.
  import ItemSymbol from "../../ItemSymbol.svelte";
  import type { MapProps } from "../../types";

  let { nodes, more, voyages, latest, motion }: MapProps = $props();

  const W = 640, H = 400, CX = 320, CY = 205, RX = 230, RY = 125;
  // The streamer first, at the bottom; the rest around the ring.
  const spots = $derived(new Map(nodes.map((n, i) => {
    const angle = Math.PI / 2 + (i * 2 * Math.PI) / Math.max(1, nodes.length);
    return [n.slot, { x: CX + RX * Math.cos(angle), y: CY + RY * Math.sin(angle) }];
  })));
  const colour = { progression: "#ffd666", useful: "#8fcbff", filler: "#c9d1dc", trap: "#ff8f84" };
</script>

<svg viewBox="0 0 {W} {H}" width={W} height={H} role="img" aria-label="Multiworld map">
  <rect x="0" y="0" width={W} height={H} rx="14" fill="rgb(12 14 18 / 0.8)" />
  {#if latest}
    <text x={CX} y="30" text-anchor="middle" class="latest">★ {latest.sender} → {latest.receiver} · {latest.item}</text>
  {/if}
  {#each voyages as v (v.id)}
    {@const a = spots.get(v.from)!}
    {@const b = spots.get(v.to)!}
    <line x1={a.x} y1={a.y} x2={b.x} y2={b.y} stroke={colour[v.kind]} stroke-width="2" stroke-dasharray="4 6" />
    {#if motion}
      <circle r="6" fill={colour[v.kind]}>
        <animateMotion dur="2.5s" fill="freeze" path="M{a.x},{a.y} L{b.x},{b.y}" />
      </circle>
    {:else}
      <circle cx={b.x} cy={b.y - 26} r="6" fill={colour[v.kind]} />
    {/if}
  {/each}
  {#each nodes as node (node.slot)}
    {@const p = spots.get(node.slot)!}
    <g class="node" class:own={node.own} class:pulse={node.pulse && motion}>
      <circle cx={p.x} cy={p.y} r={node.own ? 20 : 15} fill={node.own ? "#2d6cdf" : "#3a4350"}
        stroke={node.pulse ? "#ffd666" : node.finished ? "#5fd38d" : "#c9d1dc"} stroke-width={node.pulse ? 4 : 2} />
      {#if node.finished}<text x={p.x} y={p.y + 5} text-anchor="middle" class="done">✓</text>{/if}
      <text x={p.x} y={p.y + (node.own ? 38 : 33)} text-anchor="middle" class="name">
        {node.own ? `${node.name} · ${node.percent ?? 0}%` : node.name}
      </text>
      <text x={p.x} y={p.y + (node.own ? 53 : 48)} text-anchor="middle" class="game">
        {node.game}{node.finished ? " · done" : ""}{node.sent ? ` · sent ${node.sent}` : ""}
      </text>
    </g>
  {/each}
  {#if more > 0}
    <text x={W - 18} y={H - 16} text-anchor="end" class="more">+{more} more</text>
  {/if}
</svg>

<!-- Item kinds named for screen readers; the dots carry colour only. -->
<ul class="sr-only">
  {#each voyages as v (v.id)}<li><ItemSymbol kind={v.kind} title /> {v.item}</li>{/each}
</ul>

<style>
  svg { display: block; font-family: system-ui, sans-serif; }
  .latest { fill: #ffd666; font-size: 16px; font-weight: 700; }
  .name { fill: #f4f6f8; font-size: 14px; font-weight: 700; }
  .own .name { font-size: 16px; }
  .game { fill: #aab4c0; font-size: 11px; }
  .done { fill: #5fd38d; font-size: 15px; font-weight: 700; }
  .more { fill: #c9d1dc; font-size: 13px; }
  .pulse circle { animation: pulse 0.75s ease-in-out 2; transform-box: fill-box; transform-origin: center; }
  @keyframes pulse { 50% { transform: scale(1.25); } }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); }
</style>
