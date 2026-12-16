<script lang="ts">
  // Simple stuck meter: one panel of a fixed size in every state.
  import { fade } from "svelte/transition";
  import type { StuckProps } from "../../types";

  let { state, motion }: StuckProps = $props();
</script>

{#if state.kind !== "hidden"}
  <div class="meter" transition:fade={{ duration: motion ? 200 : 0 }}>
    {#if state.kind === "stuck"}
      <div class="big">Stuck for {state.elapsed}</div>
      {#if state.waitingOn.length}
        <div class="small">Waiting on {#each state.waitingOn as w, i (`${w.item}|${w.holder}|${w.location}`)}{i > 0 ? " · " : ""}<b>{w.item}</b> ({w.holder}){/each}</div>
      {/if}
    {:else if state.kind === "moving"}
      <div class="big">{state.inLogic} {state.inLogic === 1 ? "check" : "checks"} in logic</div>
    {:else if state.kind === "unknown"}
      <div class="big">{state.done} of {state.total} checks done</div>
    {:else}
      <div class="big">Goal reached</div>
    {/if}
  </div>
{/if}

<style>
  .meter {
    box-sizing: border-box; width: 380px; height: 56px; display: flex; flex-direction: column; justify-content: center;
    padding: 0 14px; border-radius: 10px; background: rgb(16 18 22 / 0.78); color: #eceef1; font-family: system-ui, sans-serif;
  }
  .meter > div { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .big { font-size: 15px; line-height: 19px; font-weight: 600; font-variant-numeric: tabular-nums; }
  .small { font-size: 13px; line-height: 17px; color: #b9bec6; }
  .small b { color: #eceef1; font-weight: 600; }
</style>
