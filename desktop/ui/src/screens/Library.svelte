<script lang="ts">
  import { onMount, tick } from "svelte";
  import type { Backend, CommunityView, InstalledWorld, LibraryGame, LibraryView, Platform, RecipeGame, SavedGame, Shell } from "../lib/api";
  import { artLoader } from "../lib/art";
  import ConsoleMenu from "../lib/ConsoleMenu.svelte";
  import GameCard from "../lib/GameCard.svelte";
  import GameDetail from "../lib/GameDetail.svelte";
  import GameDrawer from "../lib/GameDrawer.svelte";
  import HomeShell from "../lib/HomeShell.svelte";
  import InstallConfirm, { type Confirm } from "../lib/InstallConfirm.svelte";
  import { anywayConfirm } from "../lib/ChangedNotice.svelte";
  import RomFolders from "../lib/RomFolders.svelte";
  import Segmented from "../lib/Segmented.svelte";
  import Spinner from "../lib/Spinner.svelte";
  import { scanCounts } from "../lib/scan";
  import { type CommunityGame, type Entry, PLATFORMS } from "../lib/platforms";
  import { consoles, inSection, libraryEntries, matches, type Section, SECTIONS } from "../lib/library";
  import type { HomePage, Pick } from "../lib/routing";
  import type { Live } from "../lib/runs";
  import { relativeTime } from "../lib/time";

  // Every game Archipelago patches a ROM for, and which ROMs Pallago found in the player's folders.
  let { backend, shell, onPlay, onRecipe, onPage, onInvited, onSolo, onFriends, onPatch, onWorld, onHostFile, live, onTracker }: {
    backend: Backend; shell: Shell;
    onPlay: (patch: string) => void;     // opens Play with this patch file
    onRecipe: (id: string) => void;     // opens the PC game setup screen
    // library-home:
    onPage: (page: HomePage) => void;   // the Runs page's switch, or New run and Pick a game
    onInvited: () => void;              // "I was invited"
    live: Live | null;                  // the live connection, for the header button
    onTracker: () => void;              // back to the tracker for it
    onSolo: (pick: Pick) => void;       // Play by myself with this game picked
    onFriends: (pick: Pick) => void;    // Play with friends with this game picked
    onPatch: (path: string) => void;    // a patch file dropped on the screen
    onWorld: (path: string) => void;    // an .apworld dropped on the screen
    onHostFile: (path: string) => void; // "Host a game with this" for a dropped .yaml
  } = $props();

  let view = $state<LibraryView>({ folders: [], scanning: false, scanDone: 0, scanTotal: 0, games: [], error: null, unrecognised: [], unrecognisedCount: 0, steam: {} });
  let seen = false;   // a snapshot event arrived, so the first library() reply is older
  // recipes: every PC game with a recipe, and how far each is set up.
  let recipes = $state<RecipeGame[]>([]);
  const loadRecipes = () => backend.recipes().then((list) => (recipes = list));
  // library-frontend: covers load once per game per visit, from the first time a card is on screen.
  const load = artLoader((game) => backend.libraryArt(game));

  // community-library: the community list and installed community games. The list loads without holding up the rest.
  let community = $state<CommunityView>({ installed: [], list: { kind: "loading" }, showAfterDark: false, showNonGames: false, busy: null, checking: false, changed: null });
  let communitySeen = false;
  let confirm = $state<Confirm<CommunityView> | null>(null);
  let problems = $state<Record<string, string>>({});   // by entry key: the last install's or removal's error
  let removing = $state<string | null>(null);           // the path being removed
  const errorOf = (e: unknown) => String(e instanceof Error ? e.message : e);

  // Install, or Update an installed game, which the shown list may leave out (an 18+ game, or a list still loading).
  function askInstall(key: string, c: CommunityGame) {
    const w = c.installed;
    const id = c.listed?.id ?? w?.listId;
    if (!id) return;
    problems[key] = "";
    confirm = { game: c.listed?.game ?? w?.game ?? "", version: w?.update ?? c.listed?.version ?? null,
      from: `From ${c.listed?.repo ?? w?.repo} on GitHub.`, replaces: w ? (w.version ?? "") : null, install: () => backend.communityInstall(id) };
  }
  async function install(key: string) {
    const chosen = confirm;
    confirm = null;
    if (!chosen) return;
    try { community = await chosen.install(); } catch (e) {
      problems[key] = errorOf(e);
      community = await backend.community();   // changed-world: a changed file's offer comes with the view
    }
  }
  async function remove(key: string, w: InstalledWorld) {
    problems[key] = "";
    removing = w.path;
    try { community = await backend.communityRemove(w.path); } catch (e) { problems[key] = errorOf(e); }
    removing = null;
  }

  // library-home: the games the player has started; the Games page says "Pick a game to play." until one has been played.
  let saved = $state<SavedGame[]>([]);
  const loadSaved = () => backend.games().then((g) => (saved = g), () => (saved = []));

  // library-home: the PC folder choice; an error is kept per recipe so the detail shows it.
  let folderError = $state<Record<string, string>>({});
  async function chooseInstallFolder(r: RecipeGame) {
    const path = await shell.pickFolder(`Choose the folder ${r.game} is installed in`);
    if (!path) return;
    try {
      await backend.recipeChooseFolder(r.id, path);
      folderError[r.id] = "";
      void loadRecipes();
    } catch (e) { folderError[r.id] = (e as Error).message; }
  }

  onMount(() => {
    const stop = backend.onEvent((e) => { if (e.kind === "library") { seen = true; view = e.value; } });
    backend.library().then((v) => { if (!seen) view = v; });
    // community-library:
    const stopCommunity = backend.onEvent((e) => { if (e.kind === "community") { communitySeen = true; community = e.value; } });
    backend.community().then((v) => { if (!communitySeen) community = v; });
    const stopRecipes = backend.onEvent((e) => { if (e.kind === "recipe") void loadRecipes(); });
    void loadRecipes();
    // library-home:
    void loadSaved();
    const stopStart = backend.onEvent((e) => { if (e.kind === "start") void loadSaved(); });
    return () => { stop(); stopCommunity(); stopRecipes(); stopStart(); };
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

  // community-library: official and community games in one list; each appears once.
  const entries: Entry[] = $derived(libraryEntries(view.games, recipes, community, view.steam));

  // Filters: the sidebar's section, the status segment, the console menu and the search box.
  let section = $state<Section>("all");
  let status = $state<"all" | "ready" | "needs">("all");
  let platform = $state<Platform | "all">("all");
  let query = $state("");
  const inList = $derived(entries.filter((e) => inSection(e, section)));
  const visible = $derived(inList.filter((e) =>
    (status === "all" || e.status.kind === status) && (platform === "all" || e.platform === platform) && matches(e, query)));
  const consoleOptions = $derived(consoles(inList));

  // Ready first, then needs something, then the rest; the incoming order is kept within each rank.
  const RANK = { ready: 0, needs: 1, off: 2, quiet: 2 };
  const shelves = $derived(PLATFORMS.filter((p) => platform === "all" || p.id === platform)
    .map((p) => ({ ...p, entries: visible.filter((e) => e.platform === p.id).sort((a, b) => RANK[a.status.kind] - RANK[b.status.kind]) }))
    .filter((s) => s.entries.length > 0));
  // Every visible card in display order, so arrow keys can walk the grid.
  const flat = $derived(shelves.flatMap((s) => s.entries));
  const indexOf = $derived(new Map(flat.map((e, i): [string, number] => [e.key, i])));

  // The sidebar counts every game in its section, whatever the other filters say.
  const rail = $derived(SECTIONS.map((s) => ({ ...s, count: entries.filter((e) => inSection(e, s.id)).length })));
  const showsCommunity = $derived(section === "all" || section === "community");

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

<HomeShell page="games" label="Your games" {backend} {shell} {onPage} {onInvited} {onPatch} {onWorld} {onHostFile} {live} {onTracker}>
  {#snippet tools()}
    <input class="field search" type="search" placeholder="Search games" aria-label="Search games" bind:value={query} />
    <button class="chip" bind:this={chip} onclick={openFolders}>
      {#if view.scanning}<Spinner label="Scanning" />{/if} ROM folders ({view.folders.length})
    </button>
  {/snippet}
  {#snippet children(notes)}
  <div class="body">
    <nav class="rail" aria-label="Games">
      {#each rail as item (item.id)}
        <button class="rail-item" aria-pressed={section === item.id}
          onclick={() => (section = item.id)}>
          <span>{item.label}</span><span class="count">{item.count}</span>
        </button>
      {/each}
    </nav>

    <div class="shelves" bind:this={shelvesEl}>
      <!-- library-home: -->
      {@render notes()}

      {#if saved.every((g) => g.playedMs === null)}
        <div class="welcome">
          <b>Pick a game to play.</b>
          <p class="muted">pallago shuffles where the items in your game are hidden, and can mix several games and players into one run. Choose a game to play it by yourself or with friends. It is built on <b>Archipelago</b>, a free community project.</p>
        </div>
      {/if}

      <div class="toolbar">
        <Segmented name="Show" options={["all", "ready", "needs"]}
          label={(v) => ({ all: "All", ready: "Ready to play", needs: "Needs something" })[v]}
          selected={status} onSelect={(v) => (status = v)} />
        <!-- community-library: -->
        <ConsoleMenu options={consoleOptions} total={inList.length} selected={platform} onSelect={(v) => (platform = v)} />
        {#if section === "community"}
          <span class="toggles">
            <label class="toggle"><input type="checkbox" checked={community.showAfterDark}
              onchange={(e) => backend.communityShowAfterDark(e.currentTarget.checked)} /> Show 18+ games</label>
            <label class="toggle"><input type="checkbox" checked={community.showNonGames}
              onchange={(e) => backend.communityShowNonGames(e.currentTarget.checked)} /> Show tools and add-ons</label>
          </span>
        {/if}
        <span class="count muted">{count(visible.length)}</span>
      </div>

      <!-- community-library: the community list's state, where community games are shown. -->
      {#if showsCommunity && community.list.kind === "loading"}
        <p class="note muted status-line"><Spinner label="Loading" /> Getting the community list…</p>
      {:else if section === "community" && community.list.kind === "failed"}
        <div class="banner">
          <p class="hint" role="alert">{community.list.message}</p>
          <button class="plain link" onclick={async () => (community = await backend.communityRetry())}>Try again</button>
        </div>
      {:else if section === "community" && community.list.kind === "ready" && community.list.stale}
        <p class="note muted">Couldn't refresh the community list, so this is the copy from {relativeTime(community.list.fetchedAt * 1000, Date.now())}.</p>
      {/if}
      {#if section === "community"}
        <p class="note muted">Games other players made, kept at github.com/silasary/apworlds. Nobody checks what they do.</p>
      {/if}

      {#if view.error || view.scanning || view.folders.length === 0}
        <div class="banner">
          {#if view.error}
            <p class="hint" role="alert">{view.error}</p>
          {:else if view.scanning}
            <p aria-live="polite"><Spinner label="Scanning" /> Looking for ROMs…{#if view.scanTotal > 0}{" "}<span aria-hidden="true">{scanCounts(view)}</span>{/if}</p>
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
            <button class="plain link" onclick={() => { status = "all"; platform = "all"; section = "all"; }}>Show all</button>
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
                  <GameCard name={entry.name} title={entry.title} platform={entry.platform} status={entry.status} {load}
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
    <GameDrawer label={openEntry.title} onclose={closeDrawer}>
      <!-- library-home: -->
      {@const key = openEntry.key}
      <GameDetail entry={openEntry} {load} onplay={play} onchoosepatch={choosePatch} onaddfolder={addFolder} onrecipe={onRecipe}
        onsolo={onSolo} onfriends={onFriends} oninvited={onInvited} onchoosefolder={chooseInstallFolder} onopensite={(url) => void shell.openLink(url)}
        folderError={openEntry.recipe ? (folderError[openEntry.recipe.id] ?? "") : ""}
        oninstall={(c) => askInstall(key, c)} onremove={(w) => remove(key, w)} busy={community.busy}
        removing={removing !== null && removing === openEntry.community?.installed?.path} problem={problems[key] ?? ""}
        changed={community.changed} onanyway={(c) => { problems[key] = ""; confirm = anywayConfirm(c, backend); }} />
    </GameDrawer>
  {:else if drawer?.kind === "folders"}
    <GameDrawer label="ROM folders" onclose={closeDrawer}>
      <RomFolders {view} onadd={addFolder} onremove={(folder) => backend.libraryRemoveFolder(folder)} onrescan={() => backend.libraryRescan()} />
    </GameDrawer>
  {/if}
  <!-- community-library: outside the drawer, so Escape closes only the confirmation. -->
  <InstallConfirm {confirm} oncancel={() => (confirm = null)} oninstall={() => openKey && install(openKey)} />
  {/snippet}
</HomeShell>

<style>
  /* The search gives way first when the header is full: the live connection's name needs the room. */
  .search { flex: 0 100 200px; min-width: 104px; }
  .chip {
    flex: none; font-size: 12px; padding: 5px 10px; border-radius: 999px; border: 1px solid var(--separator); background: var(--panel);
    display: inline-flex; align-items: center; gap: 6px; color: var(--text); white-space: nowrap; cursor: pointer;
    --c: var(--accent);
    transition: border-color var(--dur-base) var(--ease-out);
  }
  .chip:hover { border-color: var(--c); }
  .welcome {
    padding: 12px 14px; border-radius: 10px; border: 1px solid var(--separator);
    background: color-mix(in srgb, var(--accent) 7%, var(--panel)); font-size: 12.5px; line-height: 1.45;
  }
  .welcome p { margin: 4px 0 0; }

  .body { display: grid; grid-template-columns: 184px 1fr; grid-template-rows: minmax(0, 1fr); min-height: 0; }
  .rail {
    padding: 12px 8px; border-right: 1px solid var(--separator); overflow-y: auto; min-height: 0;
    display: flex; flex-direction: column; gap: 2px;
  }
  .rail-item {
    font-size: 13px; padding: 6px 10px; border-radius: 7px; display: flex; justify-content: space-between; gap: 8px;
    color: var(--text); text-align: left; background: none; border: 0; cursor: pointer;
    transition: background-color var(--dur-base) var(--ease-out);
  }
  .rail-item:hover { background: color-mix(in srgb, var(--accent) 8%, transparent); }
  .rail-item[aria-pressed="true"] { background: color-mix(in srgb, var(--accent) 16%, transparent); font-weight: 600; }
  .rail-item:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
  .count { font-variant-numeric: tabular-nums; }

  .shelves { overflow-y: auto; min-height: 0; min-width: 0; padding: 14px 20px 24px; display: flex; flex-direction: column; gap: 18px; }
  .toolbar { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; }
  .toolbar .count { font-size: 12px; margin-left: auto; }
  /* community-library: */
  .toggles { display: inline-flex; flex-wrap: wrap; gap: 6px 16px; }
  .toggle { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; white-space: nowrap; cursor: pointer; }
  .status-line { display: inline-flex; align-items: center; gap: 6px; }
  .banner {
    --c: var(--accent);
    display: flex; align-items: center; gap: 10px; padding: 10px 12px; border-radius: 8px; font-size: 12px;
    background: color-mix(in srgb, var(--c) 8%, var(--window)); border: 1px solid var(--separator);
  }
  .banner p { margin: 0; flex: 1; min-width: 0; }
  .banner .accent-button { flex: none; }
  .hint { color: var(--hint); }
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
