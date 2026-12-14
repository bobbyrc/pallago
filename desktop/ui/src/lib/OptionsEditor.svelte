<script lang="ts">
  import type { GameOption, JsonValue, OptionsLayout } from "./api";
  import KeysOption from "./KeysOption.svelte";

  // The option rows of one game: the common options, then the "More options" group. Edits go into `changes`
  // (only values that differ from the default are kept), and `onedit` runs after each one.
  let { layout, changes = $bindable(), onedit, moreOpen = $bindable(false) }: {
    layout: OptionsLayout; changes: Record<string, JsonValue>; onedit?: () => void; moreOpen?: boolean;
  } = $props();

  const moreCount = $derived(layout.more.reduce((n, g) => n + g.options.length, 0));

  const same = (a: JsonValue, b: JsonValue) => JSON.stringify(a) === JSON.stringify(b);
  const value = (o: GameOption) => (o.key in changes ? changes[o.key] : o.default);
  function set(o: GameOption, v: JsonValue) {
    onedit?.();
    const next = { ...changes };
    if (same(v, o.default)) delete next[o.key]; else next[o.key] = v;
    changes = next;
  }

  /** The description's first paragraph, which is usually one plain sentence. */
  const summary = (d: string) => d.split("\n\n")[0].replaceAll("\n", " ");

  function clamp(o: GameOption, input: HTMLInputElement) {
    const n = Math.round(Number(input.value));
    if (input.value.trim() === "" || Number.isNaN(n)) return;
    const v = Math.min(Math.max(n, o.min ?? 0), Math.max(o.max ?? o.min ?? 0, o.min ?? 0));
    set(o, v);
    input.value = String(v);   // the bound value may not change, so show the clamped number directly
  }
</script>

