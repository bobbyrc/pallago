<script lang="ts">
  // library-frontend: the drawer's view of one game: its cover, what to do next, and the ROM file it matched.
  import type { LibraryGame } from "./api";
  import CoverArt from "./CoverArt.svelte";
  import Pill from "./Pill.svelte";
  import { type Entry, fileName, nameOf, platformInfo, suffixOf, where } from "./platforms";

  let { entry, load, onplay, onchoosepatch, onaddfolder, onrecipe }: {
    entry: Entry;
    load: (game: string) => Promise<string | null>;
    onplay: (g: LibraryGame) => void;
    onchoosepatch: (g: LibraryGame) => void;
    onaddfolder: () => void;
    onrecipe: (id: string) => void;
  } = $props();
  let shown = $state(false);   // the cover is a real image, so its credit shows
  const g = $derived(entry.rom);
  const r = $derived(entry.recipe);
</script>

<div class="detail">
  <div class="big"><CoverArt name={entry.name} platform={entry.platform} {load} bind:shown /></div>
  {#if shown}<p class="credit">{g ? "Box art: libretro-thumbnails" : "Art: Steam"}</p>{/if}
  <h2 class="rounded">{entry.name}</h2>
  <p class="platform muted">{platformInfo(entry.platform).label}</p>
  <Pill text={entry.status.text} style={entry.status.kind === "ready" ? "accent" : "muted"} />

  <div class="next">
    {#if g}
      {#if g.playReady}
        <button class="accent-button" aria-label="Play {g.name}" onclick={() => onplay(g)}>Play</button>
        {#if g.patch}
          <p class="patch"><span class="patch-name" title={g.patch}>Patch: {fileName(g.patch)}</span></p>
          <button class="plain link" onclick={() => onchoosepatch(g)}>Choose another patch…</button>
        {:else}
          <p class="muted">pallago asks for the patch file Archipelago made for you.</p>
        {/if}
      {:else if !g.playSupported}
        <p>pallago can't start this game yet.</p>
      {:else if !g.checkable}
        <p>Archipelago knows no checksum for this game's ROM, so pallago can't tell which file it is.</p>
      {:else}
        <p>Add the folder with its ROM.</p>
        <button class="accent-button" onclick={onaddfolder}>Add folder…</button>
      {/if}
    {:else if r}
      {@const s = r.status}
      {#if s.kind === "ready"}
        <button class="accent-button" aria-label="Play {r.game}" onclick={() => onrecipe(r.id)}>Play</button>
      {:else if s.kind === "notFound"}
        <p>Install it in Steam first, then come back.</p>
        <button class="plain link" aria-label="Set up {r.game}" onclick={() => onrecipe(r.id)}>Set up…</button>
      {:else if s.kind === "found"}
        <p>pallago found it. Set it up to add Archipelago to it.</p>
        <button class="accent-button" aria-label="Set up {r.game}" onclick={() => onrecipe(r.id)}>Set up…</button>
      {:else if s.kind === "setUpAgain"}
        <p>Something pallago set up is missing, perhaps after a game update.</p>
        <button class="accent-button" aria-label="Set up {r.game}" onclick={() => onrecipe(r.id)}>Set up…</button>
      {:else if s.kind === "mismatch"}
        <p>{s.message}</p>
        <button class="plain link" aria-label="Details for {r.game}" onclick={() => onrecipe(r.id)}>Details…</button>
      {:else}
        <p>pallago can't set this game up on this computer yet.</p>
      {/if}
    {/if}
  </div>

  {#if g?.rom}
    <h3 class="label caps">ROM</h3>
    <p class="file-name">{nameOf(g.rom)}</p>
    {#if suffixOf(g.rom)}<p class="file-suffix">{suffixOf(g.rom)}</p>{/if}
    <p class="where">{where(g.rom)}</p>
  {/if}
</div>

<style>
  .detail { display: flex; flex-direction: column; align-items: flex-start; gap: 10px; font-size: 13px; }
  .big { width: 150px; }
  .credit { font-size: 11px; color: var(--muted); }
  .platform { font-size: 12px; }
  h2 { font-size: 17px; line-height: 1.25; overflow-wrap: anywhere; }
  .next { display: flex; flex-direction: column; align-items: flex-start; gap: 8px; line-height: 1.4; }
  .next p { margin: 0; }
  .patch { max-width: 100%; }
  .patch-name { display: block; max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .link { font-size: 12px; color: var(--accent-text); }
  .link:hover:not(:disabled) { text-decoration: underline; text-underline-offset: 2px; }
  .caps { letter-spacing: 0.6px; }
  .file-name { font-size: 13px; font-weight: 600; overflow-wrap: anywhere; }
  .file-suffix { font-size: 12px; color: var(--muted); }
  .where { font-size: 11px; color: var(--muted); overflow-wrap: anywhere; user-select: text; }
</style>
