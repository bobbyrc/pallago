<script lang="ts">
  // Simple multiworld map: small dots on a ring, items as thin lines that fade in and out; no travelling dots.
  import { fade } from "svelte/transition";
  import ItemSymbol from "../../ItemSymbol.svelte";
  import type { MapProps } from "../../types";

  let { nodes, more, voyages, latest, motion }: MapProps = $props();

  const W = 640, H = 400, CX = 320, CY = 205, RX = 220, RY = 125;
  // Label width by crowding: neighbours on the ring stay clear of each other up to 20 players; past that only the streamer is named.
  const crowded = $derived(nodes.length > 12);
  const LABEL = $derived(nodes.length <= 6 ? 200 : crowded ? 56 : 96);
  const SYMBOL_COLOUR = { progression: "#f0d48a", trap: "#e9a097", useful: "#eceef1", filler: "#eceef1" };
  // The streamer first, at the bottom; the rest around the ring.
  const spots = $derived(new Map(nodes.map((n, i) => {
    const angle = Math.PI / 2 + (i * 2 * Math.PI) / Math.max(1, nodes.length);
    return [n.slot, { x: CX + RX * Math.cos(angle), y: CY + RY * Math.sin(angle) }];
  })));
  const clampX = (x: number, w: number) => Math.min(W - 4 - w / 2, Math.max(4 + w / 2, x));
</script>

{#if nodes.length}
  <div class="map">
    <svg viewBox="0 0 {W} {H}" width={W} height={H} aria-hidden="true">
      <rect width={W} height={H} rx="14" fill="rgb(16 18 22 / 0.78)" />
      {#each voyages as v (v.id)}
        {@const a = spots.get(v.from)!}
        {@const b = spots.get(v.to)!}
        {@const p = { x: a.x + (b.x - a.x) * 0.6, y: a.y + (b.y - a.y) * 0.6 }}
        <g class="voyage {v.kind}" transition:fade={{ duration: motion ? 200 : 0 }}>
          <line x1={a.x} y1={a.y} x2={b.x} y2={b.y} stroke={v.kind === "progression" ? "#f0d48a" : "rgb(236 238 241 / 0.45)"} stroke-width="1.5" />
          <circle cx={p.x} cy={p.y} r="10" fill="rgb(24 26 31)" />
          <g transform="translate({p.x - 7} {p.y - 7})" style:color={SYMBOL_COLOUR[v.kind]}>
            <ItemSymbol kind={v.kind} size={14} />
          </g>
        </g>
      {/each}
      {#each nodes as node (node.slot)}
        {@const p = spots.get(node.slot)!}
        <g class="node" class:own={node.own} class:pulse={node.pulse}>
          <circle cx={p.x} cy={p.y} r={node.own ? 7 : 5} fill={node.own ? "#eceef1" : "#b9bec6"}
            fill-opacity={node.finished ? 0.5 : 1} stroke={node.pulse ? "#f0d48a" : "none"} stroke-width="2" />
        </g>
      {/each}
    </svg>

    <!-- Crowded, the streamer's two-line label sits lower to clear its neighbours' one-line labels. -->
    {#each nodes as node (node.slot)}
      {@const p = spots.get(node.slot)!}
      {#if nodes.length <= 20 || node.own}
        <div class="label" style:left="{clampX(p.x, node.own && crowded ? 96 : LABEL)}px" style:top="{p.y + (node.own ? (crowded ? 18 : 10) : 8)}px" style:width="{node.own && crowded ? 96 : LABEL}px">
          <div class="name">{#if node.finished}<span class="done">✓</span> {/if}<span>{node.name}</span></div>
          {#if !crowded || node.own}
            <div class="game">{[node.game, node.own && node.percent !== null ? `${node.percent}%` : null, node.finished ? "done" : null, node.sent ? `sent ${node.sent}` : null].filter(Boolean).join(" · ")}</div>
          {/if}
        </div>
      {/if}
    {/each}

    {#if latest}<div class="latest">{`★ ${latest.sender} → ${latest.receiver} · ${latest.item}`}</div>{/if}
    {#if more > 0}<div class="more">{`+${more} more`}</div>{/if}
  </div>

  <!-- The map is hidden from screen readers; this names each item on its way and its kind. -->
  <ul class="sr-only">
    {#each voyages as v (v.id)}<li><ItemSymbol kind={v.kind} title /> {v.item}</li>{/each}
  </ul>
{/if}

<style>
  .map { position: relative; width: 640px; height: 400px; font-family: system-ui, sans-serif; }
  svg { display: block; }
  .label { position: absolute; transform: translateX(-50%); text-align: center; }
  .name { font-size: 14px; font-weight: 600; color: #eceef1; }
  .game { font-size: 12px; color: #b9bec6; }
  .name, .game {
    white-space: nowrap; overflow: hidden; text-overflow: ellipsis; line-height: 16px;
    text-shadow: 0 0 2px rgb(16 18 22), 0 0 2px rgb(16 18 22), 0 0 4px rgb(16 18 22);
  }
  .done { color: #b9bec6; margin-right: 4px; }
  .latest {
    position: absolute; left: 20px; right: 20px; top: 14px; text-align: center; color: #f0d48a; font-size: 14px;
    font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
  }
  .more { position: absolute; right: 14px; bottom: 10px; color: #b9bec6; font-size: 13px; }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; }
</style>
