<script lang="ts">
  import type { HintView } from "../lib/api";
  import Pill from "../lib/Pill.svelte";

  let { hints, slotName }: { hints: HintView[]; slotName: string } = $props();
  const world = (finder: string) => (finder === slotName ? "your world" : `${finder}'s world`);

  const groups = $derived([
    { id: "mine", label: "YOUR ITEMS", empty: "No hints for your items yet. Ask for one in Chat with !hint.", hints: hints.filter((h) => h.mine) },
    { id: "others", label: "FOR OTHERS", empty: "Nobody has a hint pointing into your world yet.", hints: hints.filter((h) => !h.mine) },
  ]);
  const open = $derived(hints.filter((h) => !h.found).length);
</script>

<section class="pane" aria-labelledby="hints-heading">
  <div class="header">
    <div class="head-card pair-hints">
      <h1 id="hints-heading" class="rounded">Hints</h1>
      {#if hints.length}<span class="summary">{open} not found yet</span>{/if}
    </div>
  </div>
  <div class="body">
    {#each groups as group (group.id)}
      <h2 class="heading" id="hints-{group.id}">{group.label}</h2>
      {#if group.hints.length === 0}
        <p class="empty">{group.empty}</p>
      {:else}
        <ul aria-labelledby="hints-{group.id}">
          {#each group.hints as hint, n (n)}
            <li class:found={hint.found}>
              <div class="text">
                <div class="what">
                  {#if hint.mine}Your <b>{hint.item}</b>{:else}<b>{hint.receiver}'s {hint.item}</b>{/if}
                </div>
                <div class="where">
                  at {hint.location}{#if hint.entrance} (via {hint.entrance}){/if}
                  · {world(hint.finder)}
                </div>
              </div>
              {#if hint.found}<Pill text="found" style="muted" />{:else}<Pill text="not found" style="hint" />{/if}
            </li>
          {/each}
        </ul>
      {/if}
    {/each}
  </div>
</section>

<style>
  .pane { flex: 1; min-width: 0; display: flex; flex-direction: column; border-left: 1px solid var(--separator); }
  /* polish-room: the header card, then calm rows. */
  .header { padding: 14px 14px 4px; }
  .head-card { display: flex; align-items: center; gap: 14px; min-height: 58px; }
  h1 { font-size: 17px; }
  .summary { font-size: 12px; color: var(--head-muted); }
  .body { flex: 1; overflow-y: auto; padding: 6px 18px 18px; }
  .heading { font-size: 11px; letter-spacing: 0.66px; color: var(--muted); margin: 14px 0 4px; }
  .empty { font-size: 12px; color: var(--muted); padding: 6px 0; }
  ul { list-style: none; margin: 0; padding: 0; }
  li { display: flex; align-items: center; gap: 12px; padding: 8px 0; }
  li + li { border-top: 1px solid var(--separator); }
  .text { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .what { font-size: 13px; }
  .where { font-size: 12px; color: var(--muted); margin-top: 2px; }
  li.found .what { color: var(--muted); }
</style>
