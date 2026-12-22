<script lang="ts">
  import { onMount, tick } from "svelte";
  import type { RunsSort, SavedGame, SessionView } from "./lib/api";
  import { inTauri, params, type Connection } from "./lib/backend";
  import { currentOs } from "./lib/os";
  import { afterStatusChange, chatOnScreen, inRoom, onRetroarchClosed, screenFor, type Destination, type HomePage, type Section } from "./lib/routing";
  import { guardJoins, type Leave } from "./lib/leave";
  import LeaveQuestion from "./lib/LeaveQuestion.svelte";
  import { liveOf } from "./lib/runs";
  import Join from "./screens/Join.svelte";
  import PlayerFile from "./screens/PlayerFile.svelte";
  import Host from "./screens/Host.svelte";
  import Play from "./screens/Play.svelte";
  import Sidebar from "./screens/Sidebar.svelte";
  import Tracker from "./screens/Tracker.svelte";
  import Activity from "./screens/Activity.svelte";
  import Items from "./screens/Items.svelte";
  import Hints from "./screens/Hints.svelte";
  import Chat from "./screens/Chat.svelte";
  // library:
  import Library from "./screens/Library.svelte";
  import Runs from "./screens/Runs.svelte";
  // community:
  import Community from "./screens/Community.svelte";
  // overlay:
  import Overlay from "./screens/Overlay.svelte";
  // recipes:
  import Recipe from "./screens/Recipe.svelte";
  // flows:
  import AdvancedMenu from "./lib/AdvancedMenu.svelte";
  import PlayAlone from "./screens/PlayAlone.svelte";
  import Starting from "./screens/Starting.svelte";
  // friends:
  import Inviting from "./screens/Inviting.svelte";
  import { FRIENDS_STEPS } from "./lib/routing";
  // twitch-screen:
  import Twitch from "./screens/Twitch.svelte";
  import { backLabel } from "./lib/routing";
  // invited:
  import Invited from "./screens/Invited.svelte";
  // polish:
  import { fade, fly } from "svelte/transition";
  import Celebration from "./lib/Celebration.svelte";
  import { BASE, SLOW, ms } from "./lib/motion";

  let { connection, screen = "home" }: { connection: Connection; screen?: string } = $props();
  // svelte-ignore state_referenced_locally
  const { backend, shell } = connection;

  const SAMPLE_PATCH = "/home/player/Downloads/AP_12345_P1_Bridge.apemerald";
  const initial: Record<string, Destination> = {
    join: { kind: "join", resume: null },
    playerFile: { kind: "playerFile" },
    host: { kind: "host" },
    play: { kind: "play", path: SAMPLE_PATCH },
    // community:
    community: { kind: "community", file: null },
    // overlay:
    overlay: { kind: "overlay" },
    // recipes:
    recipe: { kind: "recipe", id: "stardew-valley" },
    // flows:
    // library-home: the screens opened by hand (/screen=solo) start from a sample game.
    solo: { kind: "solo", pick: { game: "Stardew Valley", recipe: "stardew-valley" } },
    // twitch-screen:
    twitch: { kind: "twitch" },
    // invited:
    invited: { kind: "invited", file: null },
    noLink: { kind: "noLink" },
    // friends:
    friendsPick: { kind: "friendsPick", pick: { game: "Stardew Valley", recipe: "stardew-valley" } },
    inviting: { kind: "inviting", id: "g1" },
  };

  let session = $state<SessionView | null>(null);
  // svelte-ignore state_referenced_locally
  let destination = $state<Destination | null>(initial[screen] ?? null);
  // library-home: the first screen's two pages. Until games() answers, neither page shows (page stays null).
  // svelte-ignore state_referenced_locally
  let page = $state<HomePage | null>(screen === "runs" || screen === "games" ? screen : null);
  let runs = $state<SavedGame[] | null>(null);   // the last good list the Runs page has, kept while a refresh fails
  let failed = $state(false);                    // the last read of the runs failed
  // The Runs page's order. The first list waits for the stored one, so the page never re-sorts after it opens.
  let sort = $state<RunsSort>("recent");
  const storedSort = backend.runsSort().then((s) => { sort = s; }, () => {});
  let saving: Promise<unknown> = storedSort;     // one save at a time, so the last choice is the one kept
  function chooseSort(s: RunsSort) {
    sort = s;
    saving = saving.then(() => backend.setRunsSort(s)).catch(() => {});
  }
  let reads = 0;                                 // only the newest read counts, so an older one still in flight cannot win
  async function refreshRuns() {
    const mine = ++reads;
    try {
      const [list] = await Promise.all([backend.games(), storedSort]);
      if (mine !== reads) return;
      runs = list;
      failed = false;
    } catch {
      if (mine !== reads) return;
      failed = true;
    }
    // The first read that counts picks the first page, so an overtaken one cannot choose from an empty list.
    page ??= runs?.length ? "runs" : "games";
  }
  const live = $derived(liveOf(session, runs));
  // A page opened by hand (screen=runs or games) shows even when the fake starts connected.
  // svelte-ignore state_referenced_locally
  let away = $state(screen === "runs" || screen === "games");   // the player left the tracker for a page while connected
  // The Play screen to come back to when RetroArch closes while the player is away: remembered until they open the tracker.
  let closedPatch: string | null = null;
  // A question about leaving the live connection, and the join or start waiting on its answer.
  let leaving = $state<{ q: Leave; answer: (yes: boolean) => void } | null>(null);
  function ask(q: Leave): Promise<boolean> {
    leaving?.answer(false);
    return new Promise((answer) => { leaving = { q, answer }; });
  }
  // Joins and starts made from Join, Host, Play and Recipe ask before they leave the live connection.
  const joins = guardJoins(backend, () => session, () => live?.name ?? "", ask);

  // chat: the middle pane, and the last chat message seen there (lines from players since then count as unread).
  let section = $state<Section>("tracker");
  let seenChat = $state(-1);

  function apply(next: SessionView) {
    const prev = session;
    if (prev) ({ destination, page, away } = afterStatusChange({ destination, page, away }, prev.status, next.status));
    // A new connection is not a patch the player closed RetroArch on.
    if (next.status.kind === "connected" && !(prev && inRoom(prev.status))) closedPatch = null;
    if (!inRoom(next.status)) { section = "tracker"; seenChat = -1; }
    session = next;
    const changed = prev
      ? prev.status.kind !== next.status.kind || prev.room !== next.room || prev.slotName !== next.slotName || prev.finished !== next.finished
      : inRoom(next.status);
    // Once the room is left, no run is live until the list is read again, so the next connection starts clean.
    if (changed && !inRoom(next.status)) runs = runs?.map((g) => (g.live ? { ...g, live: false } : g)) ?? null;
    if (changed) void refreshRuns();
  }

  const lastChat = $derived(session?.chat.at(-1)?.id ?? -1);
  const unread = $derived(session ? session.chat.filter((m) => m.id > seenChat && m.kind === "Chat").length : 0);

  onMount(() => {
    const stopEvents = backend.onEvent((e) => { if (e.kind === "session") apply(e.value); });
    // A patch file opened from the file manager goes to Play, as the Swift app's onOpenURL does.
    const stopFiles = shell.onOpenFiles(async (paths) => {
      for (const path of paths) {
        if (await backend.isPatchFile(path)) { destination = { kind: "play", path }; return; }
        // community: a game file opens the Community screen's confirmation.
        if (await backend.isWorldFile(path)) { destination = { kind: "community", file: path }; return; }
      }
    });
    // The first answer also reads the runs when a connection is already up, so the header button can name the run.
    backend.session().then((s) => { if (!session) { session = s; if (inRoom(s.status)) void refreshRuns(); } });
    if (page === null) void refreshRuns();
    // play: when the player closes RetroArch, Play comes back so they can start the game again, unless they are away on a page.
    let closed = false;
    const stopPlay = backend.onEvent((e) => {
      if (e.kind !== "play") return;
      if (e.value.retroarchClosed && !closed) {
        const next = onRetroarchClosed(destination, away);
        if (next === "open") destination = { kind: "play", path: e.value.patch.path };
        else if (next === "remember") closedPatch = e.value.patch.path;
      }
      if (!e.value.retroarchClosed) closedPatch = null;
      closed = e.value.retroarchClosed;
    });
    // "running" (a game pallago started and not yet ended) and "starting" are only in the list, so read it again whenever a PC game's, a ROM game's or a start's value changes.
    const seenRunning = new Map<string, boolean>();
    const stopRunning = backend.onEvent((e) => {
      if (e.kind !== "play" && e.kind !== "recipe" && e.kind !== "start") return;
      const key = e.kind === "recipe" ? e.value.id : e.kind;
      if (seenRunning.get(key) !== e.value.running) void refreshRuns();
      seenRunning.set(key, e.value.running);
    });
    return () => { stopEvents(); stopFiles(); stopPlay(); stopRunning(); };
  });

  const status = $derived(session?.status ?? { kind: "idle" as const });
  // The game's name in a room, else "pallago"; the address is under Details. The strip shows it, and so does the native window title.
  // flows: while Starting is open, the bar stays "pallago" so the session address does not show there.
  const title = $derived(inRoom(status) && !away && session?.game && destination?.kind !== "starting" ? session.game : "pallago");
  $effect(() => { void shell.setWindowTitle(title); });
  const which = $derived(screenFor(destination, status, away));
  $effect(() => { if (chatOnScreen(which, section)) seenChat = lastChat; });
  const back = () => { destination = null; };
  // Home from the tracker's Back: the first screen shows, and the tracker stays connected behind it.
  async function toHome() {
    away = true;
    page ??= "runs";
    await tick();
    document.querySelector<HTMLElement>(".pages [aria-current='page']")?.focus();
  }
  // Header button, row, details and Starting's "Open the tracker": back to the tracker, or to the RetroArch Play screen if it closed.
  async function openTracker() {
    away = false;
    destination = closedPatch ? { kind: "play", path: closedPatch } : null;
    closedPatch = null;
    // A run whose game was joined by hand starts with no session event, so the sidebar reads its title here.
    void refreshRuns();
    await tick();
    document.querySelector<HTMLElement>(".sidebar [aria-current='page'], .play .back")?.focus();
  }
  // Starting's Done: the run is on Runs, and a connected tracker stays one step away.
  async function leaveStarting() {
    destination = null;
    page = "runs";
    away = inRoom(status);
    await tick();
    document.querySelector<HTMLElement>(".pages [aria-current='page']")?.focus();
  }
  // Runs' and the sidebar's "Launch game": Starting opens and launches the game by itself once this run's start is ready.
  function launchRun(id: string) { destination = { kind: "starting", id, fromSolo: false, launch: true }; }
  // A screen opened from the first screen's menu or Starting is not the tracker, so its Home goes to the first screen while connected.
  function openFrom(d: Destination) {
    away = inRoom(status);
    destination = d;
  }
  // library-home: a run being started or invited to is on the Runs page, so Home shows it there.
  $effect.pre(() => { if (destination?.kind === "starting" || destination?.kind === "inviting") page = "runs"; });
  // The Runs and Games switch moves focus to the page it chose, since the pressed switch is replaced.
  async function goPage(p: HomePage) {
    page = p;
    await tick();
    document.querySelector<HTMLElement>(".pages [aria-current='page']")?.focus();
  }
  // The first screen's handlers, shared by both of its pages.
  const home = {
    onPage: goPage,
    onInvited: () => (destination = { kind: "invited", file: null }),
    onPatch: (path: string) => (destination = { kind: "invited", file: path }),
    onWorld: (file: string) => (destination = { kind: "community", file }),
    onHostFile: async (path: string) => { await backend.hostAdd([path]); destination = { kind: "host" }; },
  };
  // A run still collecting its friends goes back to Invite, unless it is already starting.
  async function openRun(id: string) {
    const saved = (await backend.games().catch(() => [])).find((g) => g.id === id);
    destination = saved?.collecting && !saved.starting ? { kind: "inviting", id } : { kind: "starting", id, fromSolo: false, launch: false };
  }
  // In the macOS app the title bar is an overlay under the traffic lights, so the strip leaves room for them.
  const macInset = inTauri() && currentOs() === "macos";
  // Windows and Linux draw a native title bar, so the strip would be a second one.
  const showTitleBar = params().titleBar && (!inTauri() || currentOs() === "macos");

  // polish: screen changes. Home is the root; going back to it slides the other way. A new key is a new screen.
  const view = $derived(which === "destination" && destination ? `${destination.kind}` : which);
  let depth = 0;
  let backwards = $state(false);
  $effect.pre(() => {
    const next = view === "home" ? 0 : 1;
    backwards = next < depth;
    depth = next;
  });
  const ease = (t: number) => 1 - Math.pow(1 - t, 3);   // the --ease-out curve, near enough for a slide
  function arrive(node: Element) {
    return fly(node, { x: backwards ? -18 : 18, duration: ms(SLOW), easing: ease });
  }
  function leave(node: Element) {
    (node as HTMLElement).style.pointerEvents = "none";
    (node as HTMLElement).setAttribute("inert", "");
    return fade(node, { duration: ms(BASE - 60) });
  }

  // polish: always-on motion waits while the window is hidden.
  onMount(() => {
    const hidden = () => document.documentElement.classList.toggle("window-hidden", document.hidden);
    document.addEventListener("visibilitychange", hidden);
    return () => document.removeEventListener("visibilitychange", hidden);
  });
