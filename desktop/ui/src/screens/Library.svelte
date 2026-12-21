<script module lang="ts">
  // library-home: one rescan per backend, so a screen that is shown again does not rescan every time.
  const rescanned = new WeakSet<object>();
</script>

<script lang="ts">
  import { onMount, tick } from "svelte";
  import type { Backend, CommunityView, InstalledWorld, LibraryGame, LibraryView, Platform, RecipeGame, SavedGame, Shell } from "../lib/api";
  import { artLoader } from "../lib/art";
  import mark from "../assets/mark.png";
  import ConsoleMenu from "../lib/ConsoleMenu.svelte";
  import CoverArt from "../lib/CoverArt.svelte";
  import GameCard from "../lib/GameCard.svelte";
  import GameDetail from "../lib/GameDetail.svelte";
  import GameDrawer from "../lib/GameDrawer.svelte";
  import Icon from "../lib/Icon.svelte";
  import InstallConfirm, { type Confirm } from "../lib/InstallConfirm.svelte";
  import { anywayConfirm } from "../lib/ChangedNotice.svelte";
  import ProgressBar from "../lib/ProgressBar.svelte";
  import RomFolders from "../lib/RomFolders.svelte";
  import Segmented from "../lib/Segmented.svelte";
  import Spinner from "../lib/Spinner.svelte";
  import { scanCounts } from "../lib/scan";
  import { type CommunityGame, type Entry, PLATFORMS } from "../lib/platforms";
  import { consoles, inSection, libraryEntries, matches, type Section, SECTIONS } from "../lib/library";
  import type { Pick } from "../lib/routing";
  import { relativeTime } from "../lib/time";

  // Every game Archipelago patches a ROM for, and which ROMs Pallago found in the player's folders.
  let { backend, shell, onPlay, onRecipe, onContinue, onInvited, onSolo, onFriends, onPatch, onWorld, onHostFile }: {
    backend: Backend; shell: Shell;
    onPlay: (patch: string) => void;     // opens Play with this patch file
    onRecipe: (id: string) => void;     // opens the PC game setup screen
    // library-home:
    onContinue: (id: string) => void;   // a remembered game's Continue
    onInvited: () => void;              // "I was invited"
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

  // library-home: the games the player has started, newest first; the top three show under "Continue".
  let saved = $state<SavedGame[]>([]);
  const loadSaved = () => backend.games().then((g) => (saved = g), () => (saved = []));
  let showAll = $state(false);
  const shownSaved = $derived(showAll ? saved : saved.slice(0, 3));
  const platformOf = (g: SavedGame): Platform =>
    g.start.kind === "recipe" ? "pc" : (view.games.find((x) => x.name === g.game)?.platform ?? "other");
  const metaOf = (g: SavedGame) =>
    `${g.game} · ` + (g.collecting ? "Inviting friends" : g.starting ? "Starting…" : `${g.joined || g.friends ? "With friends" : "By myself"} · ${relativeTime(g.playedMs ?? g.createdMs, Date.now())}`);

  // run-names: the headline is edited in place; Enter or leaving the field saves, Escape cancels.
  let renaming = $state<{ id: string; value: string } | null>(null);
  let renameError = $state("");
  const editing = (node: HTMLInputElement) => { node.focus(); node.select(); };
  async function saveRename(g: SavedGame) {
    if (renaming?.id !== g.id) return;
    const typed = renaming.value.trim();
    renaming = null;
    if (typed === g.title) return;
    try {
      const renamed = await backend.gameRename(g.id, typed);
      saved = saved.map((x) => (x.id === renamed.id ? renamed : x));
      renameError = "";
    } catch (e) { renameError = (e as Error).message; }
  }
  function renameKey(e: KeyboardEvent, g: SavedGame) {
    if (e.key === "Enter") { e.preventDefault(); void saveRename(g); }
    else if (e.key === "Escape") { e.stopPropagation(); renaming = null; }
  }

  // library-home: a patch, world or settings file dropped on the screen opens the right step.
  let dropTargeted = $state(false);
  let settingsFile = $state<string | null>(null);
  let cannotOpen = $state<string | null>(null);
  const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;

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
    if (!rescanned.has(backend)) { rescanned.add(backend); void backend.libraryRescan(); }
    const stopRecipes = backend.onEvent((e) => { if (e.kind === "recipe") void loadRecipes(); });
    void loadRecipes();
    // library-home:
    void loadSaved();
    const stopStart = backend.onEvent((e) => { if (e.kind === "start") void loadSaved(); });
    const stopDrop = shell.onFileDrop((d) => {
      dropTargeted = d.kind === "hover";
      if (d.kind === "drop" && d.paths[0]) void open(d.paths[0]);
    });
    return () => { stop(); stopCommunity(); stopRecipes(); stopStart(); stopDrop(); };
  });

  // library-home: open a dropped file by what it is: a patch, an .apworld, or a settings file.
  async function open(path: string) {
    settingsFile = null;
    cannotOpen = null;
    if (await backend.isPatchFile(path)) { onPatch(path); return; }
    if (await backend.isWorldFile(path)) { onWorld(path); return; }
    const name = fileName(path);
    if (/\.ya?ml$/i.test(name)) { settingsFile = path; return; }
    cannotOpen = name;
  }

  // shortcut: a browser drop gives only the file name; in Tauri the full paths arrive through shell.onFileDrop.
  function drop(e: DragEvent) {
    e.preventDefault();
    dropTargeted = false;
    const file = e.dataTransfer?.files[0];
    if (file) void open(file.name);
  }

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

