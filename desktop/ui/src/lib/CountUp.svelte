<script lang="ts">
  // polish: a number that counts to its new value (from `from` on first show, else from the last value).
  // Screen readers get the final value only; with "reduce motion" it shows the final value at once.
  import { untrack } from "svelte";
  import { motionAllowed } from "./motion";

  let { value, from = value, duration = 900, delay = 0 }: { value: number; from?: number; duration?: number; delay?: number } = $props();

  // svelte-ignore state_referenced_locally
  let shown = $state(motionAllowed() ? from : value);
  $effect(() => {
    const to = value;
    if (!motionAllowed()) { shown = to; return; }
    const start = untrack(() => shown);
    let frame = 0;
    const t0 = performance.now() + delay;
    const step = (t: number) => {
      const k = Math.min(1, Math.max(0, (t - t0) / duration));
      shown = Math.round(start + (to - start) * (1 - Math.pow(1 - k, 3)));
      if (k < 1) frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  });
</script>

<span aria-hidden="true">{shown}</span><span class="sr-only">{value}</span>
