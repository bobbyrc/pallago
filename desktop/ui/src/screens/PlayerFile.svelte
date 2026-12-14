<script lang="ts">
  import { onMount, untrack } from "svelte";
  import type { Backend, JsonValue, OptionsLayout, Shell } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
  import OptionsEditor from "../lib/OptionsEditor.svelte";
  import { valuesOf } from "../lib/options";
  import Spinner from "../lib/Spinner.svelte";
  import Tile from "../lib/Tile.svelte";
  import { fade } from "svelte/transition";
  import { ms, shake, BASE } from "../lib/motion";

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
  // polish-setup: a new problem shakes the Save button once.
  let saveButton = $state<HTMLElement>();
  $effect(() => { if (problem) shake(untrack(() => saveButton)); });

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

  async function copy() {
    if (!canMake || !layout || !game) return;
    const forGame = game, forName = name;
    const values = valuesOf(layout, changes);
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
    const values = valuesOf(layout, changes);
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

<div class="player-file pair-player-file">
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
      <div class="title-row">
        <Tile size={36} radius={11}><Icon name="doc" size={15} /></Tile>
        <h1 id="file-heading" class="rounded">Make your player file</h1>
      </div>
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
            <div class="editor" in:fade={{ duration: ms(BASE) }}>
              <OptionsEditor {layout} bind:changes bind:moreOpen={showMore} onedit={() => (copied = false)} />
            </div>
          {:else}
            <p class="row small muted"><Spinner label="Loading options" /> Loading options…</p>
          {/if}
        </div>
      </div>
      <footer class="footer">
        <p class="status small">
          {#if problem}<span class="hint" in:fade={{ duration: ms(BASE) }}>{problem}</span>
          {:else if copied}<span class="muted" in:fade={{ duration: ms(BASE) }}>Copied. Paste it to your host.</span>
          {:else if savedTo}<span class="muted" in:fade={{ duration: ms(BASE) }}>Saved to {tilde(savedTo)}. Send it to your host.</span>{/if}
        </p>
        {#if busy}<Spinner label="Saving" />{/if}
        {#if savedTo}<button class="plain" onclick={() => savedTo && shell.showInFolder(savedTo)}>Show in folder</button>{/if}
        <button class="plain" disabled={!canMake} onclick={copy}>Copy</button>
        <button class="accent-button" bind:this={saveButton} disabled={!canMake} onclick={save} aria-label="Save">Save…</button>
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
  .game.on { background: var(--sidebar-selection); color: var(--sidebar-text); font-weight: 600; box-shadow: inset 3px 0 0 var(--c2); }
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
  .footer { flex: none; display: flex; align-items: center; gap: 10px; padding: 12px 22px; background: var(--title-bar); border-top: 1px solid var(--separator); }
  .status { flex: 1; min-width: 0; }
  .footer > .plain:disabled { opacity: 0.45; cursor: default; }
  .head { background: linear-gradient(120deg, color-mix(in srgb, var(--c) 9%, transparent), transparent 55%); }
  .title-row { display: flex; align-items: center; gap: 10px; }
  .editor { display: flex; flex-direction: column; gap: 10px; }
  .search { transition: border-color var(--dur-base) var(--ease-out), box-shadow var(--dur-base) var(--ease-out); }
  .search:hover { border-color: color-mix(in srgb, var(--accent) 45%, var(--separator)); }
  .search:focus-within { border-color: var(--accent); box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 18%, transparent); }
  .game { transition: background-color var(--dur-base) var(--ease-out), transform var(--dur-fast) var(--ease-out); }
  .game:hover:not(.on) { background: color-mix(in srgb, var(--text) 6%, transparent); }
  .back, .footer > .plain { transition: color var(--dur-base) var(--ease-out), transform var(--dur-fast) var(--ease-out); }
  .back:hover { color: var(--text); }
  .footer > .plain:hover:not(:disabled) { color: var(--accent-text); }
  .strong:hover { text-decoration: underline; text-underline-offset: 2px; }
</style>
