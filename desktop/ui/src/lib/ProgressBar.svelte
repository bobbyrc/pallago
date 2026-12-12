<script lang="ts">
  // 10 px bar with round ends. Hidden from assistive tech: the text beside it says the same thing.
  let { done, total }: { done: number; total: number } = $props();
</script>

<div class="bar" aria-hidden="true">
  <div class="fill" style:width="{total > 0 ? (100 * done) / total : 0}%"></div>
</div>

<style>
  .bar { flex: 1; min-width: 40px; height: 10px; border-radius: 5px; background: var(--track); overflow: hidden; }
  .fill { height: 100%; border-radius: 5px; background: var(--accent); }
</style>
