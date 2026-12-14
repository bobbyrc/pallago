<script lang="ts">
  // Archipelago map: each player's world is an island in a shared sea; items sail between them as boats
  // (gold sails for progression, a black pirate ship for a trap). The streamer's island carries a flag and a
  // progress ring; a finished island has its lighthouse lit. Labels are HTML so long names truncate cleanly.
  import ItemSymbol from "../../ItemSymbol.svelte";
  import type { ItemKind, MapProps } from "../../types";

  let { nodes, more, voyages, latest, motion }: MapProps = $props();

  const W = 640, H = 400, SAIL_MS = 2600;
  type Point = { x: number; y: number };

  // Islands shrink and spread as the fleet grows, so twelve still fit with their labels.
  const many = $derived(nodes.length > 7);
  // Past five islands a ring can't keep every label clear of its neighbours.
  const gridded = $derived(nodes.length > 5);
  const size = $derived(nodes.length <= 4 ? 1 : nodes.length <= 7 ? 0.8 : 0.62);
  const rows = $derived(nodes.length <= 8 ? 2 : 3);
  const cols = $derived(Math.ceil(nodes.length / rows));
  // On the ring the streamer's label may be wider; in the grid every label fits its cell, with a gap.
  const labelWidth = $derived(gridded ? W / cols - 16 : nodes.length <= 2 ? 200 : 170);
  const ownExtra = $derived(gridded ? 0 : 40);
  const spots = $derived.by(() => {
    if (nodes.length === 1) return new Map([[nodes[0].slot, { x: W / 2, y: 196 }]]);
    if (gridded) return grid();
    const [cx, cy, rx, ry] = [320, 208, 226, 116];
    // The streamer on the left; the others round the ring, evenly spaced by distance (not angle), so the
    // flat ends of the ellipse don't crowd.
    const ring = Array.from({ length: 721 }, (_, k) => {
      const angle = Math.PI + (k * 2 * Math.PI) / 720;
      return { x: cx + rx * Math.cos(angle), y: cy + ry * Math.sin(angle) };
    });
    const along = ring.map(() => 0);
    for (let k = 1; k < ring.length; k++) along[k] = along[k - 1] + Math.hypot(ring[k].x - ring[k - 1].x, ring[k].y - ring[k - 1].y);
    const total = along[along.length - 1];
    return new Map(nodes.map((n, i) => {
      const k = along.findIndex((d) => d >= (i * total) / nodes.length);
      return [n.slot, ring[k]];
    }));
  });

  /** Each island and its label get a cell of a staggered grid below the banner: two rows up to eight
   *  islands, three past that. */
  function grid() {
    const top = 40, cellW = W / cols, cellH = (H - top) / rows;
    return new Map(nodes.map((n, i) => {
      const row = Math.floor(i / cols), col = i % cols;
      // A short last row is centred.
      const inRow = Math.min(cols, nodes.length - row * cols);
      const x = cellW * (col + 0.5 + (cols - inRow) / 2) + (row % 2 ? 14 : -14);
      const y = top + cellH * row + cellH * 0.37 + (col % 2 ? 8 : 0);
      return [n.slot, { x, y }];
    }));
  }
  const scaleOf = (own: boolean) => (own ? Math.min(1.2, size * (many ? 1.15 : 1.3)) : size);

  /** A route bowed toward the middle of the sea: start, control point, end. */
  function route(a: Point, b: Point) {
    const mx = (a.x + b.x) / 2, my = (a.y + b.y) / 2;
    const dx = b.x - a.x, dy = b.y - a.y, len = Math.hypot(dx, dy) || 1;
    let nx = -dy / len, ny = dx / len;
    if (nx * (W / 2 - mx) + ny * (H / 2 - my) < 0) { nx = -nx; ny = -ny; }
    return { a, c: { x: mx + nx * len * 0.22, y: my + ny * len * 0.22 }, b };
  }
  type Route = ReturnType<typeof route>;
  const at = ({ a, c, b }: Route, t: number): Point => ({
    x: (1 - t) ** 2 * a.x + 2 * (1 - t) * t * c.x + t ** 2 * b.x,
    y: (1 - t) ** 2 * a.y + 2 * (1 - t) * t * c.y + t ** 2 * b.y,
  });
  const pathOf = ({ a, c, b }: Route) => `M${a.x} ${a.y} Q${c.x} ${c.y} ${b.x} ${b.y}`;
  // Boats leave from the shore and tie up at the far shore, not the island's middle.
  const FROM = 0.14, TO = 0.84;

  /** Moves a boat along its route from mount, easing in and out. */
  function sail(node: SVGGElement, r: Route) {
    const start = performance.now();
    let frame = 0;
    const step = (now: number) => {
      const t = Math.min(1, (now - start) / SAIL_MS);
      const e = t < 0.5 ? 2 * t * t : 1 - (-2 * t + 2) ** 2 / 2;
      const p = at(r, FROM + (TO - FROM) * e);
      node.setAttribute("transform", `translate(${p.x} ${p.y})`);
      if (t < 1) frame = requestAnimationFrame(step);
    };
    step(start);
    return { destroy: () => cancelAnimationFrame(frame) };
  }

  const wake: Record<ItemKind, string> = { progression: "#ffd766", useful: "#bfefff", filler: "#bfefff", trap: "#ff8f84" };
  const sail_: Record<ItemKind, string> = { progression: "#ffd766", useful: "#fffaf0", filler: "#e6eef2", trap: "#1a1114" };
  const boatScale: Record<ItemKind, number> = { progression: 1.35, useful: 1.1, filler: 0.8, trap: 1.15 };
