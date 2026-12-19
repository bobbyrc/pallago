<script lang="ts">
  import { onMount } from "svelte";
  import type { Backend, JsonValue, LibraryGame, OptionsLayout, RecipeGame, Shell, SiteFiles } from "../lib/api";
  import FlowSteps from "../lib/FlowSteps.svelte";
  import Icon from "../lib/Icon.svelte";
  import OptionsEditor from "../lib/OptionsEditor.svelte";
  import Spinner from "../lib/Spinner.svelte";
  import Tile from "../lib/Tile.svelte";
  import { valuesOf } from "../lib/options";
  import { fileName } from "../lib/platforms";
  // friends:
  import { FRIENDS_STEPS, type Pick } from "../lib/routing";

  // flows: Play by myself, steps 1 and 2: pick a game you own, then its settings and your name. Step 3 is Starting.
  // invited: `forFriend` ends in the file to send the friend who is setting up, not in a start.
  // friends: `withFriends` is the set-up path of Play with friends; its Next step goes on to Invite.
  // library-home: `pick` is the game the Library chose; the screen opens at step 2 with it.
  let { backend, shell, onDone, onStarted, onLibrary, forFriend = false, withFriends = false, pick = null }: {
    backend: Backend; shell: Shell; onDone: () => void; onStarted: (id: string) => void; onLibrary: () => void;
    forFriend?: boolean; withFriends?: boolean; pick?: Pick | null;
  } = $props();

  // Recipes that can be played now, and the ones that need a folder chosen first; the library works the same way.
  const READY = ["found", "ready", "setUpAgain"];

  let step = $state<1 | 2 | 3>(1);
  let library = $state<LibraryGame[] | null>(null);
  let recipes = $state<RecipeGame[] | null>(null);
  let selected = $state("");
  let error = $state("");
  let folderError = $state<Record<string, string>>({});

  // Step 2
  let picked = $state<{ game: string; recipe: string | null } | null>(null);
  let mode = $state<"recommended" | "choose">("recommended");
  let layout = $state<OptionsLayout | null>(null);
  let layoutError = $state("");
  let changes = $state<Record<string, JsonValue>>({});
  let name = $state("");
  let runTitle = $state("");   // run-names: optional; empty lets pallago pick one
  let nameProblem = $state<string | null>("Choose a player name.");
  let prefilled = false;
  let busy = $state(false);
  let startError = $state("");
  // finished-rom: a game the player makes on a website; its settings come from the website's two files.
  let siteFiles = $state<SiteFiles | null>(null);
  let siteError = $state("");
  const siteOf = $derived((library ?? []).find((g) => g.name === picked?.game)?.finishedRom ?? null);
  const settingsSite = $derived(siteOf?.madeFrom === "settings" ? siteOf : null);
  // invited: step 3 of the friend's file
  let savedPath = $state("");
  const savedFolder = $derived(savedPath.replace(/[\\/][^\\/]*$/, ""));

  onMount(() => {
    const stop = backend.onEvent((e) => { if (e.kind === "library") library = e.value.games; });
    backend.library().then((v) => (library = v.games), () => (library = []));
    loadRecipes();
    return stop;
  });

  function loadRecipes() {
    backend.recipes().then((r) => (recipes = r), () => (recipes = []));
  }

  // Each playable choice has a key for its radio: "rom:<name>" or "recipe:<id>".
  const playable = $derived([
    ...(library ?? []).filter((g) => g.playReady).map((g) => ({ key: `rom:${g.name}`, game: g.name, recipe: null as string | null, note: "ROM found · plays in RetroArch", pair: "pair-join" })),
    // finished-rom: never Ready (the ROM comes from the website), but startable: step 2 asks for the website's files.
    ...(library ?? []).filter((g) => g.finishedRom && g.playSupported).map((g) => ({ key: `rom:${g.name}`, game: g.name, recipe: null as string | null, note: `Its ROM comes from ${g.finishedRom!.siteName} · plays in RetroArch`, pair: "pair-join" })),
    ...(recipes ?? []).filter((r) => READY.includes(r.status.kind)).map((r) => ({ key: `recipe:${r.id}`, game: r.game, recipe: r.id, note: "Found on this computer", pair: "pair-player-file" })),
  ]);
  const needsRom = $derived((library ?? []).filter((g) => g.playSupported && !g.playReady && !g.finishedRom));
  const needsInstall = $derived((recipes ?? []).filter((r) => r.status.kind === "notFound"));
  const loading = $derived(library === null || recipes === null);
  const chosen = $derived(playable.find((p) => p.key === selected) ?? null);

  async function addRomFolder() {
    error = "";
    const path = await shell.pickFolder("Choose the folder with your ROMs");
    if (!path) return;
    try { await backend.libraryAddFolder(path); } catch (e) { error = (e as Error).message; }
  }

  async function chooseInstallFolder(r: RecipeGame) {
    const path = await shell.pickFolder(`Choose the folder ${r.game} is installed in`);
    if (!path) return;
    try {
      await backend.recipeChooseFolder(r.id, path);
      folderError[r.id] = "";
      loadRecipes();
    } catch (e) { folderError[r.id] = (e as Error).message; }
  }

  // finished-rom: the two files the website gave the player. A wrong pair leaves none chosen.
  async function chooseSiteFiles() {
    if (!picked || !settingsSite) return;
    const paths = await shell.pickFiles(`Choose the two files from ${settingsSite.siteName}`, [], true);
    if (!paths) return;
    siteError = "";
    try {
      siteFiles = await backend.siteFiles(picked.game, paths);
    } catch (e) {
      siteFiles = null;
      siteError = (e as Error).message;
    }
  }

  // library-home: opens step 2 for a game; used by Next and by a pick from the Library.
  function open(p: Pick) {
    picked = { game: p.game, recipe: p.recipe };
    mode = "recommended";
    layout = null;
    layoutError = "";
    changes = {};
    startError = "";
    siteFiles = null;
    siteError = "";
    if (!prefilled) void prefill(p.game);
    step = 2;
  }

  function next() {
    if (!chosen) return;
    open({ game: chosen.game, recipe: chosen.recipe });
  }

  // Once per screen: the name from the last game the player started, else the one they gave in a player file.
  async function prefill(game: string) {
    prefilled = true;
    const saved = await backend.games().catch(() => []);
    const remembered = saved[0]?.name ?? (await backend.playerFileDraft(game).catch(() => null))?.name ?? "";
    // The player may have typed a name while this loaded; keep it.
    if (!name) name = remembered;
  }

  async function loadLayout(game: string) {
    layout = null;
    layoutError = "";
    try {
      const l = await backend.gameOptions(game);
      if (picked?.game === game) layout = l;
    } catch (e) {
      if (picked?.game === game) layoutError = (e as Error).message;
    }
  }

  $effect(() => {
    const asked = name;
    backend.playerNameProblem(asked).then(
      (p) => { if (asked === name) nameProblem = p; },
      (e: Error) => { if (asked === name) nameProblem = e.message; });
  });

  const canStart = $derived(!busy && (settingsSite
    ? siteFiles !== null
    : name.trim() !== "" && nameProblem === null && (mode === "recommended" || layout !== null)));

  const chosenValues = () => (mode === "choose" && layout ? valuesOf(layout, changes) : {});

  // invited: writes the file for the friend, in Documents unless the player picks another folder.
  async function makeFile() {
    if (!picked || settingsSite) return;  // finished-rom: the website's own settings file is the one to send
    busy = true;
    startError = "";
    try {
      const game = picked.game;
      const suggested = await backend.playerFileName(game, name.trim());
      const path = await shell.pickSavePath(`Save your file for ${game}`, suggested);
      if (path) {
        await backend.savePlayerFile(game, name.trim(), chosenValues(), path);
        savedPath = path;
        step = 3;
      }
    } catch (e) {
      startError = (e as Error).message;
    }
    busy = false;
  }

  async function start() {
    if (!picked) return;
    if (forFriend) return makeFile();
    busy = true;
    startError = "";
    try {
      const values = chosenValues();
      // friends: a game with friends is remembered, not started, and goes on to Invite.
      // finished-rom: a game from the website's files takes its name from the settings file.
      const saved = settingsSite && siteFiles
        ? await backend.gameNewFromSite(picked.game, siteFiles.rom, siteFiles.settings, withFriends, runTitle)
        : withFriends
          ? await backend.friendsNew(picked.game, picked.recipe, name.trim(), values, runTitle)
          : await backend.gameNew(picked.game, picked.recipe, name.trim(), values, runTitle);
      onStarted(saved.id);
    } catch (e) {
      startError = (e as Error).message;
      busy = false;
    }
  }

  function onKey(e: KeyboardEvent) {
    if (e.key !== "Escape") return;
    // library-home: with a pick from the Library, step 2 is the first step here, so Escape leaves.
    if (step === 1 || step === 3 || (step === 2 && pick)) onDone(); else step = 1;
  }

  // library-home: the Library's pick starts at step 2. Runs once, at creation.
  // svelte-ignore state_referenced_locally
  if (pick) open(pick);
