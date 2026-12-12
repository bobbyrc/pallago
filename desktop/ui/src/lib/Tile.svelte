<script lang="ts">
  let { size, radius = size * 0.3 }: { size: number; radius?: number } = $props();
</script>

<div class="tile" aria-hidden="true" style:width="{size}px" style:height="{size}px" style:border-radius="{radius}px"></div>
