<script lang="ts">
  // Archipelago stuck meter: a little ship in a strip of sky and sea above a dark log panel.
  // Becalmed in grey fog when stuck, fair winds while moving, plain charting when the tracker can't tell, landfall at the goal.
  import { fade } from "svelte/transition";
  import type { StuckProps } from "../../types";

  let { state, motion }: StuckProps = $props();
  const scene = $derived(state.kind === "stuck" ? "becalmed" : state.kind === "finished" ? "landfall" : state.kind === "moving" ? "fair" : "charting");
</script>

{#if state.kind !== "hidden"}
  <div class="meter {scene}" class:motion transition:fade={{ duration: motion ? 300 : 0 }}>
    <svg class="sky" viewBox="0 0 380 58" preserveAspectRatio="xMidYMid slice" aria-hidden="true">
      <defs>
        <linearGradient id="arch-sky-{scene}" x1="0" x2="0" y1="0" y2="1">
          {#if scene === "becalmed"}<stop offset="0" stop-color="#55687a" /><stop offset="1" stop-color="#93a1ad" />
          {:else if scene === "landfall"}<stop offset="0" stop-color="#f08a4b" /><stop offset="1" stop-color="#ffd27a" />
          {:else}<stop offset="0" stop-color="#2f8fd0" /><stop offset="1" stop-color="#9fdcf5" />{/if}
        </linearGradient>
      </defs>
      <rect width="380" height="58" fill="url(#arch-sky-{scene})" />
      {#if scene === "landfall"}
        <circle cx="300" cy="50" r="22" fill="#fff1b8" opacity="0.9" />
        <!-- The home island with its lighthouse lit. -->
        <path d="M244 58 q 18 -16 52 -16 q 34 0 52 16z" fill="#3fb568" />
        <rect x="312" y="22" width="9" height="24" fill="#fff" /><rect x="312" y="30" width="9" height="5" fill="#e74c3c" />
        <circle class="lamp" cx="316.5" cy="19" r="5" fill="#ffd766" />
      {:else if scene === "becalmed"}
        <g class="fog">
          <ellipse cx="70" cy="34" rx="90" ry="16" fill="#fff" opacity="0.45" />
          <ellipse cx="290" cy="24" rx="110" ry="18" fill="#fff" opacity="0.38" />
          <ellipse cx="190" cy="48" rx="80" ry="10" fill="#fff" opacity="0.3" />
        </g>
      {:else}
        <circle cx="330" cy="16" r="10" fill="#fff4c2" />
        <g class="clouds" fill="#fff" opacity="0.85">
          <ellipse cx="60" cy="16" rx="26" ry="7" /><ellipse cx="200" cy="12" rx="20" ry="5" />
        </g>
      {/if}
      <g class="ship" transform="translate({scene === "landfall" ? 220 : 172} 54)">
        <g class="hull">
          <path d="M-20 -6 h40 l-7 9 h-26z" fill="#7a4b1f" />
          <line x1="0" y1="-6" x2="0" y2="-38" stroke="#5b3714" stroke-width="2" />
          <path d={scene === "becalmed" ? "M1 -36 q 6 14 0 28 z" : "M1 -36 q 20 13 0 28 z"} fill="#fffaf0" />
          <path d="M-1 -32 q -13 10 0 22 z" fill="#f4ead2" />
          <path d="M0 -38 l 9 3 l -9 3z" fill={scene === "becalmed" ? "#9aa6b0" : "#ff7a2f"} />
        </g>
      </g>
    </svg>
    <div class="water" aria-hidden="true"></div>
    <div class="log">
      {#if state.kind === "stuck"}
        <div class="tag">Becalmed</div>
        <div class="big">Stuck for {state.elapsed}</div>
        <!-- Unkeyed: two identical hints are possible and must not collide. -->
        {#each state.waitingOn as wait}
          <div class="small wait"><span class="lead">Waiting on</span><b>{wait.item}</b><span class="at">· {wait.holder}'s {wait.location}</span></div>
        {:else}
          <div class="small">No checks in reach.</div>
        {/each}
      {:else if state.kind === "moving"}
        <div class="tag">Fair winds</div>
        <div class="big">{state.inLogic} {state.inLogic === 1 ? "check" : "checks"} in logic</div>
      {:else if state.kind === "unknown"}
        <div class="tag">Charting</div>
        <div class="big">{state.done} of {state.total} checks done</div>
      {:else}
        <div class="tag">Landfall</div>
        <div class="big">Goal reached</div>
      {/if}
    </div>
  </div>
{/if}

<style>
  .meter {
    width: 100%; max-height: 160px; box-sizing: border-box; border-radius: 16px; overflow: hidden;
    background: #0a2c3a; color: #f2f8fb; font-family: ui-rounded, "SF Pro Rounded", "Nunito", system-ui, sans-serif;
    box-shadow: inset 0 0 0 2px rgb(255 255 255 / 0.1);
  }
  .sky { display: block; width: 100%; height: 58px; }
  .water { height: 8px; background: repeating-linear-gradient(90deg, #1b6f8c 0 14px, #17627c 14px 28px); }
  .log { padding: 7px 14px 9px; }
  .tag { font-size: 11px; font-weight: 900; letter-spacing: 0.14em; text-transform: uppercase; color: #8fd3ea; }
  .becalmed .tag { color: #c9d6de; }
  .landfall .tag { color: #ffd766; }
  .big { font-size: 21px; font-weight: 900; line-height: 1.15; font-variant-numeric: tabular-nums; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .small { font-size: 13px; color: #c3dbe4; margin-top: 2px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .small b { color: #ffd766; }
  .wait { display: flex; gap: 4px; }
  .wait .lead { flex: none; }
  .wait b { flex: 0 1 auto; max-width: 55%; overflow: hidden; text-overflow: ellipsis; }
  .wait .at { flex: 1 1 0; min-width: 0; overflow: hidden; text-overflow: ellipsis; }

  .motion .hull { animation: bob 3.2s ease-in-out infinite; }
  .motion.fair .hull { animation-duration: 1.6s; }
  .motion .water { animation: swell 2.4s linear infinite; }
  .motion.becalmed .water { animation-duration: 9s; }
  .motion .fog { animation: drift 9s ease-in-out infinite alternate; }
  .motion .clouds { animation: drift 14s ease-in-out infinite alternate; }
  .motion .lamp { animation: lamp 2s ease-in-out infinite; transform-box: fill-box; transform-origin: center; }
  @keyframes bob { 0%, 100% { transform: translateY(0) rotate(-2deg); } 50% { transform: translateY(-3px) rotate(2deg); } }
  @keyframes swell { to { background-position: 28px 0; } }
  @keyframes drift { to { transform: translateX(26px); } }
  @keyframes lamp { 50% { transform: scale(1.6); opacity: 0.7; } }
</style>
