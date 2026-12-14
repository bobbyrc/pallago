<script lang="ts">
  import { onMount } from "svelte";
  import type { Backend, SavedGame, Shell } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
  import mark from "../assets/mark.png";
  import LiftCard from "../lib/LiftCard.svelte";
  import ProgressBar from "../lib/ProgressBar.svelte";
  import Tile from "../lib/Tile.svelte";
  import { relativeTime } from "../lib/time";

  // flows: Home asks what the player wants to do. Goals on top, games they can continue below.
  let { backend, shell, onSolo, onFriends, onInvited, onContinue, onPatch, onWorld, onHostFile }: {
    backend: Backend; shell: Shell;
    onSolo: () => void;
    onFriends: () => void;
    onInvited: () => void;
    onContinue: (id: string) => void;
    onPatch: (path: string) => void;
    onWorld: (path: string) => void;
    onHostFile: (path: string) => void;
  } = $props();

  const LIMIT = 3;
  let games = $state<SavedGame[]>([]);
  let showAll = $state(false);
  let dropTargeted = $state(false);
  let settingsFile = $state<string | null>(null);
  let cannotOpen = $state<string | null>(null);

  const shown = $derived(showAll ? games : games.slice(0, LIMIT));
  const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;

  async function loadGames() {
    games = await backend.games();
  }

  onMount(() => {
    void loadGames();
    const stopEvents = backend.onEvent((e) => { if (e.kind === "start") void loadGames(); });
    const stopDrop = shell.onFileDrop((d) => {
      dropTargeted = d.kind === "hover";
      if (d.kind === "drop" && d.paths[0]) void open(d.paths[0]);
    });
    return () => { stopEvents(); stopDrop(); };
  });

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
</script>

<div class="home" class:targeted={dropTargeted} role="region" aria-label="Home"
  ondragover={(e) => { e.preventDefault(); dropTargeted = true; }}
  ondragleave={() => (dropTargeted = false)} ondrop={drop}>
  <div class="hero">
    <img src={mark} alt="" width="56" height="56" />
    <div>
      <h1 class="rounded">What do you want to do?</h1>
      <p class="muted">Pick one. pallago sets everything up for you.</p>
    </div>
  </div>

  <div class="goals">
    <LiftCard title="Play by myself" detail="Pick a game you own and start a shuffled run in a couple of clicks."
      icon="play" pair="pair-player-file" onclick={onSolo} />
    <LiftCard title="Play with friends" detail="Everyone picks a game. Your items are hidden in each other's worlds."
      icon="people" pair="pair-host" onclick={onFriends} />
    <LiftCard title="I was invited" detail="A friend sent you a link or a file. Paste it or drop it here."
      icon="envelope" pair="pair-join" onclick={onInvited} />
  </div>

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

  {#if games.length}
    <section aria-labelledby="continue-heading">
      <h2 id="continue-heading" class="eyebrow">CONTINUE</h2>
      <ul>
        {#each shown as g (g.id)}
          <li class="game-row">
            <span class={g.start.kind === "rom" ? "pair-join" : "pair-player-file"}>
              <Tile size={36} radius={11}><Icon name="play" size={14} /></Tile>
            </span>
            <div class="text">
              <b class="name">{g.game}</b>
              <span class="meta muted">{g.starting ? "Starting…" : `${g.joined || g.friends ? "With friends" : "By myself"} · ${relativeTime(g.playedMs ?? g.createdMs, Date.now())}`}</span>
            </div>
            {#if g.total > 0}
              <div class="progress"><ProgressBar done={g.done} total={g.total} /></div>
              <span class="small muted">{g.done} of {g.total}</span>
            {/if}
            <button class="accent-button" aria-label="Continue {g.game}" onclick={() => onContinue(g.id)}>Continue</button>
          </li>
        {/each}
      </ul>
      {#if games.length > LIMIT}
        <button class="plain small strong" onclick={() => (showAll = !showAll)}>
          {showAll ? "Fewer games" : `All games (${games.length})`}
        </button>
      {/if}
    </section>
  {/if}

  {#if games.every((g) => g.playedMs === null)}
    <section aria-labelledby="new-heading">
      <h2 id="new-heading" class="eyebrow">NEW HERE?</h2>
      <p class="muted small explain">pallago shuffles where the items in your games are hidden, and can hide them across several games and players at once. It is built on <b>Archipelago</b>, a free community project.</p>
    </section>
  {/if}
</div>

<style>
  .home {
    width: 100%; max-width: 820px; margin: 0 auto; padding: 26px 28px 28px; display: flex; flex-direction: column; gap: 14px;
    border-radius: 16px;
  }
  .home.targeted { outline: 2px dashed var(--accent); outline-offset: -6px; }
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

  .goals { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 12px; }
  /* The goal cards carry a sentence each, so it wraps rather than cut off. */
  .goals :global(.detail) { white-space: normal; }

  .note-panel { padding: 14px 16px; display: flex; flex-direction: column; gap: 10px; }
  .row { display: flex; align-items: center; gap: 10px; }
  .note-panel p { font-size: 13px; }
  .small { font-size: 12px; }
  .strong { font-weight: 600; color: var(--accent-text); }

  .eyebrow { font-size: 11px; letter-spacing: 0.08em; color: var(--muted); margin: 6px 2px 4px; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; }
  .game-row {
    display: flex; align-items: center; gap: 12px; padding: 10px 12px; color: var(--text);
    background: var(--panel); border: 1px solid var(--separator); border-radius: 12px; box-shadow: var(--shadow-rest);
    transition: transform var(--dur-base) var(--ease-out), box-shadow var(--dur-base) var(--ease-out);
  }
  .game-row:hover { transform: translateX(4px); box-shadow: var(--shadow-lift); }
  .game-row:active { transform: scale(0.99); transition-duration: var(--dur-fast); }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .name { font-size: 13px; }
  .meta { font-size: 12px; }
  .progress { flex: 1; max-width: 150px; display: flex; }
  .game-row > .accent-button { margin-left: auto; }
  .explain { line-height: 1.5; margin: 0 2px; font-size: 12px; }
  .explain b { color: var(--text); }
  @media (prefers-reduced-motion: reduce) {
    .game-row:hover { transform: none; }
  }
</style>
