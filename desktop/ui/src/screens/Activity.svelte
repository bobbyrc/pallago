<script lang="ts">
  import { onMount } from "svelte";
  import type { ActivityView } from "../lib/api";
  import { relativeTime } from "../lib/time";

  let { activity }: { activity: ActivityView[] } = $props();
  let now = $state(Date.now());
  onMount(() => {
    const tick = setInterval(() => (now = Date.now()), 60_000);
    return () => clearInterval(tick);
  });
</script>

<aside class="activity" aria-labelledby="activity-heading">
  <h2 id="activity-heading" class="heading">ACTIVITY</h2>
  {#if activity.length === 0}
    <p class="empty">Items you send and receive will show up here.</p>
  {:else}
    <ul>
      {#each activity as entry (entry.id)}
        <li>
          <div class="what">{entry.kind === "received" ? "Received " : "You sent "}<b>{entry.item}</b></div>
          <div class="who">{entry.kind === "received" ? "from" : "to"} {entry.otherPlayer} · {relativeTime(entry.atMs, now)}</div>
        </li>
      {/each}
    </ul>
  {/if}
</aside>

<style>
  .activity { flex: none; width: 210px; padding: 16px 14px; display: flex; flex-direction: column; gap: 8px;
    border-left: 1px solid var(--separator); overflow-y: auto; }
  .heading { font-size: 11px; letter-spacing: 0.66px; color: var(--muted); }
  .empty { font-size: 12px; color: var(--muted); }
  ul { list-style: none; margin: 0; padding: 0; }
  li { padding: 8px 0; }
  li + li { border-top: 1px solid var(--separator); }
  .what { font-size: 12px; }
  .who { font-size: 11px; color: var(--muted); margin-top: 2px; }
</style>
