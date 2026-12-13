<script lang="ts">
  import { onMount } from "svelte";
  import type { Backend, GameOption, JsonValue, OptionsLayout, Shell } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
  import KeysOption from "../lib/KeysOption.svelte";
  import Spinner from "../lib/Spinner.svelte";

  // Makes a player settings file ("YAML") for a host: pick a game, choose a name, adjust options, save.
  let { backend, shell, onDone }: { backend: Backend; shell: Shell; onDone: () => void } = $props();

  let games = $state<string[] | null>(null);
  let gamesError = $state("");
  let search = $state("");
  let game = $state<string | null>(null);
  let layout = $state<OptionsLayout | null>(null);
  let optionsError = $state("");
  let name = $state("");
  let nameProblem = $state<string | null>("Choose a player name.");
  let changes = $state<Record<string, JsonValue>>({});
  let showMore = $state(false);
  let busy = $state(false);
  let problem = $state("");
  let savedTo = $state<string | null>(null);
  let copied = $state(false);   // the Copied line replaces the saved line until the next edit or save

  onMount(loadGames);

  async function loadGames() {
    gamesError = "";
    try { games = await backend.catalogGames(); } catch (e) { gamesError = (e as Error).message; }
  }

  $effect(() => {
    const asked = name;
    backend.playerNameProblem(asked).then(
      (p) => { if (asked === name) nameProblem = p; },
      (e: Error) => { if (asked === name) nameProblem = e.message; });
  });

  const filtered = $derived.by(() => {
    const query = search.trim().toLowerCase();
    return (games ?? []).filter((g) => query === "" || g.toLowerCase().includes(query));
  });
  const canMake = $derived(!busy && layout !== null && layout.game === game && nameProblem === null);
  const moreCount = $derived(layout?.more.reduce((n, g) => n + g.options.length, 0) ?? 0);

  async function choose(title: string) {
    if (title === game) return;
    game = title;
    layout = null;
    optionsError = "";
    problem = "";
    showMore = false;
    const draft = await backend.playerFileDraft(title).catch(() => null);
    if (game !== title) return;
    if (draft) name = draft.name;
    changes = draft?.changes ?? {};
    savedTo = draft?.savedTo ?? null;
    copied = false;
    try {
      const loaded = await backend.gameOptions(title);
      if (loaded.game === game) layout = loaded;
    } catch (e) {
      if (game === title) optionsError = (e as Error).message;
    }
  }

  const same = (a: JsonValue, b: JsonValue) => JSON.stringify(a) === JSON.stringify(b);
  const value = (o: GameOption) => (o.key in changes ? changes[o.key] : o.default);
  function set(o: GameOption, v: JsonValue) {
    copied = false;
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

  /** Every option's value, in the order the layout lists them. */
  const valuesOf = (l: OptionsLayout) => {
    const values: Record<string, JsonValue> = {};
    for (const o of [...l.common, ...l.more.flatMap((g) => g.options)]) values[o.key] = value(o);
    return values;
  };

  async function copy() {
    if (!canMake || !layout || !game) return;
    const forGame = game, forName = name;
    const values = valuesOf(layout);
    problem = "";
    copied = false;
    try {
      const yaml = await backend.playerFileYaml(forGame, forName, values);
      await shell.copyText(yaml);
      if (game === forGame) copied = true;
    } catch (e) {
      if (game === forGame) problem = (e as Error).message;
    }
  }

  async function save() {
    if (!canMake || !layout || !game) return;
    // Taken before any await, so switching games during the dialog can't mix two games' values.
    const forGame = game, forName = name;
    const values = valuesOf(layout);
    busy = true;
    problem = "";
    copied = false;
    try {
      const suggested = await backend.playerFileName(forGame, forName);
      const path = await shell.pickSavePath("Save your player file, then send it to your host.", suggested);
      if (!path) return;
      await backend.savePlayerFile(forGame, forName, values, path);
      if (game === forGame) savedTo = path;
    } catch (e) {
      if (game === forGame) problem = (e as Error).message;
    } finally {
      busy = false;
    }
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape") onDone();
    if (e.key === "s" && (e.metaKey || e.ctrlKey)) { e.preventDefault(); save(); }
  }

  const tilde = (path: string) => path.replace(/^\/(?:Users|home)\/[^/]+/, "~");
</script>

<svelte:window onkeydown={keydown} />

{#snippet control(o: GameOption)}
  {@const v = value(o)}
  {#if o.type === "toggle"}
    <input type="checkbox" role="switch" class="switch" checked={v === true} aria-label={o.name}
      aria-describedby="summary-{o.key}" onchange={(e) => set(o, e.currentTarget.checked)} />
  {:else if o.type === "choice"}
    <select class="field compact" aria-label={o.name} aria-describedby="summary-{o.key}"
      value={Math.max(0, (o.choices ?? []).findIndex((c) => same(c.value, v)))}
      onchange={(e) => set(o, (o.choices ?? [])[Number(e.currentTarget.value)].value)}>
      {#each o.choices ?? [] as choice, i (i)}<option value={i}>{choice.label}</option>{/each}
    </select>
  {:else if o.type === "range"}
    {@const named = o.named ?? []}
    {@const current = named.findIndex((n) => same(n.value, v))}
    <div class="range">
      {#if named.length}
        <select class="field compact" aria-label="{o.name}, named values" value={current}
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

<div class="player-file">
  <nav class="games" aria-labelledby="games-heading">
    <h2 id="games-heading" class="rounded">Your game</h2>
    <div class="search">
      <Icon name="search" size={13} />
      <input type="search" bind:value={search} placeholder="Search games" aria-label="Search games" />
    </div>
    {#if gamesError}
      <p class="hint small" role="alert">{gamesError}</p>
      <button class="plain strong" onclick={loadGames}>Try again</button>
    {:else if games === null}
      <p class="row small muted"><Spinner label="Loading games" /> Loading games…</p>
    {:else}
      <ul class="game-list">
        {#each filtered as title (title)}
          <li><button class="plain game" class:on={title === game} aria-current={title === game ? "true" : undefined}
            onclick={() => choose(title)}>{title}</button></li>
        {/each}
        {#if filtered.length === 0}<li class="small muted none">No game matches “{search}”.</li>{/if}
      </ul>
    {/if}
  </nav>
  <section class="main" aria-labelledby="file-heading">
    <header class="head">
      <button class="plain back" onclick={onDone}><Icon name="chevronLeft" size={12} /> Home</button>
      <h1 id="file-heading" class="rounded">Make your player file</h1>
      <p class="small muted">The host of a game asks each player for one of these. It tells Archipelago which game you're playing and how you'd like it set up.</p>
    </header>
    {#if game}
      <div class="form">
        <div class="card block">
          <label class="block-title" for="player-name">Player name</label>
          <input id="player-name" class="field name" bind:value={name} placeholder="e.g. Bridge" autocomplete="off"
          oninput={() => (copied = false)} />
          <p class="tiny muted">How you'll appear to the other players, and what you'll type to join. Up to 16 characters, and everyone in the game needs a different name.</p>
          {#if name && nameProblem}<p class="tiny hint">{nameProblem}</p>{/if}
        </div>
        <div class="card block options">
          <div>
            <h2 class="block-title">Game options</h2>
            <p class="tiny muted">Everything starts at {game}'s usual settings. Change only what your group agreed on.</p>
          </div>
          {#if optionsError}
            <p class="small hint">{optionsError}</p>
          {:else if layout && layout.game === game}
            {#each layout.common as o (o.key)}{@render optionRow(o)}{/each}
            {#if layout.more.length}
              <details bind:open={showMore}>
                <summary>More options ({moreCount})</summary>
                {#each layout.more as group (group.name)}
                  <h3 class="group">{group.name.toUpperCase()}</h3>
                  {#each group.options as o (o.key)}{@render optionRow(o)}{/each}
                {/each}
              </details>
            {/if}
          {:else}
            <p class="row small muted"><Spinner label="Loading options" /> Loading options…</p>
          {/if}
        </div>
      </div>
      <footer class="footer">
        <p class="status small">
          {#if problem}<span class="hint">{problem}</span>
          {:else if copied}<span class="muted">Copied. Paste it to your host.</span>
          {:else if savedTo}<span class="muted">Saved to {tilde(savedTo)}. Send it to your host.</span>{/if}
        </p>
        {#if busy}<Spinner label="Saving" />{/if}
        {#if savedTo}<button class="plain" onclick={() => savedTo && shell.showInFolder(savedTo)}>Show in folder</button>{/if}
        <button class="plain" disabled={!canMake} onclick={copy}>Copy</button>
        <button class="accent-button" disabled={!canMake} onclick={save} aria-label="Save">Save…</button>
      </footer>
    {:else}
      <p class="placeholder">Pick your game from the list to start.</p>
    {/if}
  </section>
</div>

<style>
  .player-file { flex: 1; min-height: 0; display: flex; }
  .games { flex: none; width: 250px; padding: 14px; display: flex; flex-direction: column; gap: 10px; border-right: 1px solid var(--separator); min-height: 0; }
  h2 { font-size: 15px; }
  .search { display: flex; align-items: center; gap: 6px; padding: 6px 10px; color: var(--muted);
    background: var(--panel); border: 1px solid var(--separator); border-radius: 8px; }
  .search input { flex: 1; min-width: 0; border: 0; background: none; outline: none; color: var(--text); font-size: 13px; }
  .search:has(:focus-visible) { outline: 2px solid var(--focus); outline-offset: 2px; }
  .game-list { list-style: none; margin: 0; padding: 0; overflow-y: auto; display: flex; flex-direction: column; gap: 1px; }
  .game { width: 100%; padding: 6px 10px; border-radius: 8px; font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .game.on { background: var(--sidebar-selection); color: var(--sidebar-text); font-weight: 600; }
  .none { padding: 6px 0; }
  .main { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .head { padding: 16px 22px; display: flex; flex-direction: column; gap: 3px; align-items: flex-start; border-bottom: 1px solid var(--separator); }
  .head .back { margin-bottom: 6px; }
  h1 { font-size: 19px; }
  .placeholder { flex: 1; display: grid; place-items: center; font-size: 13px; color: var(--muted); }
  .form { flex: 1; overflow-y: auto; padding: 22px; display: flex; flex-direction: column; gap: 14px; }
  .form > * { width: 100%; max-width: 640px; margin: 0 auto; }
  .block { padding: 16px; display: flex; flex-direction: column; gap: 6px; }
  .options { gap: 10px; }
  .block-title { font-size: 13px; font-weight: 600; }
  .name { max-width: 260px; }
  .small { font-size: 12px; }
  .tiny { font-size: 11px; }
  .row { display: flex; align-items: center; gap: 8px; }
  .strong { font-size: 12px; font-weight: 600; color: var(--accent-text); align-self: flex-start; }
  .option { display: flex; flex-wrap: wrap; align-items: center; gap: 12px; padding: 2px 0; }
  .option-text { flex: 1; min-width: 0; }
  .option-name { font-size: 13px; }
  .option-summary { font-size: 11px; color: var(--muted); margin-top: 2px; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .compact { width: auto; padding: 4px 8px; background: var(--panel); }
  .range { display: flex; align-items: center; gap: 6px; }
  .number { width: 72px; padding: 4px 8px; text-align: right; background: var(--panel); }
  .text { width: 160px; padding: 4px 8px; background: var(--panel); }
  .bounds { font-size: 11px; color: var(--muted); font-variant-numeric: tabular-nums; }
  details { display: flex; flex-direction: column; gap: 10px; }
  details[open] > .option { margin-top: 10px; }
  summary { font-size: 12px; font-weight: 500; color: var(--accent-text); cursor: pointer; }
  .group { margin: 16px 0 0; font-size: 11px; font-weight: 500; letter-spacing: 0.6px; color: var(--muted); }
  .switch {
    appearance: none; width: 32px; height: 18px; border-radius: 9px; background: var(--track); position: relative;
    cursor: pointer; flex: none; margin: 0; border: 1px solid var(--separator);
  }
  .switch::after { content: ""; position: absolute; top: 1px; left: 1px; width: 14px; height: 14px; border-radius: 50%; background: #fff; box-shadow: 0 1px 1px var(--shadow); transition: left 0.15s; }
  .switch:checked { background: var(--accent); border-color: var(--accent); }
  .switch:checked::after { left: 15px; }
  .footer { flex: none; display: flex; align-items: center; gap: 10px; padding: 12px 22px; background: var(--title-bar); border-top: 1px solid var(--separator); }
  .status { flex: 1; min-width: 0; }
  .footer > .plain:disabled { opacity: 0.45; cursor: default; }
</style>
