<script lang="ts">
  import { onMount, tick } from "svelte";
  import type { Backend, LibraryGame, LibraryView, Platform, RecipeGame, RecipeStatus, Shell } from "../lib/api";
  import { artLoader } from "../lib/art";
  import GameCard from "../lib/GameCard.svelte";
  import GameDetail from "../lib/GameDetail.svelte";
  import GameDrawer from "../lib/GameDrawer.svelte";
  import Icon from "../lib/Icon.svelte";
  import RomFolders from "../lib/RomFolders.svelte";
  import Segmented from "../lib/Segmented.svelte";
  import Spinner from "../lib/Spinner.svelte";
  import Tile from "../lib/Tile.svelte";
  import { type Entry, PLATFORMS, type Status } from "../lib/platforms";

  // Every game Archipelago patches a ROM for, and which ROMs Pallago found in the player's folders.
  let { backend, shell, onPlay, onDone, onCommunity, onRecipe }: {
    backend: Backend; shell: Shell;
    onPlay: (patch: string) => void;   // opens Play with this patch file
    onDone: () => void;
    // community:
    onCommunity: () => void;   // opens Community games
    // recipes:
    onRecipe: (id: string) => void;   // opens the set-up checklist for this PC game
  } = $props();

  let view = $state<LibraryView>({ folders: [], scanning: false, games: [], error: null, unrecognised: [], unrecognisedCount: 0 });
  let seen = false;   // a snapshot event arrived, so the first library() reply is older
  // recipes: every PC game with a recipe, and how far each is set up.
  let recipes = $state<RecipeGame[]>([]);
  const loadRecipes = () => backend.recipes().then((list) => (recipes = list));
  // library-frontend: covers load once per game per visit, from the first time a card is on screen.
  const load = artLoader((game) => backend.libraryArt(game));

  onMount(() => {
    const stop = backend.onEvent((e) => { if (e.kind === "library") { seen = true; view = e.value; } });
    backend.library().then((v) => { if (!seen) view = v; });
    void backend.libraryRescan();
    const stopRecipes = backend.onEvent((e) => { if (e.kind === "recipe") void loadRecipes(); });
    void loadRecipes();
    return () => { stop(); stopRecipes(); };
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

  // library-frontend: the status pill on each card, from what pallago can do with the game.
  const romStatus = (g: LibraryGame): Status =>
    g.playReady ? { kind: "ready", text: "Ready" }
    : !g.playSupported ? { kind: "off", text: "Not in pallago yet" }
    : !g.checkable ? { kind: "off", text: "ROM can't be checked" }
    : { kind: "needs", text: "Needs ROM" };
  const pcStatus = (s: RecipeStatus): Status => {
    switch (s.kind) {
      case "ready": return { kind: "ready", text: "Ready" };
      case "notFound": return { kind: "needs", text: "Install in Steam" };
      case "found": case "setUpAgain": return { kind: "needs", text: "Set up" };
      case "mismatch": return { kind: "off", text: "Recipe doesn't match" };
      case "unsupported": return { kind: "off", text: "Not on this computer" };
    }
  };
  const entries: Entry[] = $derived([
    ...view.games.map((g): Entry => ({ key: "rom:" + g.name, name: g.name, platform: g.platform, status: romStatus(g), rom: g })),
    ...recipes.map((r): Entry => ({ key: "pc:" + r.id, name: r.game, platform: "pc", status: pcStatus(r.status), recipe: r })),
  ]);

  // Filters: the status segment, the platform rail and the search box.
  let status = $state<"all" | "ready" | "needs">("all");
  let platform = $state<Platform | "all">("all");
  let query = $state("");
  const norm = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
  const q = $derived(norm(query.trim()));
  const visible = $derived(entries.filter((e) =>
    (status === "all" || e.status.kind === status) && (platform === "all" || e.platform === platform) && norm(e.name).includes(q)));

  // Ready first, then needs something, then off; the incoming order is kept within each rank.
  const RANK = { ready: 0, needs: 1, off: 2 };
  const shelves = $derived(PLATFORMS.filter((p) => platform === "all" || p.id === platform)
    .map((p) => ({ ...p, entries: visible.filter((e) => e.platform === p.id).sort((a, b) => RANK[a.status.kind] - RANK[b.status.kind]) }))
    .filter((s) => s.entries.length > 0));
  // Every visible card in display order, so arrow keys can walk the grid.
  const flat = $derived(shelves.flatMap((s) => s.entries));
  const indexOf = $derived(new Map(flat.map((e, i): [string, number] => [e.key, i])));

  // The rail counts every game on a platform, whatever the filters say.
  const rail = $derived([
    { id: "all" as Platform | "all", label: "All games", count: entries.length, color: "var(--accent)" },
    ...PLATFORMS.map((p) => ({ id: p.id as Platform | "all", label: p.label, count: entries.filter((e) => e.platform === p.id).length, color: p.from }))
      .filter((r) => r.count > 0),
  ]);

  // Roving tabindex: one card is in the Tab order; arrows move it.
  let current = $state(0);
  $effect(() => { if (current >= flat.length) current = 0; });

  let shelvesEl = $state<HTMLElement>();
  // DOM order is display order, which is the flat order; reading the buttons here avoids a per-card binding by index.
  const cardEls = () => [...(shelvesEl?.querySelectorAll<HTMLButtonElement>(".game-card") ?? [])];

  /** The card in the next (dir 1) or previous (dir -1) row, closest to this card's centre; i when there is none. */
  function rowMove(i: number, dir: 1 | -1): number {
    const els = cardEls();
    const here = els[i]?.getBoundingClientRect();
    if (!here) return i;
    const centre = (r: DOMRect) => r.left + r.width / 2;
    const ahead = flat.flatMap((_, j) => {
      const r = els[j]?.getBoundingClientRect();
      return r && (dir > 0 ? r.top > here.top + 4 : r.top < here.top - 4) ? [{ j, r }] : [];
    });
    if (ahead.length === 0) return i;
    const rowTop = dir > 0 ? Math.min(...ahead.map((c) => c.r.top)) : Math.max(...ahead.map((c) => c.r.top));
    const row = ahead.filter((c) => Math.abs(c.r.top - rowTop) <= 4);
    return row.reduce((best, c) => (Math.abs(centre(c.r) - centre(here)) < Math.abs(centre(best.r) - centre(here)) ? c : best)).j;
  }

  function keyNav(e: KeyboardEvent, i: number) {
    if (e.altKey || e.metaKey || e.ctrlKey) return;   // shortcuts belong to the window, not the grid
    const last = flat.length - 1;
    const to = e.key === "ArrowRight" ? Math.min(i + 1, last)
      : e.key === "ArrowLeft" ? Math.max(i - 1, 0)
      : e.key === "Home" ? 0
      : e.key === "End" ? last
      : e.key === "ArrowDown" ? rowMove(i, 1)
      : e.key === "ArrowUp" ? rowMove(i, -1)
      : null;
    if (to === null) return;
    e.preventDefault();
    if (to !== i) { current = to; cardEls()[to]?.focus(); }
  }

  // The drawer: one game (looked up again by key, so it shows fresh data), or the ROM folders.
  type Drawer = { kind: "game"; key: string } | { kind: "folders" } | null;
  let drawer = $state<Drawer>(null);
  const openKey = $derived(drawer?.kind === "game" ? drawer.key : null);
  const openEntry = $derived(entries.find((e) => e.key === openKey));
  // The element that gets focus back when the drawer closes: the card that was opened, or the ROM folders button.
  // Not document.activeElement: WebKit doesn't focus a clicked button, so that would be the wrong element.
  let opener: HTMLElement | null = null;
  let chip = $state<HTMLButtonElement>();
  function openGame(key: string) { opener = cardEls()[indexOf.get(key) ?? -1] ?? null; drawer = { kind: "game", key }; }
  function openFolders() { opener = chip ?? null; drawer = { kind: "folders" }; }
  function closeDrawer() { drawer = null; void tick().then(() => opener?.focus()); }
  // The open game left the list (a rescan removed it): close the drawer and give focus back.
  $effect(() => { if (drawer?.kind === "game" && !openEntry) closeDrawer(); });
  const count = (n: number) => `${n} game${n === 1 ? "" : "s"}`;
</script>

<div class="library pair-library">
  <header>
    <button class="plain back" onclick={onDone}><Icon name="chevronLeft" size={12} /> Home</button>
    <Tile size={28}><Icon name="books" size={15} /></Tile>
    <h1 class="rounded">Library</h1>
    <input class="field search" type="search" placeholder="Search games" aria-label="Search games" bind:value={query} />
    <button class="chip" bind:this={chip} onclick={openFolders}>
      {#if view.scanning}<Spinner label="Scanning" />{/if} ROM folders ({view.folders.length})
    </button>
    <button class="plain community-link" onclick={onCommunity}>Community games…</button>
  </header>

  <div class="body">
    <nav class="rail" aria-label="Platforms">
      {#each rail as item (item.id)}
        <button class="rail-item" style="--c: {item.color}" aria-pressed={platform === item.id}
          onclick={() => (platform = item.id)}>
          <span>{item.label}</span><span class="count">{item.count}</span>
        </button>
      {/each}
    </nav>

    <div class="shelves" bind:this={shelvesEl}>
      <div class="toolbar">
        <Segmented name="Show" options={["all", "ready", "needs"]}
          label={(v) => ({ all: "All", ready: "Ready to play", needs: "Needs something" })[v]}
          selected={status} onSelect={(v) => (status = v)} />
        <span class="count muted">{count(visible.length)}</span>
      </div>

      {#if view.error || view.scanning || view.folders.length === 0}
        <div class="banner">
          {#if view.error}
            <p class="hint" role="alert">{view.error}</p>
          {:else if view.scanning}
            <p aria-live="polite"><Spinner label="Scanning" /> Looking for ROMs…</p>
          {:else}
            <p>Add the folders where you keep your ROMs, and pallago shows which games you can play. It only reads them.</p>
            <button class="accent-button" onclick={addFolder}>Add folder…</button>
          {/if}
        </div>
      {/if}

      {#if entries.length === 0 && view.scanning}
        <p class="note muted">Getting the list of games…</p>
      {:else if visible.length === 0 && entries.length > 0}
        <div class="empty">
          {#if query.trim()}
            <p>No games match “{query}”.</p>
            <button class="plain link" onclick={() => (query = "")}>Clear search</button>
          {:else}
            <p>No games here with this filter.</p>
            <button class="plain link" onclick={() => { status = "all"; platform = "all"; }}>Show all</button>
          {/if}
        </div>
      {:else}
        {#each shelves as shelf (shelf.id)}
          <section aria-labelledby="shelf-{shelf.id}">
            <h2 id="shelf-{shelf.id}" class="label caps">{shelf.label} · {shelf.entries.length}</h2>
            <ul class="grid" role="list">
              {#each shelf.entries as entry (entry.key)}
                {@const idx = indexOf.get(entry.key) ?? 0}
                <li onfocusin={() => (current = idx)}>
                  <GameCard name={entry.name} platform={entry.platform} status={entry.status} {load}
                    tabindex={idx === current ? 0 : -1}
                    onopen={() => openGame(entry.key)} onkey={(e) => keyNav(e, idx)} />
                </li>
              {/each}
            </ul>
          </section>
        {/each}
      {/if}
    </div>
  </div>

  {#if openEntry}
    <GameDrawer label={openEntry.name} onclose={closeDrawer}>
      <GameDetail entry={openEntry} {load} onplay={play} onchoosepatch={choosePatch} onaddfolder={addFolder} onrecipe={onRecipe} />
    </GameDrawer>
  {:else if drawer?.kind === "folders"}
    <GameDrawer label="ROM folders" onclose={closeDrawer}>
      <RomFolders {view} onadd={addFolder} onremove={(folder) => backend.libraryRemoveFolder(folder)} onrescan={() => backend.libraryRescan()} />
    </GameDrawer>
  {/if}
</div>

<style>
  .library { position: relative; display: grid; grid-template-rows: auto 1fr; height: 100%; min-height: 0; flex: 1; }
  header {
    display: flex; align-items: center; gap: 12px; padding: 14px 20px 12px; border-bottom: 1px solid var(--separator);
  }
  header > * { flex: none; }
  h1 { font-size: 17px; white-space: nowrap; }
  .search { flex: 0 1 200px; min-width: 120px; margin-left: auto; }
  .chip {
    font-size: 12px; padding: 5px 10px; border-radius: 999px; border: 1px solid var(--separator); background: var(--panel);
    display: inline-flex; align-items: center; gap: 6px; color: var(--text); white-space: nowrap; cursor: pointer;
    --c: var(--accent);
    transition: border-color var(--dur-base) var(--ease-out);
  }
  .chip:hover { border-color: var(--c); }
  .community-link { font-size: 12px; color: var(--accent-text); white-space: nowrap; }
  .community-link:hover { text-decoration: underline; text-underline-offset: 2px; }

  .body { display: grid; grid-template-columns: 168px 1fr; grid-template-rows: minmax(0, 1fr); min-height: 0; }
  .rail {
    padding: 12px 8px; border-right: 1px solid var(--separator); overflow-y: auto; min-height: 0;
    display: flex; flex-direction: column; gap: 2px;
  }
  .rail-item {
    font-size: 13px; padding: 6px 10px; border-radius: 7px; display: flex; justify-content: space-between; gap: 8px;
    color: var(--text); text-align: left; background: none; border: 0; cursor: pointer;
    transition: background-color var(--dur-base) var(--ease-out);
  }
  .rail-item:hover { background: color-mix(in srgb, var(--c) 8%, transparent); }
  .rail-item[aria-pressed="true"] { background: color-mix(in srgb, var(--c) 16%, transparent); font-weight: 600; }
  .rail-item:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
  .count { font-variant-numeric: tabular-nums; }

  .shelves { overflow-y: auto; min-height: 0; min-width: 0; padding: 14px 20px 24px; display: flex; flex-direction: column; gap: 18px; }
  .toolbar { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
  .toolbar .count { font-size: 12px; }
  .banner {
    --c: var(--accent);
    display: flex; align-items: center; gap: 10px; padding: 10px 12px; border-radius: 8px; font-size: 12px;
    background: color-mix(in srgb, var(--c) 8%, var(--window)); border: 1px solid var(--separator);
  }
  .banner p { margin: 0; flex: 1; min-width: 0; }
  .banner .accent-button { flex: none; }
  .note { font-size: 12px; margin: 0; }
  .empty { text-align: center; font-size: 13px; padding: 32px 0; display: flex; flex-direction: column; align-items: center; gap: 8px; }
  .empty p { margin: 0; }
  .link { font-size: 12px; color: var(--accent-text); }
  .link:hover:not(:disabled) { text-decoration: underline; text-underline-offset: 2px; }
  .caps { letter-spacing: 0.6px; }

  .grid {
    list-style: none; margin: 0; padding: 0;
    display: grid; grid-template-columns: repeat(auto-fill, minmax(120px, 1fr)); gap: 14px 10px;
  }
  .grid > li { min-width: 0; }
</style>
