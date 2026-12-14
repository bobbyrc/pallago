<script lang="ts">
  import { onMount } from "svelte";
  import type { ActivityView } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
  import { SLOW, ms } from "../lib/motion";
  import { relativeTime } from "../lib/time";

  let { activity }: { activity: ActivityView[] } = $props();
  let now = $state(Date.now());
  onMount(() => {
    const tick = setInterval(() => (now = Date.now()), 60_000);
    return () => clearInterval(tick);
  });

  // polish-room: a chip by kind (received blue, sent orange, a key item gold). Entries that arrive while the
  // list is shown drop in; a key item's arrives highlighted and fades to normal.
  const pair = (e: ActivityView) => (e.itemKind === "progression" ? "pair-key" : e.kind === "received" ? "pair-received" : "pair-sent");
  // Only entries added to a list already shown play (Svelte intros are local), and only the first twenty.
  function arrive(node: HTMLElement, index: number) {
    if (index >= 20) return { duration: 0 };
    node.classList.add("arrived");
    return { duration: ms(SLOW), easing: (t: number) => 1 - Math.pow(1 - t, 3),
      css: (t: number) => `opacity: ${t}; transform: translateY(${(t - 1) * 12}px)` };
  }
</script>

<aside class="activity" aria-labelledby="activity-heading">
  <h2 id="activity-heading" class="heading">ACTIVITY</h2>
  {#if activity.length === 0}
    <p class="empty">Items you send and receive will show up here.</p>
  {:else}
    <ul>
      {#each activity as entry, i (entry.id)}
        <li class:key={entry.itemKind === "progression"} in:arrive={i}>
          <span class="chip tile {pair(entry)}" aria-hidden="true">
            <Icon name={entry.itemKind === "progression" ? "star" : entry.kind === "received" ? "arrowDown" : "chevronRight"} size={12} />
          </span>
          <div class="text">
            <div class="what">{entry.kind === "received" ? "Received " : "You sent "}<b>{entry.item}</b></div>
            <div class="who">{entry.kind === "received" ? "from" : "to"} {entry.otherPlayer} · {relativeTime(entry.atMs, now)}</div>
          </div>
        </li>
      {/each}
    </ul>
  {/if}
</aside>

<style>
  .activity { flex: none; width: 210px; padding: 16px 14px; display: flex; flex-direction: column; gap: 8px;
    border-left: 1px solid var(--separator); overflow-y: auto; overflow-x: hidden; }
  .heading { font-size: 11px; letter-spacing: 0.66px; color: var(--muted); }
  .empty { font-size: 12px; color: var(--muted); }
  ul { list-style: none; margin: 0; padding: 0; }
  li { display: grid; grid-template-columns: 24px minmax(0, 1fr); gap: 9px; align-items: center; padding: 8px 0; }
  li + li { border-top: 1px solid var(--separator); }
  /* A key item arrives in a gold glow that fades out; at rest only its chip says what it was. */
  li.key { position: relative; isolation: isolate; }
  li.key:global(.arrived)::before {
    content: ""; position: absolute; z-index: -1; inset: 2px -6px; border-radius: 10px; pointer-events: none; opacity: 0;
    background: color-mix(in srgb, var(--gold) 22%, transparent); box-shadow: 0 0 0 1px color-mix(in srgb, var(--gold) 60%, transparent);
    animation: key-glow calc(var(--dur-slow) * 7) var(--ease-out);
  }
  @keyframes key-glow { 0%, 30% { opacity: 1; } }
  .chip { width: 24px; height: 24px; border-radius: 8px; display: grid; place-items: center; }
  .chip.tile { box-shadow: 0 3px 8px color-mix(in srgb, var(--c) 40%, transparent); }
  .pair-received { --c: var(--blue); --c2: var(--cyan); }
  .pair-sent { --c: var(--orange); --c2: var(--gold); }
  .pair-key { --c: var(--gold); --c2: color-mix(in srgb, var(--gold) 50%, #fff); }
  .text { min-width: 0; overflow-wrap: anywhere; }
  .what { font-size: 12px; }
  .who { font-size: 11px; color: var(--muted); margin-top: 2px; }
</style>