<!-- library-home: a patch, world or settings file dropped anywhere on the screen opens its step. -->
<div class="library pair-library" class:targeted={dropTargeted} role="region" aria-label="Your games"
  ondragover={(e) => { e.preventDefault(); dropTargeted = true; }}
  ondragleave={() => (dropTargeted = false)} ondrop={drop}>
  <header>
    <!-- library-home: -->
    <img src={mark} alt="" width="30" height="30" style="filter: drop-shadow(0 4px 10px rgb(31 143 229 / 0.4))" />
    <h1 class="rounded">Your games</h1>
    <input class="field search" type="search" placeholder="Search games" aria-label="Search games" bind:value={query} />
    <button class="chip" bind:this={chip} onclick={openFolders}>
      {#if view.scanning}<Spinner label="Scanning" />{/if} ROM folders ({view.folders.length})
    </button>
    <!-- library-home: -->
    <button class="invited" onclick={onInvited}><Icon name="envelope" size={14} /> I was invited</button>
  </header>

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
      {#if settingsFile}
        {@const path = settingsFile}
        <div class="card note-panel">
          <p>{fileName(path)} is a settings file for Archipelago.</p>
          <div class="row">
            <button class="accent-button" onclick={() => onHostFile(path)}>Host a game with this</button>
            <button class="plain small muted" onclick={() => (settingsFile = null)}>Dismiss</button>
          </div>
        </div>
      {/if}
      {#if cannotOpen}<p class="hint small" role="alert">pallago can't open {cannotOpen} here.</p>{/if}

      <!-- library-home: -->
      {#if saved.length > 0}
        <section class="recents" aria-labelledby="continue-heading">
          <h2 id="continue-heading" class="label caps">Continue</h2>
          <ul class="strip" role="list">
            {#each shownSaved as g (g.id)}
              <li class="recent-item">
                {#if renaming?.id === g.id}
                  <div class="recent">
                    <span class="mini"><CoverArt name={g.game} platform={platformOf(g)} {load} /></span>
                    <span class="rtext">
                      <input class="field rename" aria-label="Name for {g.title}" maxlength="40" autocomplete="off" spellcheck="false"
                        bind:value={renaming.value} use:editing onkeydown={(e) => renameKey(e, g)} onblur={() => saveRename(g)} />
                      <small class="muted rline">{metaOf(g)}</small>
                    </span>
                  </div>
                {:else}
                  <button class="recent" aria-describedby="recent-{g.id}" onclick={() => onContinue(g.id)}>
                    <span class="mini"><CoverArt name={g.game} platform={platformOf(g)} {load} /></span>
                    <span class="rtext">
                      <b title={g.title}><span class="sr-only">Continue</span> {g.title}</b>
                      <span class="rmeta" id="recent-{g.id}" aria-hidden="true">
                        <small class="muted rline" title={metaOf(g)}>{metaOf(g)}</small>
                        {#if g.total > 0}
                          <span class="rprog"><ProgressBar done={g.done} total={g.total} /><small class="muted">{g.done} of {g.total}</small></span>
                        {/if}
                      </span>
                    </span>
                  </button>
                  <button class="rename-button" aria-label="Rename {g.title}" title="Rename"
                    onclick={() => (renaming = { id: g.id, value: g.title })}><Icon name="pencil" size={12} /></button>
                {/if}
              </li>
            {/each}
          </ul>
          {#if renameError}<p class="hint small" role="alert">{renameError}</p>{/if}
          {#if saved.length > 3}
            <button class="plain link" onclick={() => (showAll = !showAll)}>{showAll ? "Fewer games" : `All ${saved.length} games you started`}</button>
          {/if}
        </section>
      {/if}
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
  /* library-home: */
  .invited {
    display: inline-flex; align-items: center; gap: 6px; font-size: 12.5px; font-weight: 600; padding: 6px 12px;
    border-radius: 8px; border: 1px solid var(--separator); background: var(--panel); color: var(--accent-text);
    cursor: pointer; white-space: nowrap;
  }
  .invited:hover { border-color: var(--accent); }
  .invited:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .library.targeted { outline: 2px dashed var(--accent); outline-offset: -6px; }
  .recents { display: flex; flex-direction: column; gap: 8px; align-items: flex-start; }
  .strip {
    list-style: none; margin: 0; padding: 0; align-self: stretch;
    display: grid; grid-template-columns: repeat(auto-fill, minmax(330px, 1fr)); gap: 10px;
  }
  .recent {
    width: 100%; display: flex; gap: 10px; align-items: center; padding: 8px; border-radius: 12px; text-align: left;
    cursor: pointer; background: var(--panel); border: 1px solid var(--separator); box-shadow: var(--shadow-rest);
    color: var(--text); font: inherit;
    transition: box-shadow var(--dur-base) var(--ease-out), border-color var(--dur-base) var(--ease-out);
  }
  .recent:hover { box-shadow: var(--shadow-lift); border-color: var(--accent); }
  .recent:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .recent-item { position: relative; }
  /* A quiet sibling of the card, never inside its button: shown on hover or focus. */
  .rename-button {
    position: absolute; top: 6px; right: 6px; width: 22px; height: 22px; display: grid; place-items: center;
    padding: 0; border: 0; border-radius: 6px; background: transparent; color: var(--muted); cursor: pointer; opacity: 0.55;
  }
  .rtext b { margin-right: 22px; }
  .recent-item:hover .rename-button, .recent-item:focus-within .rename-button, .rename-button:focus-visible { opacity: 1; }
  .rename-button:hover { color: var(--text); background: var(--separator); }
  .rename-button:focus-visible { outline: 2px solid var(--focus); }
  .rline { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .rename { padding: 2px 6px; font-size: 13px; width: 100%; box-sizing: border-box; }
  .mini { width: 42px; flex: none; }
  .mini :global(.short), .mini :global(.title), .mini :global(.missing), .mini :global(svg) { display: none; }
  .rtext { display: flex; flex-direction: column; gap: 2px; min-width: 0; flex: 1; }
  .rtext b { font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .rtext small { font-size: 11.5px; }
  .rmeta { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .rprog { display: flex; align-items: center; gap: 6px; margin-top: 3px; white-space: nowrap; }
  .rprog > :global(:first-child) { flex: 1; min-width: 0; }
  .welcome {
    padding: 12px 14px; border-radius: 10px; border: 1px solid var(--separator);
    background: color-mix(in srgb, var(--accent) 7%, var(--panel)); font-size: 12.5px; line-height: 1.45;
  }
  .welcome p { margin: 4px 0 0; }
  .note-panel { padding: 14px 16px; display: flex; flex-direction: column; gap: 10px; font-size: 13px; }
  .row { display: flex; align-items: center; gap: 10px; }
  .hint { color: var(--hint); }
  .small { font-size: 12px; }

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
