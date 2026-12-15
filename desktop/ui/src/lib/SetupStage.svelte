<script lang="ts">
  import type { RecipeProgress } from "./api";
  import ProgressBar from "./ProgressBar.svelte";
  import Spinner from "./Spinner.svelte";

  // runfix-progress: a set-up stage's line over its bar, measured where the core can count, else an honest
  // unmeasured bar. `fallback` is the line while no stage has arrived. Used by Recipe and Starting.
  // runfix-progress: `spinner` false drops the line's spinner where something beside it already turns (Starting's step mark).
  let { progress, fallback, spinner = true }: { progress: RecipeProgress | null; fallback: string; spinner?: boolean } = $props();

  // `total` 0 is a stage that can't be measured.
  const percent = $derived(progress && progress.total > 0 ? Math.min(100, Math.floor((100 * progress.done) / progress.total)) : null);
</script>

<div class="stage">
  <p class="status" aria-live="polite">
    {#if percent === null && spinner}<Spinner label={progress?.stage ?? fallback} />{/if}
    {progress?.stage ?? fallback}{#if percent !== null}<span aria-hidden="true">· {percent}%</span>{/if}
  </p>
  {#if progress}
    <div class="bar-row" role="progressbar" aria-label={progress.stage}
      aria-valuemin={percent === null ? undefined : 0} aria-valuemax={percent === null ? undefined : 100} aria-valuenow={percent ?? undefined}>
      {#if percent !== null}
        <ProgressBar done={progress.done} total={progress.total} flow />
      {:else}
        <div class="unmeasured" aria-hidden="true"><span class="sweep"></span></div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .status { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted); }
  /* The unmeasured bar is ProgressBar's track with a sweep that, like the spinner, only says work is happening.
     Reduce motion hides the sweep: the spinner beside the stage still says so. */
  .stage { display: flex; flex-direction: column; gap: 6px; }
  .bar-row { display: flex; }
  .unmeasured { flex: 1; height: 10px; border-radius: 5px; background: var(--track); overflow: hidden; }
  .sweep {
    display: block; width: 30%; height: 100%; border-radius: 5px;
    background: linear-gradient(90deg, var(--green), var(--cyan));
    animation: sweep calc(var(--dur-slow) * 4) var(--ease-out) infinite;
  }
  @keyframes sweep { from { transform: translateX(-100%); } to { transform: translateX(340%); } }
  @media (prefers-reduced-motion: reduce) { .sweep { display: none; } }
</style>
