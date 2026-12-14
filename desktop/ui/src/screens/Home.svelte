<script lang="ts">
  import { onMount } from "svelte";
  import type { Backend, RecentRoom, Shell } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
  import mark from "../assets/mark.png";
  // polish:
  import LiftCard from "../lib/LiftCard.svelte";
  import Tile from "../lib/Tile.svelte";
  import { homeColumns } from "../lib/routing";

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

  // polish: one equal card per destination, each with its colour pair; past five they fall into two rows.
  const entries = [
    { title: "Join a game", detail: "Paste a room link", icon: "people", pair: "pair-join", action: () => onJoin(null) },
    { title: "Host a game", detail: "Start a room", icon: "house", pair: "pair-host", action: () => onHost() },
    { title: "Player file", detail: "Your settings", icon: "doc", pair: "pair-player-file", action: () => onPlayerFile() },
    { title: "Library", detail: "Games you can play", icon: "books", pair: "pair-library", action: () => onLibrary() },
    // overlay:
    { title: "Stream overlay", detail: "Show it in OBS", icon: "broadcast", pair: "pair-overlay", action: () => onOverlay() },
  ];
  const columns = homeColumns(entries.length);

  // Motes drifting up through the drop zone: fixed places, so every render looks the same.
  const motes = Array.from({ length: 14 }, (_, i) => ({
    left: (i * 37) % 90 + 5, bottom: (i * 13) % 30, delay: -((i * 0.71) % 5), duration: 4 + ((i * 0.43) % 3),
    color: ["var(--blue)", "var(--cyan)", "var(--orange)", "var(--gold)", "var(--green)", "var(--lime)", "var(--pink)"][i % 7],
  }));
</script>

