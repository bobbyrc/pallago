<script lang="ts">
  import { onMount } from "svelte";
  import type { Backend, ChecklistItem, PlayView, RecipeProgress, Shell, StartView, StepState } from "../lib/api";
  import FlowSteps from "../lib/FlowSteps.svelte";
  import Icon from "../lib/Icon.svelte";
  import Spinner from "../lib/Spinner.svelte";
  // runfix-progress: the set-up step's stage and bar, as the Recipe screen shows them.
  import SetupStage from "../lib/SetupStage.svelte";

  // flows: the Play step. It starts a remembered game (or watches one that is starting) and shows its steps.
  // friends: `labels` is the four-step list of Play with friends; the Play step is the fourth.
  // friends: `onInvite` goes back to Invite, where a friend whose file is missing is shown.
  // runfix-flow: the game is online and set up, and Launch game starts it; the tracker can open before that.
  let { backend, shell, id, fromSolo, autoLaunch, reconnecting, onDone, onTracker, labels, onInvite, onRecipe }: {
    backend: Backend; shell: Shell; id: string; fromSolo: boolean; onDone: () => void; onTracker: () => void;
    // launch: one press of "Launch game" in Runs or the sidebar; the game launches once, when this visit's start is ready.
    autoLaunch: boolean;
    // the tracker is reconnecting to the game's room, so its sentences do not claim it follows the game.
    reconnecting: boolean;
    labels?: string[]; onInvite?: (id: string) => void;
    // runfix-flow: opens the PC game's own setup screen, where Remove setup is.
    onRecipe?: (recipe: string) => void;
  } = $props();

  let view = $state<StartView | null>(null);
  let playView = $state<PlayView | null>(null);
  let recipeId = $state<string | null>(null);
  let error = $state("");
  let copied = $state("");
  let savedPath = $state("");
  let coreError = $state("");
  let romError = $state("");
  let installing = $state(false);
  // invited: a game a friend runs keeps no settings file here, and may ask for a password or the friend's file.
  let joined = $state(false);
  let password = $state("");
  // runfix-progress: the latest stage of each recipe, kept by id, so one sent before `recipeId` is known is not lost.
  let stages = $state<Record<string, RecipeProgress>>({});

  const game = $derived(view?.game ?? "");
  const running = $derived(view?.running ?? false);
  const done = $derived(view?.done ?? false);
  // runfix-flow: online, set up and waiting for Launch game.
  const ready = $derived(view?.ready ?? false);
  const failed = $derived(view?.steps.some((s) => s.state.kind === "failed") ?? false);
  const fixByChecklist = $derived(view?.steps.some((s) => s.fix === "checklist") ?? false);
  // finished-rom: the website that makes this game's ROM; a settings game's ROM is one of the website's two files.
  const site = $derived(view?.site ?? null);
  const siteRom = $derived(site?.madeFrom === "settings" ? site : null);
  // The address is filled in by the start itself, so only the game's own checks are shown.
  const checks = $derived(
    (playView?.checklist ?? []).filter((c: ChecklistItem) => !c.done && c.row !== "roomAddress" && c.row !== "unsupported"));
  // runfix-progress: a stage shows only while the set-up step runs and no question is open; the download
  // before "Allow and continue" would otherwise stay on screen while pallago waits for the answer.
  const settingUp = $derived(view?.steps.some((s) => s.step === "setUp" && s.state.kind === "running") === true && !view?.ask);
  // rom-onboarding: a ROM game's stage comes on the view itself; a recipe's comes from its own events.
  const stage = $derived(settingUp ? (view?.setup ?? (recipeId ? stages[recipeId] ?? null : null)) : null);
  $effect(() => { if (!settingUp) stages = {}; });

  // One press of "Launch game": the game launches once, when the start THIS visit asked for is ready. "asked" waits to see that
  // start running, so a ready view the core still holds from an earlier start never launches.
  let auto: "off" | "asked" | "started" = "off";
  function launchWhenReady(v: StartView) {
    if (auto === "off") return;
    if (v.running && !v.ready) { auto = "started"; return; }
    if (auto !== "started") return;
    auto = "off";   // ready, failed, refused or stopped: from here the normal buttons apply
    if (v.ready && !v.running && !v.done) void launch();
  }
  let launching = $state(false);
  let titleEl = $state<HTMLHeadingElement>();

  onMount(() => {
    // The Launch game button the press came from is gone, so the heading takes focus.
    if (autoLaunch) titleEl?.focus();
    const stop = backend.onEvent((e) => {
      if (e.kind === "start" && e.value.gameId === id) { view = e.value; launchWhenReady(e.value); }
      if (e.kind === "play") playView = e.value;
      // runfix-progress: a stage sent while not setting up (late, or during a question) would show stale on the next run.
      if (e.kind === "recipeProgress" && settingUp) stages[e.value.id] = e.value.progress;
    });
    void load();
    return stop;
  });

  async function load() {
    try {
      const saved = (await backend.games()).find((g) => g.id === id);
      if (saved?.start.kind === "recipe") recipeId = saved.start.id;
      joined = saved?.joined ?? false;
      const v = await backend.gameStartView();
      if (v?.gameId === id) view ??= v;
      // The game is already starting when it was just created; a remembered game starts here.
      if (!fromSolo && !(v?.gameId === id && v.running)) {
        if (autoLaunch) auto = "asked";
        await backend.gameStart(id);
      }
    } catch (e) {
      error = (e as Error).message;
      auto = "off";
    }
  }

  function markLabel(s: StepState) {
    return s.kind === "done" ? "Done" : s.kind === "running" ? "In progress" : s.kind === "failed" ? "Failed" : "Not done yet";
  }

  async function retry() {
    error = "";
    try { await backend.gameStart(id); } catch (e) { error = (e as Error).message; }
  }

  // runfix-flow: starts the game of a ready start; its Launch step's fix is this too.
  async function launch() {
    if (launching) return;
    launching = true;
    error = "";
    try { await backend.gameLaunch(id); } catch (e) { error = (e as Error).message; } finally { launching = false; }
  }

  // The core ignores a cancel once the start is ready, so a ready event still on its way must find the launch turned off.
  function stopStart() {
    auto = "off";
    void backend.gameCancel();
  }

  async function chooseFolder() {
    error = "";
    const path = await shell.pickFolder(`Choose the folder ${game} is installed in`);
    if (!path || !recipeId) return;
    try {
      await backend.recipeChooseFolder(recipeId, path);
      await backend.gameStart(id);
    } catch (e) { error = (e as Error).message; }
  }

  // invited:
  async function sendPassword() {
    error = "";
    try { await backend.gameSetPassword(id, password); } catch (e) { error = (e as Error).message; }
  }

  async function chooseFriendsFile() {
    error = "";
    const picked = await shell.pickFiles(
      siteRom ? `Choose your ${game} ROM from ${siteRom.siteName}` : `Choose the file your friend sent for ${game}`, [], false);
    if (!picked?.[0]) return;
    try { await backend.gameAddFile(id, picked[0]); } catch (e) { error = (e as Error).message; }
  }

  async function chooseRetroArch() {
    const picked = await shell.pickFiles("Choose RetroArch", [], false);
    if (picked?.[0]) await backend.playChooseRetroarch(picked[0]);
  }

  async function installCore() {
    installing = true;
    try { await backend.playInstallCore(); coreError = ""; } catch (e) { coreError = (e as Error).message; }
    installing = false;
  }

  async function chooseRom() {
    const picked = await shell.pickFiles("Choose your ROM", [], false);
    if (!picked?.[0]) return;
    try { await backend.playChooseRom(picked[0]); romError = ""; } catch (e) { romError = (e as Error).message; }
  }

  const rowError = (item: ChecklistItem) => (item.row === "core" ? coreError : item.row === "rom" ? romError : "");

  async function answer(yes: boolean) {
    error = "";
    try {
      await backend.gameAnswer(yes);
      if (!yes) onDone();
    } catch (e) { error = (e as Error).message; }
  }

  /** Copies one value and marks its row "Copied" until another copy. */
  async function copy(key: string, text: string) {
    await shell.copyText(text);
    copied = key;
  }

  async function saveSettings() {
    if (!view?.details) return;
    const path = await shell.pickSavePath("Save your settings file", `${view.details.slot}.yaml`);
    if (!path) return;
    try {
      await backend.gameSaveSettings(id, path);
      savedPath = path;
    } catch (e) { error = (e as Error).message; }
  }

  async function forget() {
    error = "";
    try {
      await backend.gameForget(id);
      onDone();
    } catch (e) { error = (e as Error).message; }
  }

  const heading = $derived(
    done ? `${game} is running` : failed ? "Something needs your attention" : ready ? `${game} is ready` : "Getting everything ready…");
  const subline = $derived(
    done ? (view?.inGame ? "One step in the game, then you're in." : reconnecting ? "The tracker is reconnecting." : "The tracker is following your game.")
      : failed ? "Fix the step below, then try again."
        : ready ? (view?.inGame ? "Launch it, then one step in the game." : reconnecting ? "Launch it when you're ready. The tracker is reconnecting." : "Launch it when you're ready. The tracker is already following your game.")
          : "This takes about a minute the first time.");
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Escape" && !running) onDone(); }} />

