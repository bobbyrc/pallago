<script lang="ts">
  // Ribbons stuck meter: a ring gauge beside the words. Stuck fills the ring orange over half an hour
  // and breathes; moving is green, checks-only is blue, a finished goal is the whole ribbon.
  import type { StuckProps } from "../../types";
  import { BLUE, GOLD, GREEN, ORANGE } from "./ribbon";
  import "./ribbons.css";

  let { state, motion }: StuckProps = $props();

  const pct = (n: number, of: number) => (of > 0 ? Math.round((n / of) * 100) : 0);
  const view = $derived.by(() => {
    switch (state.kind) {
      case "stuck": {
        const min = Math.floor(state.elapsedMs / 60_000);
        return {
          kicker: "No checks in logic", big: `Stuck for ${state.elapsed}`, fill: Math.min(100, Math.max(3, state.elapsedMs / 18_000)),
          centre: min >= 60 ? `${Math.floor(min / 60)}h` : `${min}m`, from: ORANGE, to: GOLD,
        };
      }
      case "moving":
        return {
          kicker: "On the move", big: `${state.inLogic} ${state.inLogic === 1 ? "check" : "checks"} in logic`,
          fill: Math.min(100, Math.max(3, state.inLogic * 5)), centre: `${state.inLogic}`, from: GREEN, to: "#8be04e",
        };
      case "unknown":
        return {
          kicker: "Checks done", big: `${state.done} of ${state.total}`, fill: Math.max(1, pct(state.done, state.total)),
          centre: `${pct(state.done, state.total)}%`, from: BLUE, to: "#6fd0ff",
        };
      default:
        return { kicker: "Finished", big: "Goal reached", fill: 100, centre: "✓", from: BLUE, to: GREEN };
    }
  });
</script>

{#if state.kind !== "hidden"}
  <div class="ribbons-glass gauge {state.kind}" class:ribbons-still={!motion} style:--c={view.from}>
    <svg width="84" height="84" viewBox="0 0 84 84" aria-hidden="true">
      <defs>
        <linearGradient id="rb-gauge-{state.kind}" x1="0" x2="1" y1="0" y2="1">
          <stop offset="0" stop-color={view.from} />
          {#if state.kind === "finished"}<stop offset=".5" stop-color={ORANGE} />{/if}
          <stop offset="1" stop-color={view.to} />
        </linearGradient>
      </defs>
      <circle cx="42" cy="42" r="33" fill="#101826" stroke="#263247" stroke-width="8" />
      <circle class="arc" cx="42" cy="42" r="33" fill="none" stroke="url(#rb-gauge-{state.kind})" stroke-width="8" stroke-linecap="round"
        pathLength="100" stroke-dasharray="{view.fill} 100" transform="rotate(-90 42 42)" />
      <text x="42" y="48" text-anchor="middle" class="centre" class:long={view.centre.length > 3}>{view.centre}</text>
    </svg>
    <div class="words">
      <div class="kicker">{view.kicker}</div>
      <div class="big">{view.big}</div>
      {#if state.kind === "stuck"}
        {#each state.waitingOn as wait, i (i)}
          <div class="need">Needs <b>{wait.item}</b> <span>· {wait.holder}'s {wait.location}</span></div>
        {/each}
      {/if}
    </div>
  </div>
{/if}

<style>
  .gauge {
    display: inline-flex; align-items: center; gap: 14px; margin: 8px; padding: 12px 18px 12px 12px;
    min-width: 260px; max-width: calc(100% - 16px);
  }
  svg { flex: none; }
  .centre { fill: #fff; font-size: 19px; font-weight: 900; font-variant-numeric: tabular-nums; }
  .centre.long { font-size: 15px; }
  .words { min-width: 0; }
  .kicker { font-size: 11.5px; font-weight: 800; letter-spacing: 0.13em; text-transform: uppercase; color: var(--c); }
  .big { font-size: 21px; font-weight: 900; line-height: 1.15; font-variant-numeric: tabular-nums; }
  .kicker, .big, .need { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  /* A long item and a long holder share the line; neither pushes the other out. */
  .need { display: flex; gap: 0.3em; font-size: 12.5px; color: #c4ccd8; margin-top: 3px; }
  .need b, .need span { flex: 0 1 auto; min-width: 4em; overflow: hidden; text-overflow: ellipsis; }
  .need b { color: #ffc65c; }
  .stuck .arc { animation: breathe 2s ease-in-out infinite; }
  .finished .arc { transform-box: view-box; transform-origin: 42px 42px; animation: glow 2.4s ease-in-out infinite; }
  @keyframes breathe { 50% { opacity: 0.5; } }
  @keyframes glow { 50% { filter: drop-shadow(0 0 6px #2fd47a); } }
</style>
