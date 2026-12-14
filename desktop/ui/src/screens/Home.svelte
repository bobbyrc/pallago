<script lang="ts">
  import { onMount } from "svelte";
  import type { Backend, RecentRoom, Shell } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
  import mark from "../assets/mark.png";

  let { backend, shell, onPatch, onJoin, onPlayerFile, onHost, onLibrary, onWorld, onOverlay }: {
    backend: Backend; shell: Shell;
    onPatch: (path: string) => void;
    onJoin: (resume: RecentRoom | null) => void;   // null starts a fresh join; a recent room resumes it
    onPlayerFile: () => void;
    onHost: () => void;
    onLibrary: () => void;
    // community:
    onWorld: (path: string) => void;   // an .apworld: confirm installing it
    // overlay:
    onOverlay: () => void;
  } = $props();

  let recents = $state<RecentRoom[]>([]);
  let note = $state("");
  let dropTargeted = $state(false);

  onMount(() => {
    backend.recentRooms().then((r) => (recents = r));
    return shell.onFileDrop((d) => {
      dropTargeted = d.kind === "hover";
      if (d.kind === "drop" && d.paths[0]) open(d.paths[0]);
    });
  });

  async function open(path: string) {
    if (await backend.isPatchFile(path)) { note = ""; onPatch(path); return; }
    if (await backend.isWorldFile(path)) { note = ""; onWorld(path); return; }
    const name = path.split(/[\\/]/).pop();
    note = `${name} isn't a patch file. Patch file names end in .ap and the game, like .apemerald.`;
  }

  async function choose() {
    const picked = await shell.pickFiles("Choose your patch file", [], false);
    if (picked?.[0]) await open(picked[0]);
  }

  // shortcut: a browser drop gives only the file name; in Tauri the full paths arrive through shell.onFileDrop.
  function drop(e: DragEvent) {
    e.preventDefault();
    dropTargeted = false;
    const file = e.dataTransfer?.files[0];
    if (file) open(file.name);
  }

  /** A room link reads as its host ("archipelago.gg room"); an address is shown as typed. */
  function roomLabel(target: string) {
    try {
      if (/^https?:\/\//i.test(target)) return `${new URL(target).host} room`;
    } catch { /* shown as typed */ }
    return target;
  }

  const entries = [
    { title: "Join a game", detail: "Paste the room link your host sent you", icon: "people", action: () => onJoin(null) },
    { title: "Make my player file", detail: "The settings file a host asks you for", icon: "doc", action: () => onPlayerFile() },
    { title: "Host a game", detail: "Start a room for you and your friends", icon: "house", action: () => onHost() },
    { title: "Library", detail: "Which games you can play", icon: "books", action: () => onLibrary() },
    // overlay:
    { title: "Stream overlay", detail: "Show your room on stream in OBS", icon: "broadcast", action: () => onOverlay() },
  ];
</script>

<div class="home">
  <div class="title">
    <img src={mark} alt="" width="48" height="48" />
    <h1 class="rounded">Ready to play?</h1>
  </div>
  <button class="drop" class:targeted={dropTargeted} onclick={choose}
    ondragover={(e) => { e.preventDefault(); dropTargeted = true; }}
    ondragleave={() => (dropTargeted = false)} ondrop={drop}>
    <span class="arrow tile"><Icon name="arrowDown" size={22} /></span>
    <span class="drop-title">Drop your patch file here</span>
    <span class="drop-detail">The file your host sent you, like .apemerald or .aplttp. Or click to choose it.</span>
  </button>
  {#if note}<p class="hint note" role="alert">{note}</p>{/if}
  <div class="entries">
    {#each entries as entry (entry.title)}
      <button class="entry card" onclick={entry.action} aria-describedby="detail-{entry.icon}">
        <span class="entry-icon"><Icon name={entry.icon} size={17} /></span>
        <span class="entry-title">{entry.title}</span>
        <span class="entry-detail" id="detail-{entry.icon}">{entry.detail}</span>
      </button>
    {/each}
  </div>
  {#if recents.length > 0}
    <section class="recent" aria-labelledby="recent-heading">
      <h2 id="recent-heading" class="label caps">RECENT</h2>
      <ul class="card">
        {#each recents as room (room.target + "\n" + room.name)}
          <li>
            <div>
              <div class="room-game">{room.game || room.target}</div>
              <div class="room-detail">{room.name} · {roomLabel(room.target)}</div>
            </div>
            <button class="accent-button" onclick={() => onJoin(room)}
              aria-label="Resume {room.game || room.target} as {room.name} on {roomLabel(room.target)}">Resume</button>
          </li>
        {/each}
      </ul>
    </section>
  {/if}
</div>

<style>
  .home { width: 100%; max-width: 620px; margin: 0 auto; padding: 28px; display: flex; flex-direction: column; gap: 16px; }
  .title { display: flex; align-items: center; gap: 12px; }
  h1 { font-size: 22px; }
  .drop {
    display: flex; flex-direction: column; align-items: center; gap: 8px; padding: 28px 12px; cursor: pointer;
    border: 1.5px dashed color-mix(in srgb, var(--accent) 70%, transparent); border-radius: 12px;
    background: color-mix(in srgb, var(--accent) 8%, transparent);
  }
  .drop.targeted { background: color-mix(in srgb, var(--accent) 18%, transparent); }
  .arrow { width: 44px; height: 44px; border-radius: 12px; display: grid; place-items: center; color: #fff; }
  .drop-title { font-size: 15px; font-weight: 600; }
  .drop-detail { font-size: 12px; color: var(--muted); }
  .note { font-size: 12px; }
  .entries { display: flex; gap: 10px; }
  .entry {
    flex: 1; min-height: 96px; padding: 12px; display: flex; flex-direction: column; align-items: flex-start; gap: 6px;
    text-align: left; cursor: pointer;
  }
  .entry-icon { color: var(--accent-text); height: 20px; }
  .entry-title { font-size: 13px; font-weight: 600; }
  .entry-detail { font-size: 11px; color: var(--muted); }
  .recent { display: flex; flex-direction: column; gap: 8px; }
  .caps { letter-spacing: 0.6px; }
  ul { list-style: none; margin: 0; padding: 0; }
  li { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 10px 14px; }
  li + li { border-top: 1px solid var(--separator); }
  .room-game { font-size: 13px; font-weight: 600; }
  .room-detail { font-size: 11px; color: var(--muted); margin-top: 2px; }
</style>
