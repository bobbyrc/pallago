<script lang="ts">
  import { onMount, tick } from "svelte";
  import type { SavedGame, SessionView } from "./lib/api";
  import { inTauri, params, type Connection } from "./lib/backend";
  import { currentOs } from "./lib/os";
  import { afterStatusChange, inRoom, screenFor, type Destination, type HomePage, type Section } from "./lib/routing";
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

  // chat: the middle pane, and the last chat message seen there (lines from players since then count as unread).
  let section = $state<Section>("tracker");
  let seenChat = $state(-1);

  function apply(next: SessionView) {
    if (session) destination = afterStatusChange(destination, session.status, next.status);
    // Leaving a room lands on Runs, where the run just played is.
    if (session && inRoom(session.status) && !inRoom(next.status)) page = "runs";
    if (!inRoom(next.status)) { section = "tracker"; seenChat = -1; }
    session = next;
  }

  const lastChat = $derived(session?.chat.at(-1)?.id ?? -1);
  $effect(() => { if (section === "chat") seenChat = lastChat; });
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
    backend.session().then((s) => { session ??= s; });
    if (page === null) {
      backend.games().then((g) => { runs ??= g; page ??= g.length > 0 ? "runs" : "games"; }, () => { page ??= "games"; });
    }
    // play: when the player closes RetroArch, Play comes back so they can start the game again.
    let closed = false;
    const stopPlay = backend.onEvent((e) => {
      if (e.kind !== "play") return;
      if (e.value.retroarchClosed && !closed && !destination) destination = { kind: "play", path: e.value.patch.path };
      closed = e.value.retroarchClosed;
    });
    return () => { stopEvents(); stopFiles(); stopPlay(); };
  });

  const status = $derived(session?.status ?? { kind: "idle" as const });
  // The game's name in a room, else "pallago"; the address is under Details. The strip shows it, and so does the native window title.
  // flows: while Starting is open, the bar stays "pallago" so the session address does not show there.
  const title = $derived(inRoom(status) && session?.game && destination?.kind !== "starting" ? session.game : "pallago");
  $effect(() => { void shell.setWindowTitle(title); });
  const which = $derived(screenFor(destination, status));
  const back = () => { destination = null; };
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
    destination = saved?.collecting && !saved.starting ? { kind: "inviting", id } : { kind: "starting", id, fromSolo: false };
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
        <div class="advanced-slot"><AdvancedMenu {backend} onOpen={(d) => (destination = d)} /></div>
      {/if}
    </header>
  {/if}
  <div class="drift" aria-hidden="true"></div>
  <!-- flows: with no title bar (Windows and Linux), the menu floats over Home instead. -->
  {#if !showTitleBar && which === "home"}
    <div class="advanced-floating"><AdvancedMenu {backend} onOpen={(d) => (destination = d)} /></div>
  {/if}
  <main class="content">
    {#key view}
    <div class="view" in:arrive out:leave>
    {#if which === "destination" && destination}
      {#if destination.kind === "join"}
        <Join {backend} {status} resume={destination.resume} onDone={back} />
      {:else if destination.kind === "playerFile"}
        <PlayerFile {backend} {shell} onDone={back} />
      {:else if destination.kind === "host"}
        <Host {backend} {shell} {status} onDone={back} />
      {:else if destination.kind === "community"}
        <!-- A new file opened while here asks again. -->
        {#key destination}
          <Community {backend} {shell} file={destination.file} onDone={back} />
        {/key}
      {:else if destination.kind === "overlay"}
        <Overlay {backend} {shell} onDone={back} backLabel={backLabel(status)} />
      <!-- recipes: -->
      {:else if destination.kind === "recipe"}
        <!-- library-home: Recipe's Play by myself picks its own game. -->
        <Recipe {backend} {shell} id={destination.id} onDone={back}
          onSolo={async () => { const id = destination?.kind === "recipe" ? destination.id : ""; const r = (await backend.recipes().catch(() => [])).find((x) => x.id === id); if (r) destination = { kind: "solo", pick: { game: r.game, recipe: r.id } }; }} /><!-- runfix-setup: onSolo -->
      <!-- flows: -->
      {:else if destination.kind === "solo"}
        <PlayAlone {backend} {shell} pick={destination.pick} onDone={back}
          onStarted={(id) => (destination = { kind: "starting", id, fromSolo: true })}
          onLibrary={back} />
      <!-- invited: -->
      {:else if destination.kind === "invited"}
        <Invited {backend} {shell} file={destination.file} onDone={back}
          onStarted={(id) => (destination = { kind: "starting", id, fromSolo: false })}
          onNoLink={() => (destination = { kind: "noLink" })} />
      {:else if destination.kind === "noLink"}
        <PlayAlone {backend} {shell} forFriend onDone={() => (destination = { kind: "invited", file: null })}
          onStarted={() => {}} onLibrary={back} />
      {:else if destination.kind === "starting"}
        <Starting {backend} {shell} id={destination.id} fromSolo={destination.fromSolo} onDone={back} onTracker={() => (destination = null)} labels={destination.labels}
          onInvite={(id) => (destination = { kind: "inviting", id })} onRecipe={(r) => (destination = { kind: "recipe", id: r })} /><!-- friends: onInvite --><!-- runfix-flow: onRecipe -->
      <!-- friends: -->
      {:else if destination.kind === "friendsPick"}
        <PlayAlone {backend} {shell} withFriends pick={destination.pick} onDone={back}
          onStarted={(id) => (destination = { kind: "inviting", id })} onLibrary={back} />
      {:else if destination.kind === "inviting"}
        <Inviting {backend} {shell} id={destination.id} onDone={back}
          onStarted={(id) => (destination = { kind: "starting", id, fromSolo: true, labels: FRIENDS_STEPS })} />
      <!-- twitch-screen: -->
      {:else if destination.kind === "twitch"}
        <Twitch {backend} {shell} onDone={back} backLabel={backLabel(status)} />
      {:else}
        <Play {backend} {shell} path={destination.path} onDone={back} />
      {/if}
    {:else if which === "tracker" && session}
      <div class="tracker-window">
        <Sidebar {session} {section} {unread} onSection={(s) => (section = s)} onDisconnect={() => backend.disconnect()}
          onOpen={(d) => (destination = d)} />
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
        <Runs {backend} {shell} bind:runs {...home} onOpen={openRun} />
      {:else if page === "games"}
        <Library {backend} {shell} {...home}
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
