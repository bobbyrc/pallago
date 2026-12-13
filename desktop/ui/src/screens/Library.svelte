<script lang="ts">
  import { onMount } from "svelte";
  import type { Backend, LibraryFile, LibraryGame, LibraryView, Shell } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
  import Pill from "../lib/Pill.svelte";
  import Spinner from "../lib/Spinner.svelte";
  import Tile from "../lib/Tile.svelte";

  // Every game Archipelago patches a ROM for, and which ROMs Pallago found in the player's folders.
  let { backend, shell, onPlay, onDone, onCommunity }: {
    backend: Backend; shell: Shell;
    onPlay: (patch: string) => void;   // opens Play with this patch file
    onDone: () => void;
    // community:
    onCommunity: () => void;   // opens Community games
  } = $props();

  let view = $state<LibraryView>({ folders: [], scanning: false, games: [], error: null, unrecognised: [], unrecognisedCount: 0 });
  let seen = false;   // a snapshot event arrived, so the first library() reply is older

  onMount(() => {
    const stop = backend.onEvent((e) => { if (e.kind === "library") { seen = true; view = e.value; } });
    backend.library().then((v) => { if (!seen) view = v; });
    void backend.libraryRescan();
    return stop;
  });

  async function addFolder() {
    const picked = await shell.pickFolder("Choose a folder with your ROMs");
    if (picked) await backend.libraryAddFolder(picked);
  }

  async function choosePatch(game: LibraryGame) {
    const endings = game.patchFileEndings.map((e) => e.replace(/^\./, ""));
    const picked = await shell.pickFiles(`Choose your ${game.name} patch file`, endings, false);
    if (picked?.[0]) onPlay(picked[0]);
  }

  const play = (game: LibraryGame) => (game.patch ? onPlay(game.patch) : choosePatch(game));
  const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;
  /** The ROM's own name, then what to add: "in SNES.zip · header removed". */
  const nameOf = (file: LibraryFile) => file.entry ?? fileName(file.path);
  const suffixOf = (file: LibraryFile) =>
    [file.entry ? `in ${fileName(file.path)}` : "", file.note ?? ""].filter(Boolean).join(" · ");
  const where = (file: LibraryFile) => (file.entry ? `${file.path} › ${file.entry}` : file.path);
  const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;
  const found = $derived(view.games.filter((g) => g.rom).length);
  // Play ready first, then other found ROMs, then no ROM, then ROMs that can't be checked.
  // The list arrives alphabetical and sort is stable, so each group stays alphabetical.
  const rank = (g: LibraryGame) => (g.playReady ? 0 : g.rom ? 1 : g.checkable ? 2 : 3);
  const games = $derived([...view.games].sort((a, b) => rank(a) - rank(b)));
  const summary = $derived(
    `Found ${plural(found, "ROM")}` + (view.unrecognisedCount ? ` · ${plural(view.unrecognisedCount, "unrecognised file")}` : ""));
</script>