</script>

<div class="window" class:no-title-bar={!showTitleBar}>
  {#if showTitleBar}
    <header class="title-bar" class:mac-inset={macInset} data-tauri-drag-region>
      <span data-tauri-drag-region>{title}</span>
      <!-- flows: the menu for people who know Archipelago. It is not a drag region. -->
      {#if which !== "tracker"}
        <div class="advanced-slot"><AdvancedMenu {backend} onOpen={openFrom} /></div>
      {/if}
    </header>
  {/if}
  <div class="drift" aria-hidden="true"></div>
  <!-- flows: with no title bar (Windows and Linux), the menu floats over Home instead. -->
  {#if !showTitleBar && which === "home"}
    <div class="advanced-floating"><AdvancedMenu {backend} onOpen={openFrom} /></div>
  {/if}
  <main class="content">
    {#key view}
    <div class="view" in:arrive out:leave>
    {#if which === "destination" && destination}
      {#if destination.kind === "join"}
        <Join backend={joins} {status} resume={destination.resume} onDone={back} />
      {:else if destination.kind === "playerFile"}
        <PlayerFile {backend} {shell} onDone={back} />
      {:else if destination.kind === "host"}
        <Host backend={joins} {shell} {status} onDone={back} />
      {:else if destination.kind === "community"}
        <!-- A new file opened while here asks again. -->
        {#key destination}
          <Community {backend} {shell} file={destination.file} onDone={back} />
        {/key}
      {:else if destination.kind === "overlay"}
        <Overlay {backend} {shell} onDone={back} backLabel={backLabel(status, away)} />
      <!-- recipes: -->
      {:else if destination.kind === "recipe"}
        <!-- library-home: Recipe's Play by myself picks its own game. -->
        <Recipe backend={joins} {shell} id={destination.id} onDone={back}
          onSolo={async () => { const id = destination?.kind === "recipe" ? destination.id : ""; const r = (await backend.recipes().catch(() => [])).find((x) => x.id === id); if (r) destination = { kind: "solo", pick: { game: r.game, recipe: r.id } }; }} /><!-- runfix-setup: onSolo -->
      <!-- flows: -->
      {:else if destination.kind === "solo"}
        <PlayAlone {backend} {shell} pick={destination.pick} onDone={back}
          onStarted={(id) => (destination = { kind: "starting", id, fromSolo: true, launch: false })}
          onLibrary={back} />
      <!-- invited: -->
      {:else if destination.kind === "invited"}
        <Invited {backend} {shell} file={destination.file} onDone={back}
          onStarted={(id) => (destination = { kind: "starting", id, fromSolo: false, launch: false })}
          onNoLink={() => (destination = { kind: "noLink" })} />
      {:else if destination.kind === "noLink"}
        <PlayAlone {backend} {shell} forFriend onDone={() => (destination = { kind: "invited", file: null })}
          onStarted={() => {}} onLibrary={back} />
      {:else if destination.kind === "starting"}
        <Starting {backend} {shell} id={destination.id} fromSolo={destination.fromSolo} autoLaunch={destination.launch} reconnecting={status.kind === "reconnecting"} onDone={leaveStarting} onTracker={openTracker} labels={destination.labels}
          onInvite={(id) => openFrom({ kind: "inviting", id })} onRecipe={(r) => openFrom({ kind: "recipe", id: r })} /><!-- friends: onInvite --><!-- runfix-flow: onRecipe -->
      <!-- friends: -->
      {:else if destination.kind === "friendsPick"}
        <PlayAlone {backend} {shell} withFriends pick={destination.pick} onDone={back}
          onStarted={(id) => (destination = { kind: "inviting", id })} onLibrary={back} />
      {:else if destination.kind === "inviting"}
        <Inviting {backend} {shell} id={destination.id} onDone={back}
          onStarted={(id) => (destination = { kind: "starting", id, fromSolo: true, labels: FRIENDS_STEPS, launch: false })} />
      <!-- twitch-screen: -->
      {:else if destination.kind === "twitch"}
        <Twitch {backend} {shell} onDone={back} backLabel={backLabel(status, away)} />
      {:else}
        <Play backend={joins} {shell} path={destination.path} onDone={back} />
      {/if}
    {:else if which === "tracker" && session}
      <div class="tracker-window">
        <Sidebar {session} {section} {unread} onSection={(s) => (section = s)} onDisconnect={() => backend.disconnect()}
          onOpen={(d) => (destination = d)} run={live?.run ?? null} onHome={toHome} onLaunch={launchRun} />
        {#if section === "items"}
          <Items items={session.items} />
        {:else if section === "hints"}
          <Hints hints={session.hints} slotName={session.slotName} />
        {:else if section === "chat"}
          <Chat chat={session.chat} {backend} />
        {:else}
          <Tracker {session} onFilter={(f) => backend.setTrackerFilter(f)} />
        {/if}
        <Activity activity={session.activity} />
      </div>
    {:else}
      <!-- library-home: the first screen is Runs or Games; the Games drawer starts Play by myself and Play with friends. -->
      {#if page === "runs"}
        <Runs {backend} {shell} bind:runs {failed} {sort} onSort={chooseSort} onRefresh={refreshRuns} {live} onTracker={openTracker} onDisconnect={() => backend.disconnect()} {...home} onOpen={openRun} onLaunch={launchRun} />
      {:else if page === "games"}
        <Library {backend} {shell} {live} onTracker={openTracker} {...home}
          onPlay={(path) => (destination = { kind: "play", path })}
          onRecipe={(id) => (destination = { kind: "recipe", id })}
          onSolo={(pick) => (destination = { kind: "solo", pick })}
          onFriends={(pick) => (destination = { kind: "friendsPick", pick })} />
      {/if}
    {/if}
    </div>
    {/key}
  </main>
  <Celebration {backend} />
  <LeaveQuestion question={leaving?.q ?? null} onanswer={(yes) => { const l = leaving; leaving = null; l?.answer(yes); }} />
</div>

<style>
  .window {
    position: relative; isolation: isolate; overflow: hidden;
    display: flex; flex-direction: column; height: 100%; min-width: 860px; min-height: 560px; background: var(--window);
  }
  /* polish: the drifting background colour, the logo's blue and orange, behind every screen. */
  .drift { position: absolute; inset: 0; z-index: -1; pointer-events: none; overflow: hidden; }
  .drift::before, .drift::after {
    content: ""; position: absolute; width: 620px; height: 620px; border-radius: 50%; opacity: var(--drift);
  }
  .drift::before {
    left: -220px; top: -260px; background: radial-gradient(closest-side, var(--blue), transparent);
    animation: drift-a 16s ease-in-out infinite alternate;
  }
  .drift::after {
    right: -240px; bottom: -300px; background: radial-gradient(closest-side, var(--orange), transparent);
    animation: drift-b 19s ease-in-out infinite alternate;
  }
  @keyframes drift-a { to { transform: translate(160px, 110px) scale(1.15); } }
  @keyframes drift-b { to { transform: translate(-180px, -120px) scale(1.2); } }
  .title-bar {
    flex: none; height: 38px; display: flex; align-items: center; padding-left: 16px;
    font-size: 12px; color: var(--muted); background: var(--title-bar); border-bottom: 1px solid var(--separator);
    user-select: none; -webkit-user-select: none;
  }
  .title-bar.mac-inset { padding-left: 78px; }
  /* flows: the Advanced menu sits at the right end of the title bar, or floats over Home without one. */
  .advanced-slot { margin-left: auto; padding-right: 12px; position: relative; }
  .advanced-floating { position: absolute; top: 22px; right: 14px; z-index: 2; }
  .content { flex: 1; min-height: 0; display: grid; grid-template: 100% / 100%; overflow: auto; }
  /* The leaving and arriving screens share one cell while they cross. */
  .view { grid-area: 1 / 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; }
  .tracker-window { flex: 1; min-height: 0; display: flex; }
</style>
