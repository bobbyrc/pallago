<script lang="ts">
  // Ribbons multiworld map: the streamer's ring gauge in the middle, the other players in orbit around
  // it, and items streaking between them as comets. Others show no percentage: Archipelago doesn't tell.
  import ItemSymbol from "../../ItemSymbol.svelte";
  import type { MapProps, Voyage } from "../../types";
  import { beginAll, BLUE, clip, GOLD, GREEN, KIND, ORANGE } from "./ribbon";
  import "./ribbons.css";

  let { nodes, more, voyages, latest, motion }: MapProps = $props();

  type Pt = { x: number; y: number };
  const W = 640, H = 400, CX = 320, CY = 208, RX = 250, RY = 118, HUB = 46;
  /** Seconds a comet flies; the voyage stays on the map a little longer (VOYAGE_MS). */
  const FLIGHT = 2.4;
  const ACCENTS = [BLUE, ORANGE, GREEN, GOLD, "#b07cff", "#ff5fa2"];

  const hub = $derived(nodes[0]?.own ? nodes[0] : null);
  const orbit = $derived(hub ? nodes.slice(1) : nodes);
  // Smaller planets and shorter labels as the orbit fills up.
  const r = $derived(orbit.length <= 4 ? 28 : orbit.length <= 8 ? 24 : orbit.length <= 12 ? 20 : Math.max(10, 20 - (orbit.length - 12) * 0.5));
  const crowded = $derived(orbit.length > 12);
  const spots = $derived.by(() => {
    const at = new Map<number, Pt>();
    if (hub) at.set(hub.slot, { x: CX, y: CY });
    const ring = around(orbit.length);
    orbit.forEach((n, i) => at.set(n.slot, ring[i]));
    return at;
  });

  /** `count` points evenly spaced along the orbit's length, from the top, so the flat sides don't crowd. */
  function around(count: number): Pt[] {
    const steps = 720;
    const pts = Array.from({ length: steps + 1 }, (_, i) => {
      const t = -Math.PI / 2 + (2 * Math.PI * i) / steps;
      return { x: CX + RX * Math.cos(t), y: CY + RY * Math.sin(t) };
    });
    const length = [0];
    for (let i = 1; i <= steps; i++) length.push(length[i - 1] + Math.hypot(pts[i].x - pts[i - 1].x, pts[i].y - pts[i - 1].y));
    let j = 0;
    return Array.from({ length: count }, (_, i) => {
      const want = (length[steps] * i) / count;
      while (length[j] < want) j++;
      return pts[j];
    });
  }

  /** A voyage's curved path, bowed to one side, and a point along it. */
  function flight(v: Voyage) {
    const a = spots.get(v.from), b = spots.get(v.to);
    if (!a || !b) return null;
    const c = {
      x: Math.min(W - 20, Math.max(20, (a.x + b.x) / 2 - (b.y - a.y) * 0.25)),
      y: Math.min(H - 20, Math.max(48, (a.y + b.y) / 2 + (b.x - a.x) * 0.25)),
    };
    const at = (t: number): Pt => ({
      x: (1 - t) ** 2 * a.x + 2 * (1 - t) * t * c.x + t * t * b.x,
      y: (1 - t) ** 2 * a.y + 2 * (1 - t) * t * c.y + t * t * b.y,
    });
    return { d: `M${a.x},${a.y} Q${c.x},${c.y} ${b.x},${b.y}`, at, b };
  }
  const flights = $derived(voyages.map((v) => ({ v, f: flight(v), k: KIND[v.kind] })).filter((x) => x.f !== null));
</script>

