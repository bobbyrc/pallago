<script lang="ts">
  // library-frontend: the ROM folder list, shown in the Library's drawer. Same rows and copy as before the redesign.
  import type { LibraryView } from "./api";
  import Spinner from "./Spinner.svelte";
  import { scanCounts } from "./scan";
  import { fileName, nameOf, suffixOf, where } from "./platforms";

  let { view, onadd, onremove, onrescan }: {
    view: LibraryView; onadd: () => void; onremove: (folder: string) => void; onrescan: () => void;
  } = $props();

  const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;
  // smz3: a ROM built from others (SMZ3's) is no file of the player's, so it isn't counted.
  const found = $derived(view.games.filter((g) => g.rom && !g.parts.length).length);
  const summary = $derived(
    `Found ${plural(found, "ROM")}` + (view.unrecognisedCount ? ` · ${plural(view.unrecognisedCount, "unrecognised file")}` : ""));
</script>

<h2 class="rounded">ROM folders</h2>
<p class="note muted">pallago only reads these folders: it never changes, moves or copies a file.</p>
{#if view.folders.length === 0}
  <p class="note muted">No folders yet.</p>
{:else}
  <ul class="list">
    {#each view.folders as folder (folder)}
      <li class="row">
        <span class="path" title={folder}>{folder}</span>
        <button class="plain muted" onclick={() => onremove(folder)} aria-label="Remove {folder}">Remove</button>
      </li>
    {/each}
  </ul>
{/if}
<div class="row">
  <button class="accent-button" onclick={onadd}>Add folder…</button>
  {#if view.folders.length > 0}
    <button class="plain" onclick={onrescan} disabled={view.scanning}>Rescan</button>
  {/if}
</div>
<p class="status" aria-live="polite">
  {#if view.scanning}<Spinner label="Scanning" /> Looking for ROMs…{#if view.scanTotal > 0}{" "}<span aria-hidden="true">{scanCounts(view)}</span>{/if}{:else if view.folders.length > 0}{summary}{/if}
</p>

{#if view.unrecognisedCount > 0}
  <h2 class="label caps">UNRECOGNISED FILES</h2>
  <p class="note muted">These don't match any game's ROM. They may be a different version, region or revision.</p>
  <ul class="list">
    {#each view.unrecognised as file, i (i)}
      <li class="row">
        <div class="source" title={where(file)}>
          <span class="source-name">{nameOf(file)}</span>{#if suffixOf(file)}<span class="source-suffix">&nbsp;{suffixOf(file)}</span>{/if}
        </div>
      </li>
    {/each}
    {#if view.unrecognisedCount > view.unrecognised.length}
      <li class="row muted">and {view.unrecognisedCount - view.unrecognised.length} more</li>
    {/if}
  </ul>
{/if}

<style>
  h2 { font-size: 17px; }
  .caps { font-size: 11px; letter-spacing: 0.6px; }
  .note { font-size: 12px; margin: 0; }
  .row { display: flex; align-items: center; gap: 10px; font-size: 13px; }
  .status { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted); margin: 0; }
  ul.list {
    list-style: none; margin: 0; padding: 0;
    background: var(--window); border: 1px solid var(--separator); border-radius: 8px; overflow: hidden;
  }
  .list > li { padding: 8px 12px; }
  .list > li + li { border-top: 1px solid var(--separator); }
  .path { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .source { display: flex; min-width: 0; font-size: 12px; }
  .source-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .source-suffix { flex: none; white-space: nowrap; }
  .plain:not(:disabled):hover { text-decoration: underline; text-underline-offset: 2px; }
  .plain.muted:hover:not(:disabled) { color: var(--hint); }
  .plain:disabled { opacity: 0.45; cursor: default; }
</style>
