<script lang="ts">
  import { onMount } from "svelte";
  import type { SessionView } from "./lib/api";
  import { inTauri, type Connection } from "./lib/backend";
  import { currentOs } from "./lib/os";
  import { afterStatusChange, inRoom, screenFor, type Destination, type Section } from "./lib/routing";
  import Home from "./screens/Home.svelte";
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
  // community:
  import Community from "./screens/Community.svelte";
  // overlay:
  import Overlay from "./screens/Overlay.svelte";
  // recipes:
  import Recipe from "./screens/Recipe.svelte";

  let { connection, screen = "home" }: { connection: Connection; screen?: string } = $props();
  // svelte-ignore state_referenced_locally
  const { backend, shell } = connection;

  const SAMPLE_PATCH = "/home/player/Downloads/AP_12345_P1_Bridge.apemerald";
  const initial: Record<string, Destination> = {
    join: { kind: "join", resume: null },
    playerFile: { kind: "playerFile" },
    host: { kind: "host" },
    play: { kind: "play", path: SAMPLE_PATCH },
    // library:
    library: { kind: "library" },
    // community:
    community: { kind: "community", file: null },
    // overlay:
    overlay: { kind: "overlay" },
    // recipes:
    recipe: { kind: "recipe", id: "stardew-valley" },
  };

  let session = $state<SessionView | null>(null);
  // svelte-ignore state_referenced_locally
  let destination = $state<Destination | null>(initial[screen] ?? null);

  // chat: the middle pane, and the last chat message seen there (lines from players since then count as unread).
  let section = $state<Section>("tracker");
  let seenChat = $state(-1);

  function apply(next: SessionView) {
    if (session) destination = afterStatusChange(destination, session.status, next.status);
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
  // The room name in a room, else "Pallago": the strip shows it, and so does the native window title.
  const title = $derived(inRoom(status) && session?.room ? session.room : "Pallago");
  $effect(() => { void shell.setWindowTitle(title); });
  const which = $derived(screenFor(destination, status));
  const back = () => { destination = null; };
  // In the macOS app the title bar is an overlay under the traffic lights, so the strip leaves room for them.
  const macInset = inTauri() && currentOs() === "macos";
  // Windows and Linux draw a native title bar, so the strip would be a second one.
  const showTitleBar = !inTauri() || currentOs() === "macos";
</script>

<div class="window">
  {#if showTitleBar}
    <header class="title-bar" class:mac-inset={macInset} data-tauri-drag-region>
      <span data-tauri-drag-region>{title}</span>
    </header>
  {/if}
  <main class="content">
    {#if which === "destination" && destination}
      {#if destination.kind === "join"}
        <Join {backend} {status} resume={destination.resume} onDone={back} />
      {:else if destination.kind === "playerFile"}
        <PlayerFile {backend} {shell} onDone={back} />
      {:else if destination.kind === "host"}
        <Host {backend} {shell} {status} onDone={back} />
      {:else if destination.kind === "library"}
        <Library {backend} {shell} onPlay={(path) => (destination = { kind: "play", path })} onDone={back}
          onCommunity={() => (destination = { kind: "community", file: null })}
          onRecipe={(id) => (destination = { kind: "recipe", id })} />
      {:else if destination.kind === "community"}
        <!-- A new file opened while here asks again. -->
        {#key destination}
          <Community {backend} {shell} file={destination.file} onDone={() => (destination = { kind: "library" })} />
        {/key}
      {:else if destination.kind === "overlay"}
        <Overlay {backend} {shell} onDone={back} />
      <!-- recipes: -->
      {:else if destination.kind === "recipe"}
        <Recipe {backend} {shell} id={destination.id} onDone={() => (destination = { kind: "library" })} />
      {:else}
        <Play {backend} {shell} path={destination.path} onDone={back} />
      {/if}
    {:else if which === "tracker" && session}
      <div class="tracker-window">
        <Sidebar {session} {section} {unread} onSection={(s) => (section = s)} onDisconnect={() => backend.disconnect()} />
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
      <Home {backend} {shell}
        onPatch={(path) => (destination = { kind: "play", path })}
        onJoin={(resume) => (destination = { kind: "join", resume })}
        onPlayerFile={() => (destination = { kind: "playerFile" })}
        onHost={() => (destination = { kind: "host" })}
        onLibrary={() => (destination = { kind: "library" })}
        onWorld={(file) => (destination = { kind: "community", file })}
        onOverlay={() => (destination = { kind: "overlay" })} />
    {/if}
  </main>
</div>

<style>
  .window { display: flex; flex-direction: column; height: 100%; min-width: 860px; min-height: 560px; background: var(--window); }
  .title-bar {
    flex: none; height: 38px; display: flex; align-items: center; padding-left: 16px;
    font-size: 12px; color: var(--muted); background: var(--title-bar); border-bottom: 1px solid var(--separator);
    user-select: none; -webkit-user-select: none;
  }
  .title-bar.mac-inset { padding-left: 78px; }
  .content { flex: 1; min-height: 0; display: flex; flex-direction: column; overflow: auto; }
  .tracker-window { flex: 1; min-height: 0; display: flex; }
</style>
