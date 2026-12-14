<script lang="ts">
  // Plain stuck meter: one panel with the time stuck and what the streamer waits for.
  import type { StuckProps } from "../../types";

  let { state }: StuckProps = $props();
</script>

{#if state.kind !== "hidden"}
  <div class="meter {state.kind}">
    {#if state.kind === "stuck"}
      <div class="big">Stuck for {state.elapsed}</div>
      {#each state.waitingOn as wait (`${wait.item}|${wait.holder}|${wait.location}`)}
        <div class="small">Waiting on <b>{wait.item}</b> · {wait.holder}'s {wait.location}</div>
      {/each}
    {:else if state.kind === "moving"}
      <div class="small">{state.inLogic} {state.inLogic === 1 ? "check" : "checks"} in logic</div>
    {:else if state.kind === "unknown"}
      <div class="small">{state.done} of {state.total} checks done</div>
    {:else}
      <div class="small">Goal reached</div>
    {/if}
  </div>
{/if}

<style>
  .meter {
    display: inline-flex; flex-direction: column; gap: 4px; padding: 10px 16px; border-radius: 10px;
    background: rgb(12 14 18 / 0.86); color: #f4f6f8; font-family: system-ui, sans-serif; max-width: 100%; box-sizing: border-box;
  }
  .stuck { border-left: 5px solid #ff9f43; }
  .big { font-size: 24px; font-weight: 700; font-variant-numeric: tabular-nums; }
  .small { font-size: 15px; color: #d5dbe3; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .small b { color: #ffd666; }
</style>