{#snippet mark(state: StepState, number: number)}
  <span class="mark {state.kind}" role="img" aria-label={markLabel(state)}>
    {#if state.kind === "done"}<Icon name="check" size={11} />
    {:else if state.kind === "running"}<span class="spinner small"></span>
    {:else if state.kind === "failed"}<Icon name="exclamation" size={11} />
    {:else}{number}{/if}
  </span>
{/snippet}

{#snippet copyRow(label: string, value: string)}
  <div class="link">
    <span class="label">{label}</span>
    <code>{value}</code>
    <button class="plain small strong" aria-label="Copy the {label.toLowerCase()}" onclick={() => copy(label, value)}>
      {copied === label ? "Copied" : "Copy"}
    </button>
  </div>
{/snippet}

<div class="wrap">
  {#if fromSolo}<FlowSteps at={labels ? 4 : 3} {labels} />{/if}
  <h1 class="rounded" tabindex="-1" bind:this={titleEl}>{heading}</h1>
  <p class="sub muted">{subline}</p>

  {#if view}
    <div class="card steps">
      <ol class="rows">
        {#each view.steps as step, i (step.step)}
          <li>
            {@render mark(step.state, i + 1)}
            <div class="text">
              <div class="title">{step.title}</div>
              <div class="detail" class:hint={step.state.kind === "failed"}>
                {step.state.kind === "failed" ? step.state.message : step.detail}
              </div>
              <!-- runfix-progress: -->
              {#if step.step === "setUp" && stage}<div class="stage"><SetupStage progress={stage} fallback={stage.stage} spinner={false} /></div>{/if}
            </div>
            {#if step.state.kind === "failed" && step.fix}
              <div class="fix">
                {#if step.fix === "chooseFolder"}
                  <button class="accent-button" onclick={chooseFolder}>Choose its folder…</button>
                {:else if step.fix === "forget"}
                  <button class="accent-button" onclick={forget}>Forget this game</button>
                <!-- invited: -->
                {:else if step.fix === "password"}
                  <form class="row password" onsubmit={(e) => { e.preventDefault(); void sendPassword(); }}>
                    <input class="field" type="password" aria-label="Password from your friend" placeholder="Password" autocomplete="off" bind:value={password} />
                    <button class="accent-button" type="submit" disabled={!password}>Join</button>
                  </form>
                {:else if step.fix === "chooseFile"}
                  <button class="accent-button" onclick={chooseFriendsFile}>{siteRom ? "Choose file…" : "Choose the file…"}</button>
                  {#if siteRom}<button class="plain muted tiny" onclick={() => shell.openLink(siteRom.site)}>Open {siteRom.siteName}</button>{/if}
                <!-- friends: -->
                {:else if step.fix === "invite" && onInvite}
                  <button class="accent-button" onclick={() => onInvite(id)}>Back to your friends</button>
                <!-- runfix-flow: the launch step failed. -->
                {:else if step.fix === "launch"}
                  <button class="accent-button" onclick={launch}>Try again</button>
                {:else}
                  <button class="accent-button" onclick={retry}>Try again</button>
                {/if}
              </div>
            {/if}
          </li>
        {/each}
      </ol>
    </div>
  {/if}

  <!-- friends: the link the friends paste. A game on this computer is reachable only through the router. -->
  {#if view?.invite}
    <div class="card in-game" aria-label="Your game's link">
      <p class="small">Send everyone this link. Your friends paste it in pallago under "I was invited".</p>
      {@render copyRow("Link", view.invite)}
      {#if /^https?:\/\//.test(view.invite)}
        <p class="small muted">Friends whose game needs a file get it from this link.</p>
      {:else}
        <p class="small muted">Friends on other networks can join only if your router forwards this port to this computer.</p>
      {/if}
    </div>
  {/if}

  <!-- friends: on this computer, the file each friend's game needs, to send them with the link. -->
  {#if view?.friendFiles.length}
    <div class="card in-game" role="region" aria-label="Files for your friends">
      <div class="title">Files for your friends</div>
      <p class="small muted">Send each friend their file. pallago asks them for it when they join.</p>
      <ul class="files-for">
        {#each view.friendFiles as file (file.path)}
          <li class="link">
            <span class="small">The file for {file.name}</span>
            <button class="plain small strong" onclick={() => shell.showInFolder(file.path)}>Show in folder</button>
          </li>
        {/each}
      </ul>
    </div>
  {/if}

  {#if fixByChecklist && checks.length}
    <div class="card checklist">
      {#each checks as item (item.row)}
        <div class="todo">
          <div class="text">
            <div class="title">{item.title}</div>
            <div class="detail" class:hint={rowError(item) !== ""}>{rowError(item) || item.detail}</div>
          </div>
          <div class="fix">
            {#if item.row === "retroArch"}
              <button class="accent-button" onclick={() => shell.openLink("https://www.retroarch.com/?page=platforms")}>Get RetroArch</button>
              <button class="plain muted tiny" onclick={chooseRetroArch}>I have it elsewhere…</button>
            {:else if item.row === "core"}
              {#if installing}<Spinner label="Installing" />
              {:else}<button class="accent-button" onclick={installCore}>Install</button>{/if}
            {:else if item.row === "rom"}
              <button class="accent-button" onclick={chooseRom}>Choose file…</button>
              {#if site}
                <button class="plain muted tiny" onclick={() => shell.openLink(site.site)}>Open {site.siteName}</button>
                {#if site.madeFrom === "patch"}
                  <button class="plain muted tiny" onclick={() => playView && shell.showInFolder(playView.patch.path)}>Show the game's file</button>
                {/if}
              {/if}
            {/if}
          </div>
        </div>
      {/each}
    </div>
  {/if}

  {#if view?.ask}
    {@const ask = view.ask}
    {#if ask.kind === "replace"}
      <div class="ask" role="group" aria-label={ask.message}>
        <b>{ask.message}</b>
        <div class="row">
          <button class="accent-button" onclick={() => answer(true)}>Stop it and start this one</button>
          <button class="plain small muted" onclick={() => answer(false)}>Not now</button>
        </div>
      </div>
    {:else if ask.kind === "leave"}
      <div class="ask" role="group" aria-label={ask.message}>
        <b>{ask.message}</b>
        <div class="row">
          <button class="accent-button" onclick={() => answer(true)}>Leave and start</button>
          <button class="plain small muted" onclick={() => answer(false)}>Stay</button>
        </div>
      </div>
    {:else if ask.kind === "allow"}
      {@const plan = ask.plan}
      <div class="ask" role="group" aria-label="pallago needs to add files to your {game} folder.">
        <b>pallago needs to add files to your {game} folder.</b>
        <p class="small muted">Everything it changes is recorded, and Remove setup puts it back.</p>
        <details class="files">
          <summary>Show the list</summary>
          <ul class="small">
            {#each plan.add as path (path)}<li>Adds {path}</li>{/each}
            {#each plan.replace as path (path)}<li>Replaces {path}</li>{/each}
            {#each plan.runs as run, i (i)}<li>Runs {run.program} from {run.release}</li>{/each}
            {#each plan.notes as note (note)}<li>{note}</li>{/each}
          </ul>
          <p class="small muted">In {plan.folder}</p>
        </details>
        <div class="row">
          <button class="accent-button" onclick={() => answer(true)}>Allow and continue</button>
          <button class="plain small muted" onclick={() => answer(false)}>Not now</button>
        </div>
      </div>
    {:else if ask.kind === "installRetroArch"}
      <!-- rom-onboarding: no RetroArch on this computer; pallago downloads the official build after this OK. -->
      <div class="ask" role="group" aria-label="pallago needs RetroArch to run {game}.">
        <b>pallago needs RetroArch to run {game}.</b>
        <p class="small muted">RetroArch is the free emulator that plays the game. pallago downloads the official RetroArch {ask.version} ({Math.round(ask.size / 1048576)} MB) and keeps it in its own folder. If you install RetroArch yourself later, pallago uses yours.</p>
        <details class="files">
          <summary>Where it goes</summary>
          <p class="small muted">{ask.folder}</p>
        </details>
        <div class="row">
          <button class="accent-button" onclick={() => answer(true)}>Download and continue</button>
          <button class="plain small muted" onclick={() => answer(false)}>Not now</button>
        </div>
      </div>
    {:else if ask.kind === "installSni"}
      <!-- snes-sni: no SNI in pallago's folder yet; pallago downloads the official SNI after this OK, and RetroArch too when it is missing. -->
      <div class="ask" role="group" aria-label={ask.retroarch ? `pallago needs RetroArch and SNI to run ${game}.` : `pallago needs SNI to run ${game}.`}>
        <b>{ask.retroarch ? `pallago needs RetroArch and SNI to run ${game}.` : `pallago needs SNI to run ${game}.`}</b>
        {#if ask.retroarch}
          <p class="small muted">RetroArch is the free emulator that plays the game. pallago downloads the official RetroArch {ask.retroarch.version} ({Math.round(ask.retroarch.size / 1048576)} MB) and keeps it in its own folder. If you install RetroArch yourself later, pallago uses yours.</p>
        {/if}
        <p class="small muted">SNI is a small free program that lets Archipelago see what happens in a Super Nintendo game, so the items you find reach the room. pallago downloads the official SNI {ask.version} ({Math.round(ask.size / 1048576)} MB), runs it only while you play, and keeps it in its own folder.</p>
        <details class="files">
          <summary>Where it goes</summary>
          {#if ask.retroarch}<p class="small muted">{ask.retroarch.folder}</p>{/if}
          <p class="small muted">{ask.folder}</p>
        </details>
        <div class="row">
          <button class="accent-button" onclick={() => answer(true)}>Download and continue</button>
          <button class="plain small muted" onclick={() => answer(false)}>Not now</button>
        </div>
      </div>
    {/if}
  {/if}

  {#if (ready || done) && view?.inGame}
    {@const g = view.inGame}
    <div class="card in-game">
      <p class="small">One step in the game: {g.note}</p>
      {@render copyRow("Server", g.server)}
      {@render copyRow("Name", g.name)}
      {#if g.password}{@render copyRow("Password", g.password)}{/if}
    </div>
  {/if}

  {#if error}<p class="hint" role="alert">{error}</p>{/if}

  <div class="foot">
    {#if running && !ready}
      <button class="plain small muted" onclick={stopStart}>Stop</button>
    {:else}
      <button class="plain back" onclick={onDone}><Icon name="chevronLeft" size={12} /> Home</button>
    {/if}
    <!-- runfix-flow: before launch the tracker is a quiet link beside Launch game. -->
    {#if ready && !done}
      <div class="launch-group">
        <button class="plain small muted" disabled={running} onclick={onTracker}>Open the tracker</button>
        {#if !failed}<button class="accent-button" disabled={running || launching} onclick={launch}>Launch game</button>{/if}
      </div>
    {:else}
      <button class="accent-button" disabled={!done} onclick={onTracker}>Open the tracker</button>
    {/if}
  </div>

  <details class="details">
    <summary>Details (the Archipelago words for this)</summary>
    {#if view?.details}
      {@const d = view.details}
      {@render copyRow("Room address", d.address)}
      {@render copyRow("Slot name", d.slot)}
      <p>{d.password ? `Password: ${d.password}` : "No password"}</p>
      {#if d.seed}<p>Seed <code>{d.seed}</code></p>{/if}
      {#if !joined}
        <div class="row">
          <button class="plain strong" onclick={saveSettings}>Save my settings file…</button>
          {#if savedPath}
            <span>Saved to <code>{savedPath}</code></span>
            <button class="plain strong" onclick={() => shell.showInFolder(savedPath)}>Show in folder</button>
          {/if}
        </div>
      {/if}
    {:else}
      <p>The Archipelago details appear once your game is online.</p>
    {/if}
    <!-- runfix-flow: Remove setup opens the PC game's own setup screen. -->
    <div class="row">
      {#if recipeId && onRecipe}
        {@const rid = recipeId}
        <button class="plain strong" disabled={running} onclick={() => onRecipe?.(rid)}>Remove setup…</button>
      {/if}
      <button class="plain strong" disabled={running} onclick={forget}>Forget this game</button>
    </div>
  </details>
</div>

<style>
  .wrap { width: 660px; max-width: 100%; margin: 0 auto; padding: 26px 0; }
  h1 { font-size: 22px; margin-top: 18px; }
  h1:focus { outline: none; }   /* focused by a launch from Runs or the sidebar, not by a key */
  .sub { font-size: 13px; margin-top: 3px; }
  .small { font-size: 12px; }
  .tiny { font-size: 11px; }
  .strong { font-weight: 600; color: var(--accent-text); }
  .row { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; margin-top: 10px; }
  .hint { margin-top: 10px; }
  .foot { display: flex; justify-content: space-between; align-items: center; margin-top: 18px; }
  .back { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted); }
  .steps, .checklist { margin-top: 14px; padding: 0; overflow: hidden; }
  .rows { list-style: none; margin: 0; padding: 0; }
  .rows li, .todo { display: flex; align-items: center; gap: 12px; padding: 11px 14px; }
  .rows li + li, .todo + .todo { border-top: 1px solid var(--separator); }
  .text { flex: 1; display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .title { font-size: 13px; font-weight: 600; }
  .detail { font-size: 12px; color: var(--muted); }
  .detail.hint { color: var(--hint); }
  .fix { display: flex; flex-direction: column; align-items: flex-end; gap: 4px; flex: none; }
  .mark {
    width: 22px; height: 22px; border-radius: 50%; flex: none; display: grid; place-items: center;
    font-size: 11px; font-weight: 700;
  }
  .mark.done { background: var(--accent); color: var(--on-accent); }
  .mark.running { background: var(--track); }
  .mark.failed { background: var(--hint); color: var(--on-accent); }
  .mark.waiting { border: 1.5px solid var(--muted); color: var(--muted); }
  .spinner.small { width: 11px; height: 11px; border-width: 1.5px; }
  .ask {
    margin-top: 10px; padding: 12px; border-radius: 12px; display: flex; flex-direction: column; gap: 6px;
    background: color-mix(in srgb, var(--gold) 14%, transparent);
    border: 1px solid color-mix(in srgb, var(--gold) 45%, transparent);
  }
  .in-game { margin-top: 14px; padding: 14px 16px; display: flex; flex-direction: column; gap: 8px; }
  .link { display: flex; align-items: center; gap: 8px; }
  .label { flex: none; width: 70px; font-size: 12px; color: var(--muted); }
  .link code {
    flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; font-size: 12px;
    background: var(--window); border: 1px solid var(--separator); border-radius: 9px; padding: 7px 10px;
  }
  .files-for { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  .files-for .link { justify-content: space-between; }
  .password { margin-top: 0; flex-wrap: nowrap; }
  .password .field { width: 150px; }
  .details { margin-top: 14px; font-size: 12px; color: var(--muted); display: flex; flex-direction: column; gap: 8px; }
  .details code { color: var(--text); }
  .details summary { cursor: pointer; }
  /* The allow question's list is a plain disclosure line, not a field. */
  .files summary { font-size: 12px; color: var(--accent-text); cursor: pointer; border: none; background: none; padding: 0; }
  .details > p, .details > .link { margin: 0; }
  /* runfix-flow: the quiet tracker link and Launch game, side by side. */
  .launch-group { display: flex; gap: 10px; align-items: center; }
  /* runfix-progress: the set-up stage sits under its step's detail. */
  .stage { margin-top: 6px; }
</style>
