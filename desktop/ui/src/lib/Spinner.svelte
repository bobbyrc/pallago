<script lang="ts">
  // polish: drawn in the brand colours by `.spinner` in app.css; still turns slowly with "reduce motion".
  let { label = "Working" }: { label?: string } = $props();
</script>

<span class="spinner" role="status" aria-label={label}></span>
