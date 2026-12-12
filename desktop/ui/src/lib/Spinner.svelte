<script lang="ts">
  let { label = "Working" }: { label?: string } = $props();
</script>

<span class="spinner" role="status" aria-label={label}></span>