</script>

<div class="map" class:motion class:many>
  <svg viewBox="0 0 {W} {H}" width={W} height={H} role="img" aria-label="Multiworld map">
    <defs>
      <radialGradient id="arch-sea" cx="50%" cy="42%" r="78%">
        <stop offset="0" stop-color="#1387a8" /><stop offset="0.65" stop-color="#0b5a73" /><stop offset="1" stop-color="#06303f" />
      </radialGradient>
      <radialGradient id="arch-glow"><stop offset="0" stop-color="#ffd766" stop-opacity="0.9" /><stop offset="1" stop-color="#ffd766" stop-opacity="0" /></radialGradient>
      <radialGradient id="arch-red"><stop offset="0" stop-color="#ff6b5c" stop-opacity="0.8" /><stop offset="1" stop-color="#ff6b5c" stop-opacity="0" /></radialGradient>
      <clipPath id="arch-frame"><rect width={W} height={H} rx="18" /></clipPath>
    </defs>
    <g clip-path="url(#arch-frame)">
      <rect width={W} height={H} fill="url(#arch-sea)" />
      <g class="waves" stroke="#fff" stroke-opacity="0.12" fill="none" stroke-width="2" stroke-linecap="round">
        <path d="M30 70 q 20 -10 40 0 t 40 0 t 40 0" /><path d="M330 168 q 20 -10 40 0 t 40 0" />
        <path d="M70 352 q 20 -10 40 0 t 40 0 t 40 0" /><path d="M470 52 q 20 -10 40 0 t 40 0" />
        <path d="M500 330 q 20 -10 40 0 t 40 0" /><path d="M200 230 q 20 -10 40 0" /><path d="M560 200 q 20 -10 40 0" />
      </g>
      <!-- A compass rose in the corner, where the ring leaves room for it. -->
      {#if !gridded}
        <g transform="translate(36 364)" opacity="0.35" fill="#dff6ff">
          <path d="M0 -20 L4 0 L0 20 L-4 0z" /><path d="M-20 0 L0 -4 L20 0 L0 4z" opacity="0.7" />
          <circle r="12" fill="none" stroke="#dff6ff" stroke-width="1.2" />
        </g>
      {/if}
      <rect width={W} height={H} rx="18" fill="none" stroke="#fff" stroke-opacity="0.1" stroke-width="4" />

      {#each voyages as v (v.id)}
        {@const r = route(spots.get(v.from)!, spots.get(v.to)!)}
        <path class="wake" d={pathOf(r)} fill="none" stroke={wake[v.kind]} stroke-width={v.kind === "progression" ? 3.5 : 2.2}
          stroke-opacity={v.kind === "filler" ? 0.5 : 0.85} stroke-dasharray="3 9" stroke-linecap="round" />
      {/each}

      {#each nodes as node (node.slot)}
        {@const p = spots.get(node.slot)!}
        {@const s = scaleOf(node.own)}
        <g class="island" data-x={p.x} data-y={p.y} data-scale={s} data-own={node.own} transform="translate({p.x} {p.y}) scale({s})">
          {#if node.pulse}
            <circle class="ripple" r="46" fill="none" stroke="#ffd766" stroke-width="4" />
            <circle class="ripple late" r="46" fill="none" stroke="#ffd766" stroke-width="3" />
          {/if}
          {#if node.finished}<circle class="halo" r="44" fill="url(#arch-glow)" />{/if}
          <ellipse rx="52" ry="30" fill="#2aa6c4" opacity="0.45" />
          <path d="M-44 2 q 4 -24 40 -26 q 44 -2 48 24 q -3 22 -46 22 q -40 0 -42 -20z" fill="#f1dca0" />
          <path d="M-32 -2 q 6 -17 30 -18 q 32 -1 34 17 q -4 13 -32 13 q -28 0 -32 -12z" fill={node.own ? "#3fb568" : "#4fae6a"} />
          <path d="M-20 -8 q 8 -10 20 -10 q 15 0 20 10 q -6 6 -20 6 q -14 0 -20 -6z" fill="#2c9453" />
          {#if node.own}
            <circle r="58" fill="none" stroke="#fff" stroke-opacity="0.18" stroke-width="6" />
            {#if node.percent !== null}
              <circle r="58" fill="none" stroke="#19a7f5" stroke-width="6" stroke-linecap="round" pathLength="100"
                stroke-dasharray="{Math.max(0, Math.min(100, node.percent))} 100" transform="rotate(-90)" />
            {/if}
          {/if}
          {#if node.finished}
            <!-- The lighthouse, lit. -->
            <g transform="translate(6 -10)">
              <g class="beam"><path d="M0 -38 L60 -52 L60 -24z M0 -38 L-60 -52 L-60 -24z" fill="#fff3b0" opacity="0.35" /></g>
              <path d="M-6 0 L-4 -32 H4 L6 0z" fill="#fff" /><rect x="-5" y="-22" width="10" height="6" fill="#e74c3c" />
              <rect x="-6" y="-42" width="12" height="9" rx="2" fill="#5b3714" />
              <circle class="lamp" cy="-38" r="5" fill="#ffd766" />
            </g>
          {:else if node.own}
            <line x1="0" y1="-12" x2="0" y2="-46" stroke="#fff" stroke-width="3" />
            <path class="flag" d="M0 -46 l 26 8 l -26 8z" fill="#19a7f5" />
          {:else}
            <!-- A palm tree. -->
            <g transform="translate(4 -8)">
              <path d="M0 0 q 3 -14 -2 -28" stroke="#7a4b1f" stroke-width="4" fill="none" stroke-linecap="round" />
              <g class="fronds" fill="#2c9453" transform="translate(-2 -28)">
                <path d="M0 0 q 10 -10 22 -2 q -12 -2 -22 2z" /><path d="M0 0 q -10 -10 -22 -2 q 12 -2 22 2z" />
                <path d="M0 0 q 4 -14 16 -14 q -10 4 -16 14z" /><path d="M0 0 q -4 -14 -16 -14 q 10 4 16 14z" />
              </g>
            </g>
          {/if}
        </g>
      {/each}

      {#each voyages as v (v.id)}
        {@const r = route(spots.get(v.from)!, spots.get(v.to)!)}
        {@const rest = at(r, TO)}
        {@const flip = r.b.x < r.a.x ? -1 : 1}
        {#if motion}
          <g use:sail={r}>{@render boat(v.kind, flip)}</g>
        {:else}
          <g transform="translate({rest.x} {rest.y})">{@render boat(v.kind, flip)}</g>
        {/if}
      {/each}
    </g>
  </svg>

  {#snippet boat(kind: ItemKind, flip: number)}
    <g class="boat {kind}" transform="scale({boatScale[kind] * flip} {boatScale[kind]})">
      {#if kind === "progression"}<circle r="20" fill="url(#arch-glow)" />{:else if kind === "trap"}<circle r="18" fill="url(#arch-red)" />{/if}
      <g class="hull">
        <path d="M-11 2 h22 l-4 6 h-14z" fill={kind === "trap" ? "#2b1d22" : "#7a4b1f"} stroke="#3b2410" stroke-width="0.8" />
        <line x1="0" y1="2" x2="0" y2="-17" stroke="#3b2410" stroke-width="1.4" />
        <path d="M1 -16 q 13 8 0 16 z" fill={sail_[kind]} stroke={kind === "trap" ? "#ff6b5c" : "none"} stroke-width="0.8" />
        <path d="M-1 -13 q -8 6 0 12 z" fill={sail_[kind]} opacity="0.85" />
        <path d="M0 -17 l 7 2.5 l -7 2.5z" fill={kind === "trap" ? "#ff6b5c" : kind === "progression" ? "#ff7a2f" : "#19a7f5"} />
      </g>
    </g>
  {/snippet}

  {#each nodes as node (node.slot)}
    {@const p = spots.get(node.slot)!}
    {@const width = node.own ? labelWidth + ownExtra : labelWidth}
    {@const top = p.y + (node.own ? 64 : 34) * scaleOf(node.own) + 2}
    <div class="label" class:own={node.own} class:finished={node.finished} style:left="{Math.min(W - width / 2 - 6, Math.max(width / 2 + 6, p.x))}px" style:top="{top}px" style:max-width="{width}px">
      <div class="name"><span class="clip">{node.name}</span>{#if node.own && node.percent !== null}<span class="pct">· {node.percent}%</span>{/if}</div>
      <div class="game">
        {#if node.finished}<span class="done">✓ done</span>{/if}<span class="clip">{node.game}</span>{#if node.sent > 0}<span class="sent">⛵ {node.sent}</span>{/if}
      </div>
    </div>
  {/each}

  {#if latest}
    <div class="latest">
      <span class="star"><ItemSymbol kind="progression" size={15} title /></span>
      <span class="route">{latest.sender} → {latest.receiver}</span>
      <span class="sep">·</span>
      <span class="item">{latest.item}</span>
    </div>
  {/if}
  {#if nodes.length === 0}<div class="empty">No islands charted yet</div>{/if}
  {#if more > 0}<div class="more">+{more} more</div>{/if}

  <!-- The boats carry colour only; name each for screen readers. -->
  <ul class="sr-only">
    {#each voyages as v (v.id)}<li><ItemSymbol kind={v.kind} title /> {v.item}</li>{/each}
  </ul>
</div>

<style>
  .map {
    position: relative; width: 640px; height: 400px; color: #fff;
    font-family: ui-rounded, "SF Pro Rounded", "Nunito", system-ui, sans-serif;
  }
  svg { display: block; position: absolute; inset: 0; filter: drop-shadow(0 8px 18px rgb(0 0 0 / 0.35)); }

  .label {
    position: absolute; transform: translateX(-50%); box-sizing: border-box; padding: 2px 8px 3px; border-radius: 8px;
    background: rgb(4 32 43 / 0.82); text-align: center; line-height: 1.2; white-space: nowrap;
  }
  .name { display: flex; justify-content: center; gap: 4px; font-size: 13.5px; font-weight: 800; color: #fff; }
  .pct { flex: none; color: #8fdcff; }
  .own .name { font-size: 15.5px; font-weight: 900; color: #fff; }
  .game { display: flex; justify-content: center; gap: 5px; font-size: 10.5px; color: #bfe3ee; }
  .clip { min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .done { flex: none; color: #8ef0b4; font-weight: 800; }
  .sent { flex: none; color: #ffe39a; font-weight: 700; }
  .many .label { padding: 1px 6px 2px; }
  .many .name { font-size: 11.5px; }
  .many .own .name { font-size: 13px; }
  .many .game { font-size: 9.5px; }

  .latest {
    position: absolute; top: 10px; left: 50%; transform: translateX(-50%); max-width: 440px; box-sizing: border-box;
    display: flex; align-items: center; gap: 6px; padding: 4px 14px; border-radius: 14px; white-space: nowrap;
    background: rgb(4 32 43 / 0.9); box-shadow: 0 0 0 1.5px rgb(255 215 102 / 0.6); color: #ffd766; font-size: 13.5px; font-weight: 800;
  }
  .latest .star { flex: none; display: grid; }
  .latest .route { flex: 0 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; color: #fff3cf; }
  .latest .item { flex: 0 2 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .latest .sep { flex: none; }
  .empty {
    position: absolute; top: 50%; left: 50%; transform: translate(-50%, -50%); padding: 6px 14px; border-radius: 12px;
    background: rgb(4 32 43 / 0.82); color: #bfe3ee; font-size: 15px; font-weight: 700;
  }
  .more {
    position: absolute; right: 12px; top: 10px; padding: 4px 10px; border-radius: 12px;
    background: rgb(4 32 43 / 0.85); color: #dff6ff; font-size: 12.5px; font-weight: 800;
  }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); margin: 0; padding: 0; }

  /* Pulses and the lighthouse glow show still without motion; motion adds the movement. */
  .ripple { opacity: 0.9; }
  .ripple.late { display: none; }
  .motion .ripple { animation: ripple 1.5s ease-out infinite; transform-box: fill-box; transform-origin: center; }
  .motion .ripple.late { display: inline; animation-delay: 0.5s; }
  .beam { display: none; }
  .motion .beam { display: inline; animation: sweep 3s linear infinite; transform-origin: 0 -38px; }
  .motion .lamp { animation: lamp 2s ease-in-out infinite; transform-box: fill-box; transform-origin: center; }
  .motion .halo { animation: glow 2s ease-in-out infinite; }
  .motion .wake { animation: dash 1.2s linear infinite; }
  .motion .waves { animation: drift 7s ease-in-out infinite alternate; }
  .motion .flag { animation: flutter 1.4s ease-in-out infinite; transform-box: fill-box; transform-origin: left center; }
  .motion .fronds { animation: sway 3.6s ease-in-out infinite; }
  .motion .hull { animation: bob 1.4s ease-in-out infinite; }
  @keyframes ripple { from { transform: scale(0.7); opacity: 0.95; } to { transform: scale(1.5); opacity: 0; } }
  @keyframes sweep { 0% { transform: scaleX(1); } 50% { transform: scaleX(-1); } 100% { transform: scaleX(1); } }
  @keyframes lamp { 50% { transform: scale(1.5); } }
  @keyframes glow { 50% { opacity: 0.45; } }
  @keyframes dash { to { stroke-dashoffset: -24; } }
  @keyframes drift { to { transform: translateX(18px); } }
  @keyframes flutter { 50% { transform: scaleX(0.8) skewY(4deg); } }
  @keyframes sway { 0%, 100% { transform: translate(-2px, -28px) rotate(-4deg); } 50% { transform: translate(-2px, -28px) rotate(4deg); } }
  @keyframes bob { 0%, 100% { transform: translateY(0) rotate(-4deg); } 50% { transform: translateY(-2px) rotate(4deg); } }
</style>