{#if nodes.length}
  <div class="ribbons-glass map" class:ribbons-still={!motion}>
    <svg viewBox="0 0 {W} {H}" width={W} height={H} role="img" aria-label="Multiworld map">
      <defs>
        <linearGradient id="rb-ribbon" x1="0" x2="1" y1="0" y2="1">
          <stop offset="0" stop-color={BLUE} /><stop offset=".5" stop-color={ORANGE} /><stop offset="1" stop-color={GREEN} />
        </linearGradient>
        <radialGradient id="rb-glow"><stop offset="0" stop-color="#fff" stop-opacity=".9" /><stop offset="1" stop-color="#fff" stop-opacity="0" /></radialGradient>
        <radialGradient id="rb-space" cx=".5" cy=".55" r=".6">
          <stop offset="0" stop-color="#1d2a44" stop-opacity=".9" /><stop offset="1" stop-color="#1d2a44" stop-opacity="0" />
        </radialGradient>
      </defs>

      <rect x="0" y="0" width={W} height={H} fill="url(#rb-space)" />
      {#if orbit.length}
        <ellipse class="orbit" cx={CX} cy={CY} rx={RX} ry={RY} fill="none" stroke="url(#rb-ribbon)" stroke-width="1.5" stroke-dasharray="2 9" opacity=".5" />
      {/if}
      {#if hub}
        {#each orbit as n (n.slot)}
          {@const p = spots.get(n.slot)!}
          <line x1={CX} y1={CY} x2={p.x} y2={p.y} stroke="#8fa3c4" stroke-opacity=".14" stroke-width="1.5" />
        {/each}
      {/if}

      {#each flights as { v, f, k } (v.id)}
        <path d={f!.d} class="trail" class:draw={motion} pathLength="1" fill="none" stroke={k.a} stroke-width={v.kind === "progression" ? 5 : 3}
          stroke-linecap="round" opacity={v.kind === "filler" ? 0.45 : 0.8} />
      {/each}

      {#each orbit as n, i (n.slot)}
        {@const p = spots.get(n.slot)!}
        {@const accent = n.finished ? GREEN : ACCENTS[i % ACCENTS.length]}
        <g class="planet" class:pulse={n.pulse}>
          <title>{n.name} · {n.game}{n.finished ? " · finished" : ""} · sent {n.sent}</title>
          {#if n.pulse && motion}<circle class="burst" cx={p.x} cy={p.y} r={r} fill="none" stroke={GOLD} stroke-width="3" />{/if}
          <circle cx={p.x} cy={p.y} r={r} fill="#101826" stroke={n.pulse ? GOLD : accent} stroke-width={n.finished ? 4 : 3} stroke-opacity={n.finished || n.pulse ? 1 : 0.85} />
          <text x={p.x} y={p.y + r * 0.34} text-anchor="middle" class="initial" font-size={r * 0.95} fill={accent}>
            {n.finished ? "✓" : (Array.from(n.name)[0] ?? "?").toUpperCase()}
          </text>
          {#if n.sent > 0 && !crowded}
            <g class="badge" transform="translate({p.x + r * 0.78},{p.y - r * 0.78})">
              <rect x="-6" y="-9" width={`${n.sent}`.length * 7.5 + 22} height="18" rx="9" fill="#101826" stroke={accent} stroke-width="1.5" />
              <text x="4" y="4" class="sent" fill="#fff">↗{n.sent}</text>
            </g>
          {/if}
          <!-- Past 20 in orbit no name fits; each planet still carries it as its title. -->
          {#if orbit.length <= 20}
            <text x={p.x} y={p.y + r + 15} text-anchor="middle" class="name" class:small={crowded}>{clip(n.name, crowded ? 8 : 14)}</text>
          {/if}
          {#if !crowded}
            <text x={p.x} y={p.y + r + 28} text-anchor="middle" class="game" class:done={n.finished}>
              {n.finished ? `${clip(n.game, 14)} · done` : clip(n.game, 20)}
            </text>
          {/if}
        </g>
      {/each}

      {#if hub}
        <g class="hub" class:pulse={hub.pulse}>
          <title>{hub.name} · {hub.game}{hub.percent !== null ? ` · ${hub.percent}%` : ""}</title>
          {#if hub.pulse && motion}
            <circle class="burst" cx={CX} cy={CY} r={HUB} fill="none" stroke={GOLD} stroke-width="4" />
            <circle class="burst late" cx={CX} cy={CY} r={HUB} fill="none" stroke={GOLD} stroke-width="3" />
          {/if}
          <circle cx={CX} cy={CY} r={HUB + 10} fill="url(#rb-glow)" opacity=".12" />
          <circle cx={CX} cy={CY} r={HUB} fill="#101826" stroke={hub.pulse ? GOLD : "#263247"} stroke-width="9" />
          {#if hub.percent !== null}
            <circle cx={CX} cy={CY} r={HUB} fill="none" stroke="url(#rb-ribbon)" stroke-width="9" stroke-linecap="round" pathLength="100"
              stroke-dasharray="{Math.max(hub.percent, 0.5)} 100" transform="rotate(-90 {CX} {CY})" />
          {/if}
          {#if hub.finished}<circle cx={CX} cy={CY} r={HUB + 8} fill="none" stroke={GREEN} stroke-width="2" />{/if}
          <text x={CX} y={CY + (hub.percent !== null ? -3 : 6)} text-anchor="middle" class="hub-name">{clip(hub.name, 9)}</text>
          {#if hub.percent !== null}
            <text x={CX} y={CY + 17} text-anchor="middle" class="hub-pct">{hub.finished ? "✓ " : ""}{hub.percent}%</text>
          {/if}
          <text x={CX} y={CY + HUB + 22} text-anchor="middle" class="game">
            {clip(hub.game, 24)}{hub.sent ? ` · ↗${hub.sent}` : ""}
          </text>
        </g>
      {/if}

      {#each flights as { v, f, k } (v.id)}
        {@const big = v.kind === "progression" ? 1.4 : v.kind === "filler" ? 0.7 : 1}
        {#if motion}
          <g class="comet" use:beginAll>
            {#each [[0.18, 2.5, 0.3], [0.09, 4, 0.55], [0, 7, 1]] as [lag, size, alpha], j (j)}
              <circle r={size * big} fill={j === 2 ? "#fff" : k.a} opacity={alpha} stroke={j === 2 ? k.a : "none"} stroke-width="3">
                <animateMotion begin="indefinite" dur="{FLIGHT}s" fill="freeze" path={f!.d} keyPoints="0;0;1" keyTimes="0;{lag + 0.001};1" calcMode="linear" />
              </circle>
            {/each}
            <circle class="arrive" cx={f!.b.x} cy={f!.b.y} r="14" fill="none" stroke={k.a} stroke-width="3" style:animation-delay="{FLIGHT}s" />
          </g>
        {:else}
          <!-- Motion off: the comet held mid-flight, its tail pointing back at the sender. -->
          {@const head = f!.at(0.6)}
          {#each [0.44, 0.52] as t, j (t)}
            {@const q = f!.at(t)}
            <circle cx={q.x} cy={q.y} r={(j + 2.5) * big} fill={k.a} opacity={0.3 + j * 0.25} />
          {/each}
          <circle cx={head.x} cy={head.y} r={7 * big} fill="#fff" stroke={k.a} stroke-width="3" />
        {/if}
      {/each}

      {#if latest}
        <text x={CX} y="30" text-anchor="middle" class="latest">
          {clip(latest.sender, 12)} → {clip(latest.receiver, 12)} · {clip(latest.item, 26)} ✦
        </text>
      {/if}
      {#if more > 0}
        <g transform="translate({W - 20},{H - 22})">
          <rect x="-86" y="-14" width="86" height="26" rx="13" fill="#101826" stroke="url(#rb-ribbon)" stroke-width="1.5" />
          <text x="-43" y="4" text-anchor="middle" class="more">+{more} more</text>
        </g>
      {/if}
    </svg>
  </div>

  <!-- Item kinds named for screen readers; the comets carry colour only. -->
  <ul class="sr-only">
    {#each voyages as v (v.id)}<li><ItemSymbol kind={v.kind} title /> {v.item}</li>{/each}
  </ul>
{/if}

<style>
  .map { width: 640px; height: 400px; overflow: hidden; border-radius: 22px; }
  svg { display: block; font-family: inherit; }
  .orbit { animation: orbit 30s linear infinite; }
  .initial { font-weight: 900; }
  .sent { font-size: 11px; font-weight: 800; }
  .name { fill: #fff; font-size: 13px; font-weight: 800; paint-order: stroke; stroke: #0a0e16; stroke-width: 3px; }
  .name.small { font-size: 10.5px; }
  .game { fill: #b9c2cf; font-size: 10.5px; font-weight: 600; paint-order: stroke; stroke: #0a0e16; stroke-width: 3px; }
  .game.done { fill: #7ce8a8; }
  .hub-name { fill: #fff; font-size: 17px; font-weight: 900; }
  .hub-pct { fill: #4fc3ff; font-size: 15px; font-weight: 800; }
  .hub .game { font-size: 12px; }
  .latest { fill: #ffc65c; font-size: 13px; font-weight: 800; letter-spacing: 1.5px; text-transform: uppercase; paint-order: stroke; stroke: #0a0e16; stroke-width: 4px; }
  .more { fill: #fff; font-size: 12px; font-weight: 800; }

  .trail.draw { stroke-dasharray: 1; stroke-dashoffset: 1; animation: draw 0.9s ease-out forwards; }
  .burst { transform-box: fill-box; transform-origin: center; animation: burst 1.2s ease-out forwards; opacity: 0; }
  .burst.late { animation-delay: 0.35s; }
  .arrive { transform-box: fill-box; transform-origin: center; opacity: 0; animation: burst 0.7s ease-out forwards; }

  @keyframes orbit { to { stroke-dashoffset: -220; } }
  @keyframes draw { to { stroke-dashoffset: 0; } }
  @keyframes burst { 0% { opacity: 1; transform: scale(1); } 100% { opacity: 0; transform: scale(1.9); } }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); }
</style>