{#snippet source(file: LibraryFile, kind: string)}
  <div class="source {kind}" title={where(file)}>
    <span class="source-name">{nameOf(file)}</span>{#if suffixOf(file)}<span class="source-suffix">&nbsp;{suffixOf(file)}</span>{/if}
  </div>
{/snippet}

<div class="scroll">
  <section class="library card">
    <button class="plain back" onclick={onDone}><Icon name="chevronLeft" size={12} /> Home</button>
    <div class="header">
      <Tile size={40} />
      <div>
        <h1 class="rounded">Library</h1>
        <p class="subtitle">Every game Archipelago patches a ROM for, and whether you can play it.</p>
      </div>
      <button class="plain community-link" onclick={onCommunity}>Community games…</button>
    </div>

    <div class="stack">
      <h2 class="label caps">ROM FOLDERS</h2>
      {#if view.folders.length === 0}
        <p class="note muted">Add the folders where you keep your ROMs. Pallago only reads them: it never changes, moves or copies a file.</p>
      {:else}
        <ul class="list">
          {#each view.folders as folder (folder)}
            <li class="row">
              <span class="path" title={folder}>{folder}</span>
              <button class="plain muted" onclick={() => backend.libraryRemoveFolder(folder)} aria-label="Remove {folder}">Remove</button>
            </li>
          {/each}
        </ul>
      {/if}
      <div class="row">
        <button class="accent-button" onclick={addFolder}>Add folder…</button>
        {#if view.folders.length > 0}
          <button class="plain" onclick={() => backend.libraryRescan()} disabled={view.scanning}>Rescan</button>
        {/if}
        <span class="status" aria-live="polite">
          {#if view.scanning}<Spinner label="Scanning" /> Looking for ROMs…{:else if view.folders.length > 0}{summary}{/if}
        </span>
      </div>
    </div>

    <div class="stack">
      <h2 class="label caps">GAMES</h2>
      {#if view.error}
        <p class="note hint" role="alert">{view.error}</p>
      {:else if view.games.length === 0}
        <p class="note muted">{view.scanning ? "Getting the list of games…" : "No games yet."}</p>
      {:else}
        <ul class="list">
          {#each games as game (game.name)}
            <li class="game">
              <div class="who">
                <div class="name">{game.name}</div>
                {#if game.rom}{@render source(game.rom, "detail")}{/if}
                {#if !game.playSupported}<div class="detail">Play not supported yet</div>{/if}
                {#if game.playReady && game.patch}
                  <div class="detail patch">
                    <span class="patch-name" title={game.patch}>Patch: {fileName(game.patch)}</span>
                    <button class="plain link" onclick={() => choosePatch(game)}>Choose another patch…</button>
                  </div>
                {/if}
              </div>
              <div class="pills">
                <Pill text={game.rom ? "ROM found" : game.checkable ? "No ROM" : "ROM can't be checked"} style={game.rom ? "accent" : "muted"} />
                {#if game.playReady}<Pill text="Play ready" />{/if}
              </div>
              {#if game.playReady}
                <button class="accent-button" onclick={() => play(game)} aria-label="Play {game.name}">Play</button>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </div>

    {#if view.unrecognisedCount > 0}
      <div class="stack">
        <h2 class="label caps">UNRECOGNISED FILES</h2>
        <p class="note muted">These don't match any game's ROM. They may be a different version, region or revision.</p>
        <ul class="list">
          {#each view.unrecognised as file, i (i)}
            <li class="row">{@render source(file, "path")}</li>
          {/each}
          {#if view.unrecognisedCount > view.unrecognised.length}
            <li class="row muted">and {view.unrecognisedCount - view.unrecognised.length} more</li>
          {/if}
        </ul>
      </div>
    {/if}
  </section>
</div>

<style>
  .scroll { flex: 1; padding: 24px 0; display: flex; justify-content: center; align-items: flex-start; }
  .library { width: 560px; padding: 24px; display: flex; flex-direction: column; gap: 18px; }
  .library > .back { align-self: flex-start; }
  .header { display: flex; align-items: center; gap: 12px; }
  h1 { font-size: 17px; }
  .subtitle { font-size: 12px; color: var(--muted); margin-top: 2px; }
  .caps { letter-spacing: 0.6px; }
  .stack { display: flex; flex-direction: column; gap: 8px; }
  .row { display: flex; align-items: center; gap: 10px; font-size: 13px; }
  .note { font-size: 12px; }
  .status { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted); }
  ul.list {
    list-style: none; margin: 0; padding: 0;
    background: var(--window); border: 1px solid var(--separator); border-radius: 8px;
  }
  .list > li { padding: 8px 12px; }
  .list > li + li { border-top: 1px solid var(--separator); }
  .path { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .game { display: flex; align-items: center; gap: 10px; }
  .who { flex: 1; min-width: 0; }
  .name { font-size: 13px; font-weight: 600; }
  .detail { font-size: 11px; color: var(--muted); margin-top: 2px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .pills { display: flex; flex-direction: column; align-items: flex-end; gap: 4px; }
  .patch { display: flex; gap: 8px; }
  .source { display: flex; min-width: 0; }
  .source-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .source-suffix { flex: none; white-space: nowrap; }
  .patch-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .community-link { margin-left: auto; flex: none; font-size: 12px; color: var(--accent-text); }
  .link { flex: none; font-size: 11px; color: var(--accent-text); padding: 0; }
</style>
