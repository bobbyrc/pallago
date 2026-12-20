<script lang="ts">
  // library-frontend: the drawer's view of one game: its cover, what to do next, and the ROM file it matched.
  import type { ChangedWorld, Cover, CoverSource, InstalledWorld, LibraryGame, RecipeGame } from "./api";
  import ChangedNotice from "./ChangedNotice.svelte";
  import CoverArt from "./CoverArt.svelte";
  import Pill from "./Pill.svelte";
  import Spinner from "./Spinner.svelte";
  import { type CommunityGame, type Entry, fileName, nameOf, platformInfo, suffixOf, where } from "./platforms";
  import type { Pick } from "./routing";

  let { entry, load, onplay, onchoosepatch, onaddfolder, onrecipe, onsolo, onfriends, oninvited, onchoosefolder, folderError,
    onopensite, oninstall, onremove, busy = null, removing = false, problem = "", changed = null, onanyway }: {
    entry: Entry;
    load: (game: string) => Promise<Cover | null>;
    onplay: (g: LibraryGame) => void;
    onchoosepatch: (g: LibraryGame) => void;
    onaddfolder: () => void;
    onrecipe: (id: string) => void;
    // library-home:
    onsolo: (pick: Pick) => void;
    onfriends: (pick: Pick) => void;
    oninvited: () => void;
    onchoosefolder: (r: RecipeGame) => void;
    folderError: string;
    // finished-rom: opens the website that makes this game's ROM; only on the button press.
    onopensite: (url: string) => void;
    // community-library: Install and Update ask for the confirmation first; `busy` is the game being installed,
    // `problem` the last install's or removal's error for this game.
    oninstall?: (c: CommunityGame) => void;
    onremove?: (w: InstalledWorld) => void;
    busy?: string | null;
    removing?: boolean;
    problem?: string;
    // changed-world: the last install found this game's newest file changed after it was listed.
    changed?: ChangedWorld | null;
    onanyway?: (c: ChangedWorld) => void;
  } = $props();
  let shown = $state(false);   // the cover is a real image, so its credit shows
  let source = $state<CoverSource | null>(null);   // where that cover came from, for the credit
  const credit: Record<CoverSource, string> = { libretro: "Box art: libretro-thumbnails", steam: "Art: Steam", igdb: "Cover: IGDB" };
  const g = $derived(entry.rom);
  const r = $derived(entry.recipe);
  const c = $derived(entry.community);
  // community-library: a download size in plain units.
  const size = (bytes: number) => (bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`);
  // A traceback ends with the exception itself; a plain sentence is one line.
  const lastLine = (text: string) => text.split("\n").filter(Boolean).at(-1) ?? text;
</script>

<div class="detail">
  <div class="big"><CoverArt name={entry.name} title={entry.title} platform={entry.platform} {load} bind:shown bind:source /></div>
  {#if shown && source}<p class="credit">{credit[source]}</p>{/if}
  <h2 class="rounded">{entry.title}</h2>
  {#if entry.description}<p class="description">{entry.description}</p>{/if}
  {#if c}
    {@const l = c.listed}
    {@const w = c.installed}
    {#if l?.authors.length}<p class="platform muted">By {l.authors.join(", ")}</p>{/if}
    <p class="platform muted">{[`Version ${w?.version ?? l?.version ?? "unknown"}`, l && !w ? size(l.size) : "", w ? "" : `From ${l?.repo} on GitHub`].filter(Boolean).join(" · ")}</p>
    {#if w?.unchecked}<p class="platform muted">Not checked against the community list: installed anyway after its file was changed.</p>{/if}
  {:else}
    <p class="platform muted">{platformInfo(entry.platform).label}</p>
  {/if}
  {#if entry.steam}<p class="platform muted" title={entry.steam}>Installed on Steam</p>{/if}
  <Pill text={entry.status.text} style={entry.status.kind === "ready" ? "accent" : "muted"} />

  <div class="next">
    {#if c}
      <!-- community-library: install, update and remove, with progress and errors in place. -->
      {@const w = c.installed}
      {#if busy === entry.title || busy === c.listed?.game}
        <p class="busy" aria-live="polite"><Spinner label="Installing" /> Installing {busy}…</p>
      {:else if !w && c.listed}
        <p>Other players wrote this game's code. It runs on this computer with your permissions, so install only games from people you trust.</p>
        <button class="accent-button" disabled={busy !== null} onclick={() => oninstall?.(c)}>Install</button>
        {#if busy}<p class="muted">pallago is installing {busy}. You can install this one when it's done.</p>{/if}
      {:else if w}
        {#if w.error}
          <p class="hint" role="alert">Archipelago couldn't load it: {lastLine(w.error)}</p>
        {:else}
          <p>pallago can't set this game up yet. You can still join a room for it and track it here.</p>
          <button class="plain link" onclick={oninvited}>I was invited</button>
        {/if}
        <div class="row">
          {#if w.update && w.listId}
            <button class="accent-button" disabled={busy !== null || removing} onclick={() => oninstall?.(c)}>Update to {w.update}</button>
          {/if}
          <button class="plain link" disabled={busy !== null || removing} onclick={() => onremove?.(w)}>{removing ? "Removing…" : "Remove"}</button>
        </div>
      {/if}
      {@const mine = changed && changed.id === (c.listed?.id ?? w?.listId) ? changed : null}
      {#if problem && problem !== mine?.message}<p class="hint small" role="alert">{problem}</p>{/if}
      {#if mine && onanyway}<ChangedNotice changed={mine} disabled={busy !== null} onanyway={() => onanyway(mine)} />{/if}
    {:else if g}
      {#if g.finishedRom}
        <!-- finished-rom: the ROM is made on a website; the player plays it here once they have it. -->
        {@const site = g.finishedRom}
        <p>{site.about}</p>
        <button class="second wide" onclick={() => onopensite(site.site)}>Open {site.siteName}</button>
        <div class="plays">
          <button class="accent-button wide" onclick={() => onsolo({ game: g.name, recipe: null })}>Play by myself</button>
          <button class="second wide" onclick={() => onfriends({ game: g.name, recipe: null })}>Play with friends</button>
        </div>
        <button class="plain link" onclick={oninvited}>I was invited</button>
      {:else if g.playReady}
        <!-- library-home: -->
        <div class="plays">
          <button class="accent-button wide" onclick={() => onsolo({ game: g.name, recipe: null })}>Play by myself</button>
          <button class="second wide" onclick={() => onfriends({ game: g.name, recipe: null })}>Play with friends</button>
        </div>
        <!-- library-home: experienced players' patch files stay out of the newcomer's way. -->
        <details class="more">
          <summary>Other ways to play</summary>
          <div class="more-body">
            {#if g.patch}
              <p class="patch"><span class="patch-name" title={g.patch}>Patch: {fileName(g.patch)}</span></p>
              <button class="plain link" onclick={() => onplay(g)}>Play this patch</button>
            {/if}
            <button class="plain link" onclick={() => onchoosepatch(g)}>Play a patch file…</button>
          </div>
        </details>
      {:else if !g.playSupported}
        <p>pallago can't set this game up yet. You can still join a room for it and track it here.</p>
        <button class="plain link" onclick={oninvited}>I was invited</button>
      {:else if !g.checkable}
        <p>Archipelago knows no checksum for this game's ROM, so pallago can't tell which file it is.</p>
      {:else if g.parts.length}
        <!-- smz3: -->
        <p>pallago builds this game from your ROMs of {g.parts.map((p) => p.label).join(" and ")}. Add the folders you keep them in; pallago only reads them.</p>
        <button class="accent-button" onclick={onaddfolder}>Add a ROM folder…</button>
      {:else}
        <!-- library-home: -->
        <p>pallago needs your ROM of this game. Add the folder you keep it in; pallago only reads it.</p>
        <button class="accent-button" onclick={onaddfolder}>Add a ROM folder…</button>
        <p class="muted">Then you can play it by yourself or with friends.</p>
      {/if}
    {:else if r}
      {@const s = r.status}
      {#if s.kind === "ready" || s.kind === "found" || s.kind === "setUpAgain"}
        <!-- library-home: -->
        <div class="plays">
          <button class="accent-button wide" onclick={() => onsolo({ game: r.game, recipe: r.id })}>Play by myself</button>
          <button class="second wide" onclick={() => onfriends({ game: r.game, recipe: r.id })}>Play with friends</button>
        </div>
        {#if s.kind !== "ready"}<p class="muted">pallago adds Archipelago to it when you start, after asking you.</p>{/if}
        <button class="plain link" aria-label="Setup details for {r.game}" onclick={() => onrecipe(r.id)}>Setup details…</button>
      {:else if s.kind === "notFound"}
        <p>Install it in Steam first, then come back.</p>
        <button class="plain link" onclick={() => onchoosefolder(r)}>Choose its folder…</button>
        <!-- library-home: keeps the PC game setup screen reachable from here, as before. -->
        <button class="plain link" aria-label="Setup details for {r.game}" onclick={() => onrecipe(r.id)}>Setup details…</button>
        {#if folderError}<p class="hint small" role="alert">{folderError}</p>{/if}
      {:else if s.kind === "mismatch"}
        <p>{s.message}</p>
        <button class="plain link" aria-label="Details for {r.game}" onclick={() => onrecipe(r.id)}>Details…</button>
      {:else}
        <p>pallago can't set this game up on this computer yet.</p>
      {/if}
    {/if}
  </div>

  {#if g?.parts.length}
    <!-- smz3: each ROM the game is built from, found or missing. -->
    <h3 class="label caps">ROMs</h3>
    {#each g.parts as part (part.label)}
      <p class="file-name">{part.label}</p>
      {#if part.rom}
        <p class="where">{where(part.rom)}{part.rom.note ? ` · ${part.rom.note}` : ""}</p>
      {:else}
        <p class="missing">Missing</p>
      {/if}
    {/each}
  {:else if g?.rom}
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
  .description { margin: 0; line-height: 1.45; user-select: text; }
  h2 { font-size: 17px; line-height: 1.25; overflow-wrap: anywhere; }
  .next { display: flex; flex-direction: column; align-items: flex-start; align-self: stretch; gap: 8px; line-height: 1.4; }
  .next p { margin: 0; }
  /* library-home: */
  .plays { display: flex; flex-direction: column; gap: 8px; align-self: stretch; }
  .wide { width: 100%; padding: 8px 14px; font-size: 13px; }
  .hint { color: var(--hint); }
  .small { font-size: 12px; }
  .more { font-size: 12px; }
  .more summary { cursor: pointer; color: var(--muted); }
  .more-body { display: flex; flex-direction: column; gap: 6px; align-items: flex-start; margin-top: 6px; }
  .patch { max-width: 100%; }
  .patch-name { display: block; max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .link { font-size: 12px; color: var(--accent-text); }
  .link:hover:not(:disabled) { text-decoration: underline; text-underline-offset: 2px; }
  .caps { letter-spacing: 0.6px; }
  /* community-library: */
  .row { display: flex; align-items: center; gap: 14px; }
  .busy { display: inline-flex; align-items: center; gap: 6px; color: var(--muted); }
  .link:disabled { opacity: 0.45; cursor: default; }
  .file-name { font-size: 13px; font-weight: 600; overflow-wrap: anywhere; }
  .file-suffix { font-size: 12px; color: var(--muted); }
  .missing { font-size: 12px; color: var(--hint); }
  .where { font-size: 11px; color: var(--muted); overflow-wrap: anywhere; user-select: text; }
</style>