</script>

<svelte:window onkeydown={onKey} />

<div class="wrap">
  <FlowSteps at={step} last={forFriend ? "Send it" : "Play"} labels={withFriends ? FRIENDS_STEPS : undefined} />

  {#if step === 1}
    <h1 class="rounded">Which game do you want to play?</h1>
    <p class="sub muted">Pick one. These are the games pallago found on this computer.</p>

    {#if loading}
      <p class="row small muted"><Spinner label="Looking for games" /> Looking for games…</p>
    {:else}
      {#if playable.length === 0}
        <div class="card lead">
          <h2>pallago didn't find a game it can play yet</h2>
          <p class="small muted">Add the folder where you keep your ROMs, or install a supported PC game, then come back.</p>
          <button class="accent-button" onclick={addRomFolder}>Add a ROM folder…</button>
        </div>
      {/if}

      <div class="games" role="radiogroup" aria-label="Games">
        {#each playable as p (p.key)}
          <label class="game">
            <input type="radio" class="sr-only" name="game" value={p.key} bind:group={selected} />
            <span class={p.pair}><Tile size={40} radius={12}><Icon name="play" size={16} /></Tile></span>
            <b>{p.game}</b>
            <small class="muted">{p.note}</small>
            <span class="tick" aria-hidden="true"><Icon name="check" size={12} /></span>
          </label>
        {/each}
      </div>

      <div class="games">
        {#each needsRom as g (g.name)}
          <div class="game off">
            <span class="pair-join"><Tile size={40} radius={12}><Icon name="play" size={16} /></Tile></span>
            <span class="copy"><b>{g.name}</b><small class="muted">Needs its ROM</small></span>
            <button class="plain small strong" onclick={addRomFolder}>Add a ROM folder…</button>
          </div>
        {/each}
        {#each needsInstall as r (r.id)}
          <div class="game off">
            <span class="pair-player-file"><Tile size={40} radius={12}><Icon name="play" size={16} /></Tile></span>
            <span class="copy"><b>{r.game}</b><small class="muted">Install it in Steam first</small></span>
            <button class="plain small strong" onclick={() => chooseInstallFolder(r)}>Choose its folder…</button>
            {#if folderError[r.id]}<p class="small hint">{folderError[r.id]}</p>{/if}
          </div>
        {/each}
        <div class="game off">
          <span class="pair-library"><Tile size={40} radius={12}><Icon name="books" size={16} /></Tile></span>
          <span class="copy"><b>More games…</b><small class="muted">See every game and what each needs</small></span>
          <button class="plain small strong" onclick={onLibrary}>Open the library</button>
        </div>
      </div>
      {#if error}<p class="small hint" role="alert">{error}</p>{/if}
    {/if}

    <div class="foot">
      <button class="plain back" onclick={onDone}><Icon name="chevronLeft" size={12} /> Back</button>
      <button class="accent-button" disabled={!chosen} onclick={next}>Next</button>
    </div>
  {:else if step === 2 && picked}
    <h1 class="rounded">How do you want to play {picked.game}?</h1>

    {#if settingsSite}
      {@const site = settingsSite}
      <!-- finished-rom: the settings come from the website, so there is no options choice or name to type. -->
      <div class="card site">
        <p class="small">{site.about}</p>
        <div class="actions">
          <button class="second" onclick={() => void shell.openLink(site.site)}>Open {site.siteName}</button>
          {#if forFriend}
            <!-- finished-rom: the file to send the friend is the website's own settings file. -->
          {:else if siteFiles}
            <button class="second" onclick={chooseSiteFiles}>Choose other files…</button>
          {:else}
            <button class="accent-button" onclick={chooseSiteFiles}>Choose the two files…</button>
          {/if}
        </div>
        {#if forFriend}<p class="small">Send your friend the settings file (.yaml) the website gave you, then wait for their link.</p>{/if}
        {#if siteFiles}
          <p class="small">Name: {siteFiles.name}</p>
          <p class="small">Game: {fileName(siteFiles.rom)}</p>
          <p class="small">Settings: {fileName(siteFiles.settings)}</p>
        {/if}
        {#if siteError}<p class="hint" role="alert">{siteError}</p>{/if}
      </div>
    {:else}
    <p class="sub muted">You can't break anything here. The recommended settings make a good first run.</p>

    <div role="radiogroup" aria-label="Settings" class="options">
      <label class="opt">
        <input type="radio" class="sr-only" name="settings" value="recommended" bind:group={mode} />
        <span class="indicator" aria-hidden="true"></span>
        <span class="copy"><b>Recommended</b><span class="small muted">{`Archipelago's own settings for ${picked.game}. A good first run.`}</span></span>
      </label>
      <label class="opt">
        <input type="radio" class="sr-only" name="settings" value="choose" bind:group={mode}
          onchange={() => { if (!layout) void loadLayout(picked!.game); }} />
        <span class="indicator" aria-hidden="true"></span>
        <span class="copy"><b>Let me choose</b><span class="small muted">Open every setting for this game.</span></span>
      </label>
    </div>

    {#if mode === "choose"}
      <div class="card choose">
        {#if layout}
          <OptionsEditor {layout} bind:changes />
        {:else if layoutError}
          <p class="small hint">{layoutError}</p>
        {:else}
          <p class="row small muted"><Spinner label="Loading settings" /> Loading settings…</p>
        {/if}
      </div>
    {/if}

    <div class="card name-row">
      <label for="solo-name" class="small muted">Your name in the game</label>
      <input id="solo-name" class="field" autocomplete="off" spellcheck="false" bind:value={name} style="max-width: 220px" />
    </div>
    {#if name && nameProblem}<p class="small hint">{nameProblem}</p>{/if}
    {/if}
    {#if !forFriend}
      <div class="card name-row" style="margin-top: 8px">
        <label for="solo-title" class="small muted">Name this run (optional)</label>
        <input id="solo-title" class="field" autocomplete="off" spellcheck="false" maxlength="40" bind:value={runTitle} style="max-width: 220px" />
      </div>
      <p class="small muted" style="margin: 6px 4px 0">pallago picks a name if you leave this empty.</p>
    {/if}

    {#if startError}<p class="small hint" role="alert">{startError}</p>{/if}
    <div class="foot">
      <button class="plain back" onclick={() => (pick ? onDone() : (step = 1))}><Icon name="chevronLeft" size={12} /> Back</button>
      {#if !(forFriend && settingsSite)}
        <button class="accent-button" disabled={!canStart} onclick={start}>{forFriend ? "Make the file" : withFriends ? "Next" : "Start playing"}</button>
      {/if}
    </div>
  {:else if step === 3 && picked}
    <!-- invited: the file is made; the friend setting up the game needs it. -->
    <h1 class="rounded">Send this file to your friend</h1>
    <p class="sub muted">It holds your game, {picked.game}, and your settings. Your friend adds it to the game they are setting up.</p>
    <div class="card sent">
      <span class="pair-player-file"><Tile size={40} radius={12}><Icon name="check" size={16} /></Tile></span>
      <span class="copy">
        <b>Your file for {picked.game} is saved</b>
        <small class="muted">In {savedFolder}</small>
      </span>
      <div class="actions">
        <!-- invited: no Copy: the friend's side adds players from files, never from pasted text. -->
        <button class="accent-button" onclick={() => shell.showInFolder(savedPath)}>Show in folder</button>
      </div>
    </div>
    <p class="sub">When your friend sends you a link, come back to <b>I was invited</b> and paste it there.</p>
    {#if startError}<p class="small hint" role="alert">{startError}</p>{/if}
    <div class="foot">
      <button class="plain back" onclick={() => (step = 2)}><Icon name="chevronLeft" size={12} /> Back</button>
      <button class="accent-button" onclick={onDone}>Done</button>
    </div>
  {/if}
</div>

<style>
  .wrap { width: 660px; max-width: 100%; margin: 0 auto; padding: 26px 0; }
  h1 { font-size: 22px; margin-top: 18px; }
  .sub { font-size: 13px; margin-top: 3px; }
  h2 { font-size: 15px; font-weight: 600; }
  .small { font-size: 12px; }
  .strong { font-weight: 600; color: var(--accent-text); }
  .row { display: flex; align-items: center; gap: 8px; margin-top: 14px; }
  .lead { margin-top: 14px; padding: 16px; display: flex; flex-direction: column; align-items: flex-start; gap: 6px; }
  .foot { display: flex; justify-content: space-between; align-items: center; margin-top: 18px; }
  .copy { display: flex; flex-direction: column; gap: 2px; min-width: 0; }

  .games { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 12px; margin-top: 14px; }
  .game {
    position: relative; display: flex; flex-direction: column; align-items: flex-start; gap: 4px; padding: 14px;
    border-radius: 14px; background: var(--panel); border: 2px solid var(--separator); box-shadow: var(--shadow-rest);
    cursor: pointer; transform: translateY(0);
    transition: transform var(--dur-base) var(--ease-out), border-color var(--dur-base) var(--ease-out),
      background-color var(--dur-base) var(--ease-out);
  }
  .game:hover { transform: translateY(-3px); }
  .game :global(.tile) { margin-bottom: 10px; }
  .game b { display: block; margin-top: 0; font-size: 13px; }
  .game small { font-size: 12px; }
  .game:has(:focus-visible) { outline: 2px solid var(--focus); outline-offset: 2px; }
  .game:has(:checked) {
    border-color: var(--accent);
    background: linear-gradient(135deg, color-mix(in srgb, var(--green) 18%, var(--panel)), var(--panel));
  }
  .game:has(:checked) .tick { transform: scale(1); }
  .tick {
    position: absolute; top: 10px; right: 10px; width: 22px; height: 22px; border-radius: 50%;
    display: grid; place-items: center; background: var(--accent); color: var(--on-accent);
    transform: scale(0); transition: transform var(--dur-slow) var(--ease-spring);
  }
  .game.off { cursor: default; transform: none; }
  .game.off:hover { transform: none; }
  .game.off .plain { margin-top: 6px; }
  .game.off :global(.tile) { margin-bottom: 10px; }

  .options { display: flex; flex-direction: column; gap: 10px; margin-top: 14px; }
  .opt {
    position: relative; display: flex; gap: 12px; align-items: flex-start; padding: 12px; border-radius: 12px;
    border: 2px solid var(--separator); cursor: pointer;
    transition: border-color var(--dur-base) var(--ease-out), background-color var(--dur-base) var(--ease-out);
  }
  .opt:has(:checked) { border-color: var(--accent); background: color-mix(in srgb, var(--accent) 8%, transparent); }
  .opt:has(:focus-visible) { outline: 2px solid var(--focus); outline-offset: 2px; }
  .indicator { flex: none; width: 18px; height: 18px; border-radius: 50%; border: 2px solid var(--muted); margin-top: 1px; }
  .opt:has(:checked) .indicator { border: 6px solid var(--accent); }
  .opt .copy { gap: 2px; }
  .card.choose { display: flex; flex-direction: column; gap: 10px; padding: 16px; margin-top: 14px; }
  .card.name-row { display: flex; align-items: center; gap: 12px; padding: 14px 16px; margin-top: 14px; }
  .name-row label { flex: none; }
  .hint { margin-top: 6px; }
  .card.sent { display: flex; align-items: center; gap: 12px; padding: 14px 16px; margin-top: 14px; }
  .sent .copy { flex: 1; }
  .sent b { font-size: 13px; }
  .sent .actions { display: flex; align-items: center; gap: 12px; flex: none; }
  .back { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted); }
  .card.site { display: flex; flex-direction: column; align-items: flex-start; gap: 10px; padding: 16px; margin-top: 14px; }
  .site .actions { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; }
</style>
