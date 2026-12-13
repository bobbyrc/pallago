<script lang="ts">
  import type { GameOption, JsonValue } from "./api";
  import Icon from "./Icon.svelte";

  // A list, set or dict option, picked from the keys the game accepts: a box to tick per key, or a count per key.
  // The value it reports is sorted, as the helper sorts the default, so an untouched option still equals it.
  let { option, value, onchange }: { option: GameOption; value: JsonValue; onchange: (v: JsonValue) => void } = $props();

  let open = $state(false);
  let filter = $state("");
  const keys = $derived(option.keys ?? []);
  const isDict = $derived(option.type === "dict");
  const counts = $derived(isDict && value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, number>) : {});
  const ticked = $derived(new Set(Array.isArray(value) ? (value as string[]) : []));
  const shown = $derived.by(() => {
    const query = filter.trim().toLowerCase();
    return query ? keys.filter((k) => k.toLowerCase().includes(query)) : keys;
  });
  const picked = $derived(isDict ? Object.entries(counts).map(([k, n]) => `${k} ×${n}`) : [...ticked]);
  const summary = $derived(picked.length === 0 ? "None" : picked.length <= 2 ? picked.join(", ") : `${picked.length} chosen`);
  const low = $derived(option.min ?? 0);

  const byKey = ([a]: [string, unknown], [b]: [string, unknown]) => (a < b ? -1 : a > b ? 1 : 0);

  function tick(key: string, on: boolean) {
    const next = new Set(ticked);
    if (on) next.add(key); else next.delete(key);
    onchange([...next].sort());
  }

  function count(key: string, input: HTMLInputElement) {
    const n = Math.round(Number(input.value));
    if (Number.isNaN(n)) return;
    const v = Math.max(low, Math.min(n, option.max ?? Infinity));
    const next: Record<string, number> = { ...counts, [key]: v };
    if (v === 0) delete next[key];   // Archipelago's own options page leaves zero counts out too
    onchange(Object.fromEntries(Object.entries(next).sort(byKey)));
    input.value = String(v);
  }
</script>

<button class="field compact picker" aria-expanded={open} aria-controls={open ? `keys-${option.key}` : undefined}
  aria-label="{option.name}: {summary}" aria-describedby="summary-{option.key}" title={picked.join(", ")}
  onclick={() => (open = !open)}>
  <span class="picked">{summary}</span>
  <Icon name={open ? "chevronDown" : "chevronRight"} size={10} />
</button>
{#if open}
  <div class="panel" id="keys-{option.key}">
    {#if keys.length > 12}
      <input type="search" class="field filter" bind:value={filter} placeholder="Search" aria-label="Search {option.name}" />
    {/if}
    <ul class="keys" aria-label={option.name}>
      {#each shown as key (key)}
        <li>
          {#if isDict}
            <label class="key">
              <span>{key}</span>
              <input class="field count" type="number" aria-label={key} min={low} max={option.max} step="1" value={counts[key] ?? 0}
                onchange={(e) => count(key, e.currentTarget)} />
            </label>
          {:else}
            <label class="key tick">
              <input type="checkbox" checked={ticked.has(key)} onchange={(e) => tick(key, e.currentTarget.checked)} />
              <span>{key}</span>
            </label>
          {/if}
        </li>
      {/each}
      {#if shown.length === 0}<li class="none">Nothing matches “{filter}”.</li>{/if}
    </ul>
  </div>
{/if}

<style>
  .picker { width: auto; max-width: 220px; padding: 4px 8px; background: var(--panel); display: inline-flex; align-items: center;
    gap: 6px; cursor: pointer; text-align: left; }
  .picker:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .picked { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .panel { flex-basis: 100%; display: flex; flex-direction: column; gap: 6px; margin-top: 4px; }
  .filter { padding: 4px 8px; background: var(--panel); }
  .keys { list-style: none; margin: 0; padding: 4px; max-height: 200px; overflow-y: auto; border: 1px solid var(--separator);
    border-radius: 8px; background: var(--window); display: grid; grid-template-columns: repeat(auto-fill, minmax(180px, 1fr)); gap: 0 12px; }
  .key { display: flex; align-items: center; gap: 8px; padding: 3px 4px; font-size: 12px; cursor: pointer; }
  .key span { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .tick input { margin: 0; accent-color: var(--accent); }
  .count { width: 64px; flex: none; padding: 2px 6px; text-align: right; background: var(--panel); }
  .none { padding: 4px; font-size: 12px; color: var(--muted); }
</style>
