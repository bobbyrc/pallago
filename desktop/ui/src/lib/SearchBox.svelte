<script lang="ts">
  // The search box of the first screen's pages. The browser gives type=search its Escape, which clears it.
  let { label, value = $bindable(), el = $bindable() }: { label: string; value: string; el?: HTMLInputElement } = $props();
</script>

<input class="field search" type="search" placeholder={label} aria-label={label} bind:value bind:this={el} />

<style>
  /* The search gives way first when its row is full. */
  .search { flex: 0 100 200px; min-width: 104px; }
</style>
