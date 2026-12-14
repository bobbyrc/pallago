<script lang="ts">
  import type { ItemGroupView, ItemKind } from "../lib/api";
  import Icon from "../lib/Icon.svelte";

  let { items }: { items: ItemGroupView[] } = $props();
  let search = $state("");

  const KINDS: [ItemKind, string][] = [["progression", "Progression"], ["useful", "Useful"], ["other", "Other"], ["trap", "Traps"]];
  const total = $derived(items.reduce((n, i) => n + i.count, 0));
  const shown = $derived(items.filter((i) => i.name.toLowerCase().includes(search.trim().toLowerCase())));
</script>

<section class="pane" aria-labelledby="items-heading">
  <div class="header">
    <div class="head-card pair-items">
      <h1 id="items-heading" class="rounded">{total} {total === 1 ? "item" : "items"} received</h1>
      <div class="search">
        <Icon name="search" size={13} />
        <input type="search" bind:value={search} placeholder="Search items" aria-label="Search items" />
      </div>
    </div>
  </div>
  {#if items.length === 0}
    <p class="empty">No items yet. They'll show up here as other players find them.</p>
  {:else if shown.length === 0}
    <p class="empty">No item matches "{search.trim()}".</p>
  {:else}
    <div class="body">
      {#each KINDS as [kind, label] (kind)}
        {@const group = shown.filter((i) => i.kind === kind)}
        {#if group.length}
          <h2 class="heading" id="items-{kind}"><span class="kind-chip {kind}" aria-hidden="true"></span>{label.toUpperCase()}</h2>
          <ul aria-labelledby="items-{kind}">
            {#each group as item (item.name)}
              <li>
                <span class="name"><b>{item.name}</b>{#if item.count > 1}<span class="count">{" "}×{item.count}</span>{/if}</span>
                <span class="from">from {item.senders.join(", ")}</span>
              </li>
            {/each}
          </ul>
        {/if}
      {/each}
    </div>
  {/if}
</section>

<style>
  .pane { flex: 1; min-width: 0; display: flex; flex-direction: column; border-left: 1px solid var(--separator); }
  /* polish-room: the header card, then calm rows; the kind colours live on the group headings' chips. */
  .header { padding: 14px 14px 4px; }
  .head-card { display: flex; align-items: center; gap: 14px; min-height: 58px; }
  h1 { font-size: 17px; white-space: nowrap; flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .search { display: flex; align-items: center; gap: 6px; padding: 5px 10px; width: 200px; flex: none; color: var(--muted);
    background: var(--panel); border: 1px solid var(--separator); border-radius: 8px;
    transition: border-color var(--dur-base) var(--ease-out), box-shadow var(--dur-base) var(--ease-out); }
  .search:hover { border-color: color-mix(in srgb, var(--accent) 45%, var(--separator)); }
  .search:focus-within { border-color: var(--accent); box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 18%, transparent); }
  .search input { flex: 1; min-width: 0; border: 0; background: none; outline: none; color: var(--text); font-size: 13px; }
  .search:has(:focus-visible) { outline: 2px solid var(--focus); outline-offset: 2px; }
  .empty { flex: 1; display: grid; place-items: center; font-size: 13px; color: var(--muted); padding: 0 24px; text-align: center; }
  .body { flex: 1; overflow-y: auto; padding: 6px 18px 18px; }
  .heading { display: flex; align-items: center; gap: 7px; font-size: 11px; letter-spacing: 0.66px; color: var(--muted); margin: 14px 0 4px; }
  ul { list-style: none; margin: 0; padding: 0; }
  li { display: flex; align-items: baseline; gap: 12px; padding: 7px 0; font-size: 13px; }
  li + li { border-top: 1px solid var(--separator); }
  .name { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .count { color: var(--muted); font-variant-numeric: tabular-nums; }
  .from { font-size: 12px; color: var(--muted); text-align: right; min-width: 0; max-width: 45%; overflow-wrap: anywhere; }
</style>