{#snippet control(o: GameOption)}
  {@const v = value(o)}
  {#if o.type === "toggle"}
    <input type="checkbox" role="switch" class="switch" checked={v === true} aria-label={o.name}
      aria-describedby="summary-{o.key}" onchange={(e) => set(o, e.currentTarget.checked)} />
  {:else if o.type === "choice"}
    <select class="field field-select compact" aria-label={o.name} aria-describedby="summary-{o.key}"
      value={Math.max(0, (o.choices ?? []).findIndex((c) => same(c.value, v)))}
      onchange={(e) => set(o, (o.choices ?? [])[Number(e.currentTarget.value)].value)}>
      {#each o.choices ?? [] as choice, i (i)}<option value={i}>{choice.label}</option>{/each}
    </select>
  {:else if o.type === "range"}
    {@const named = o.named ?? []}
    {@const current = named.findIndex((n) => same(n.value, v))}
    <div class="range">
      {#if named.length}
        <select class="field field-select compact" aria-label="{o.name}, named values" value={current}
          onchange={(e) => { const i = Number(e.currentTarget.value); if (i >= 0) set(o, named[i].value); }}>
          <option value={-1} disabled>Custom</option>
          {#each named as n, i (i)}<option value={i}>{n.label}</option>{/each}
        </select>
      {/if}
      <input class="field number" type="number" min={o.min} max={o.max} step="1" aria-label={o.name}
        aria-describedby="summary-{o.key}" value={typeof v === "number" ? v : ""}
        placeholder={current >= 0 ? named[current].label : ""} onchange={(e) => clamp(o, e.currentTarget)} />
      <span class="bounds">{o.min ?? 0}–{Math.max(o.max ?? o.min ?? 0, o.min ?? 0)}</span>
    </div>
  {:else if o.type === "list" || o.type === "set" || o.type === "dict"}
    <KeysOption option={o} value={v} onchange={(next) => set(o, next)} />
  {:else}
    <input class="field text" aria-label={o.name} aria-describedby="summary-{o.key}" value={typeof v === "string" ? v : ""}
      list={o.choices?.length ? `suggest-${o.key}` : undefined} oninput={(e) => set(o, e.currentTarget.value)} />
    {#if o.choices?.length}
      <datalist id="suggest-{o.key}">{#each o.choices as c, i (i)}<option value={String(c.value)}>{c.label}</option>{/each}</datalist>
    {/if}
  {/if}
{/snippet}

{#snippet optionRow(o: GameOption)}
  <div class="option">
    <div class="option-text" title={o.description}>
      <div class="option-name">{o.name}</div>
      {#if summary(o.description)}<div class="option-summary" id="summary-{o.key}">{summary(o.description)}</div>{/if}
    </div>
    {@render control(o)}
  </div>
{/snippet}

{#each layout.common as o (o.key)}{@render optionRow(o)}{/each}
{#if layout.more.length}
  <details bind:open={moreOpen}>
    <summary>More options ({moreCount})</summary>
    {#each layout.more as group (group.name)}
      <h3 class="group">{group.name.toUpperCase()}</h3>
      {#each group.options as o (o.key)}{@render optionRow(o)}{/each}
    {/each}
  </details>
{/if}

<style>
  .option {
    display: flex; flex-wrap: wrap; align-items: center; gap: 12px; padding: 4px 8px; margin-inline: -8px;
    border-radius: 8px; transition: background-color var(--dur-base) var(--ease-out);
  }
  .option:hover { background: color-mix(in srgb, var(--text) 4%, transparent); }
  .option-text { flex: 1; min-width: 0; }
  .option-name { font-size: 13px; }
  .option-summary { font-size: 11px; color: var(--muted); margin-top: 2px; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .compact { width: auto; padding: 4px 28px 4px 8px; background-color: var(--panel); }
  .range { display: flex; align-items: center; gap: 6px; }
  .number { width: 72px; padding: 4px 8px; text-align: right; background: var(--panel); }
  .text { width: 160px; padding: 4px 8px; background: var(--panel); }
  .bounds { font-size: 11px; color: var(--muted); font-variant-numeric: tabular-nums; }
  details { display: flex; flex-direction: column; gap: 10px; }
  details[open] > .option { margin-top: 10px; }
  summary {
    display: inline-flex; align-items: center; gap: 6px; width: fit-content; list-style: none;
    font-size: 12px; font-weight: 500; color: var(--accent-text); cursor: pointer; border-radius: 6px;
  }
  summary::-webkit-details-marker { display: none; }
  summary::before {
    content: ""; width: 5px; height: 5px; margin: 0 2px;
    border-right: 1.5px solid currentColor; border-bottom: 1.5px solid currentColor;
    transform: rotate(-45deg); transition: transform var(--dur-base) var(--ease-out);
  }
  details[open] > summary::before { transform: rotate(45deg); }
  summary:hover { text-decoration: underline; text-underline-offset: 2px; }
  /* Opening "More options" lets its rows rise in instead of snapping. */
  details[open] > :not(summary) { animation: rise var(--dur-slow) var(--ease-out) both; }
  .group { margin: 16px 0 0; font-size: 11px; font-weight: 500; letter-spacing: 0.6px; color: var(--muted); }
  .switch {
    appearance: none; width: 32px; height: 18px; border-radius: 9px; background: var(--track); position: relative;
    cursor: pointer; flex: none; margin: 0; border: 1px solid var(--separator);
    transition: background-color var(--dur-base) var(--ease-out), border-color var(--dur-base) var(--ease-out);
  }
  .switch::after {
    content: ""; position: absolute; top: 1px; left: 1px; width: 14px; height: 14px; border-radius: 50%;
    background: #fff; box-shadow: 0 1px 1px var(--shadow); transition: transform var(--dur-base) var(--ease-spring);
  }
  .switch:hover { border-color: color-mix(in srgb, var(--accent) 45%, var(--separator)); }
  .switch:checked { background: var(--accent); border-color: var(--accent); }
  .switch:checked::after { transform: translateX(14px); }
  .switch:active:not(:checked)::after { transform: scale(0.9); }
  .switch:checked:active::after { transform: translateX(14px) scale(0.9); }
</style>