<div class="home">
  <div class="hero">
    <img src={mark} alt="" width="56" height="56" />
    <div>
      <h1 class="rounded">Ready to play?</h1>
      <p class="muted">Drop a patch file, or pick up where you left off.</p>
    </div>
  </div>
  <button class="drop" class:targeted={dropTargeted} onclick={choose}
    ondragover={(e) => { e.preventDefault(); dropTargeted = true; }}
    ondragleave={() => (dropTargeted = false)} ondrop={drop}>
    {#each motes as m, i (i)}
      <i class="mote" aria-hidden="true" style:left="{m.left}%" style:bottom="{m.bottom}%" style:background={m.color}
        style:animation-delay="{m.delay}s" style:animation-duration="{m.duration}s"></i>
    {/each}
    <span class="chip pair-player-file"><Tile size={52} radius={16}><Icon name="arrowDown" size={22} /></Tile></span>
    <span class="drop-title">Drop your patch file here</span>
    <span class="drop-detail">The file your host sent you, like .apemerald or .aplttp. Or click to choose it.</span>
  </button>
  {#if note}<p class="hint note" role="alert">{note}</p>{/if}
  <div class="entries" style:--columns={columns}>
    {#each entries as entry (entry.title)}
      <LiftCard title={entry.title} detail={entry.detail} icon={entry.icon} pair={entry.pair} onclick={entry.action} />
    {/each}
  </div>
  {#if recents.length > 0}
    <section class="recent" aria-labelledby="recent-heading">
      <h2 id="recent-heading" class="eyebrow">RECENT ROOMS</h2>
      <ul>
        {#each recents as room (room.target + "\n" + room.name)}
          <!-- The whole row answers the pointer; the Resume button is the keyboard's and the screen reader's. -->
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
          <li class="room" onclick={() => onJoin(room)}>
            <span class="dot" aria-hidden="true"></span>
            <span class="room-game">{room.game || room.target}</span>
            <span class="room-detail">as {room.name} · {roomLabel(room.target)}</span>
            <button class="resume plain" onclick={(e) => { e.stopPropagation(); onJoin(room); }}
              aria-label="Resume {room.game || room.target} as {room.name} on {roomLabel(room.target)}">Resume <Icon name="chevronRight" size={10} /></button>
          </li>
        {/each}
      </ul>
    </section>
  {/if}
</div>

<style>
  .home { width: 100%; max-width: 820px; margin: 0 auto; padding: 26px 28px 28px; display: flex; flex-direction: column; gap: 14px; }
  /* A screen's first render staggers its main blocks. */
  .home > * { animation: rise 0.5s var(--ease-out) both; }
  .home > :nth-child(2) { animation-delay: 50ms; }
  .home > :nth-child(3) { animation-delay: 100ms; }
  .home > :nth-child(4) { animation-delay: 150ms; }
  .home > :nth-child(5) { animation-delay: 200ms; }

  .hero { display: flex; align-items: center; gap: 12px; }
  .hero img { filter: drop-shadow(0 6px 14px rgb(31 143 229 / 0.45)); animation: bob 4s ease-in-out infinite; }
  @keyframes bob { 0%, 100% { transform: translateY(0) rotate(0); } 50% { transform: translateY(-5px) rotate(-5deg); } }
  h1 {
    font-size: 26px; width: fit-content; color: var(--accent-text);
    background: linear-gradient(90deg, #0f7a5a, #1769b8 55%, #b0560b); -webkit-background-clip: text; background-clip: text;
    -webkit-text-fill-color: transparent;
  }
  :global(:root[data-appearance="dark"]) h1 { background-image: linear-gradient(90deg, var(--cyan), var(--lime) 45%, var(--gold) 75%, var(--orange)); }
  @media (prefers-color-scheme: dark) {
    :global(:root:not([data-appearance="light"])) h1 { background-image: linear-gradient(90deg, var(--cyan), var(--lime) 45%, var(--gold) 75%, var(--orange)); }
  }
  .hero p { margin-top: 2px; }

  .drop {
    position: relative; overflow: hidden; isolation: isolate;
    display: flex; flex-direction: column; align-items: center; gap: 4px; padding: 24px 12px; cursor: pointer; color: var(--text);
    border: 0; border-radius: 16px; box-shadow: var(--shadow-rest);
    background:
      radial-gradient(90% 130% at 0% 0%, color-mix(in srgb, var(--blue) 24%, transparent), transparent 60%),
      radial-gradient(90% 130% at 100% 100%, color-mix(in srgb, var(--orange) 24%, transparent), transparent 60%),
      radial-gradient(60% 90% at 50% 120%, color-mix(in srgb, var(--green) 22%, transparent), transparent 70%),
      var(--panel);
    transition: transform var(--dur-base) var(--ease-out), box-shadow var(--dur-base) var(--ease-out);
  }
  /* The slowly turning gradient border. */
  .drop::before {
    content: ""; position: absolute; inset: 0; border-radius: 16px; padding: 2px; z-index: -1; opacity: 0.95;
    background: conic-gradient(from var(--angle), var(--blue), var(--cyan), var(--green), var(--lime), var(--gold), var(--orange), var(--blue));
    -webkit-mask: linear-gradient(#000 0 0) content-box, linear-gradient(#000 0 0); -webkit-mask-composite: xor;
    mask: linear-gradient(#000 0 0) content-box, linear-gradient(#000 0 0); mask-composite: exclude;
    animation: turn 6s linear infinite;
  }
  .drop:hover, .drop.targeted { transform: translateY(-4px) scale(1.01); box-shadow: var(--shadow-lift); }
  .drop:hover::before, .drop.targeted::before { animation-duration: 2s; }
  .drop:active { transform: scale(0.985); transition-duration: var(--dur-fast); }
  .drop.targeted { background-color: color-mix(in srgb, var(--accent) 14%, var(--panel)); }
  .chip { margin-bottom: 6px; animation: hop 2.4s var(--ease-out) infinite; }
  .drop:hover .chip, .drop.targeted .chip { animation-duration: 0.9s; }
  @keyframes hop { 0%, 60%, 100% { transform: translateY(0); } 30% { transform: translateY(6px); } }
  .mote { position: absolute; z-index: -1; width: 5px; height: 5px; border-radius: 50%; opacity: 0; animation: mote 5s linear infinite; }
  @keyframes mote { 0% { opacity: 0; transform: translateY(20px) scale(0.5); } 20% { opacity: 0.9; } 100% { opacity: 0; transform: translateY(-90px) scale(1.2); } }
  .drop-title { font-size: 15px; font-weight: 600; }
  .drop-detail { font-size: 12px; color: var(--muted); }
  .note { font-size: 12px; }

  .entries { display: grid; grid-template-columns: repeat(var(--columns), minmax(0, 1fr)); gap: 12px; }

  .eyebrow { font-size: 11px; letter-spacing: 0.08em; color: var(--muted); margin: 6px 2px 4px; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 2px; }
  .room {
    display: flex; align-items: center; gap: 10px; padding: 9px 12px; cursor: pointer; text-align: left; color: var(--text);
    border: 1px solid transparent; border-radius: 10px;
    transition: background-color var(--dur-base) var(--ease-out), border-color var(--dur-base) var(--ease-out),
      transform var(--dur-base) var(--ease-out);
  }
  .room:hover { background: var(--panel); border-color: var(--separator); transform: translateX(4px); box-shadow: var(--shadow-rest); }
  .room:active { transform: scale(0.99); transition-duration: var(--dur-fast); }
  .dot { flex: none; width: 8px; height: 8px; border-radius: 50%; background: var(--green); }
  .room-game { font-size: 13px; font-weight: 600; white-space: nowrap; }
  .room-detail { font-size: 12px; color: var(--muted); min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .resume {
    margin-left: auto; flex: none; display: inline-flex; align-items: center; gap: 4px; font-size: 12px; font-weight: 600;
    color: var(--accent-text); transition: transform var(--dur-base) var(--ease-out);
  }
  .room:hover .resume { transform: translateX(3px); }
  @media (prefers-reduced-motion: reduce) {
    .drop:hover, .drop.targeted, .room:hover, .room:hover .resume { transform: none; }
  }
  .resume:hover { color: var(--accent-text); }
</style>
