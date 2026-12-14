<script lang="ts">
  import Icon from "./Icon.svelte";

  // flows: the three steps of Play by myself. Steps before `at` are done (a check); `at` is the one on screen.
  // invited: making the file for a friend ends in "Send it" instead.
  // friends: the friends path has four steps.
  let { at, last = "Play", labels: given }: { at: 1 | 2 | 3 | 4; last?: string; labels?: string[] } = $props();
  const labels = $derived(given ?? ["Pick a game", "Settings", last]);
</script>

<ol class="flow-steps" aria-label="Steps">
  {#each labels as label, i (label)}
    {@const n = i + 1}
    <li class:on={n <= at} aria-current={n === at ? "step" : undefined}>
      <i>{#if n < at}<Icon name="check" size={11} />{:else}{n}{/if}</i>{label}
    </li>
  {/each}
</ol>

<style>
  .flow-steps { display: flex; align-items: center; gap: 8px; list-style: none; margin: 0; padding: 0; font-size: 12px; color: var(--muted); }
  li { display: flex; align-items: center; gap: 6px; }
  li + li::before { content: ""; width: 26px; height: 2px; background: var(--track); }
  i {
    width: 22px; height: 22px; border-radius: 50%; display: grid; place-items: center; flex: none;
    background: var(--track); font-style: normal; font-size: 11px; font-weight: 700;
  }
  li.on { color: var(--text); }
  li.on i { background: linear-gradient(150deg, var(--lime), var(--green)); color: #fff; }
</style>
