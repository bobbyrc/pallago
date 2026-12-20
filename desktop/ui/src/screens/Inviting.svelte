<script lang="ts">
  import { onMount } from "svelte";
  import type { Backend, SavedGame, Shell } from "../lib/api";
  import FlowSteps from "../lib/FlowSteps.svelte";
  import Icon from "../lib/Icon.svelte";
  import Spinner from "../lib/Spinner.svelte";
  import Tile from "../lib/Tile.svelte";
  import { FIREWALL, currentOs } from "../lib/os";
  import { FRIENDS_STEPS, INVITE_MESSAGE } from "../lib/routing";

  // friends: step 3 of Play with friends. The host sends each friend the invite, adds the friends' files
  // to "Who's in", picks where the game runs, and starts it. A game that has already started goes on to Starting.
  let { backend, shell, id, onDone, onStarted }: {
    backend: Backend; shell: Shell; id: string; onDone: () => void; onStarted: (id: string) => void;
  } = $props();

  let game = $state<SavedGame | null>(null);
  let missing = $state(false);
  let website = $state(true);
  let error = $state("");
  let refusal = $state("");
  let busy = $state(false);
  let copied = $state(false);
  let adding = $state(false);
  let dropTargeted = $state(false);

  const firewall = FIREWALL[currentOs()];
  const canStart = $derived(game !== null && (game.friends?.length ?? 0) > 0 && !busy && !adding);

  onMount(() => {
    void load();
    return shell.onFileDrop((d) => {
      dropTargeted = d.kind === "hover";
      if (d.kind === "drop" && d.paths.length) void addFiles(d.paths);
    });
  });

  async function load() {
    try {
      const found = (await backend.games()).find((g) => g.id === id);
      if (!found) missing = true;
      else if (!found.collecting) onStarted(id);
      else game = found;
    } catch (e) {
      error = (e as Error).message;
    }
  }

  // Each path is checked in turn; the first refusal stops the rest and says why.
  async function addFiles(paths: string[]) {
    if (adding || !game?.collecting) return;
    adding = true;
    error = "";
    for (const path of paths) {
      refusal = "";
      try {
        game = await backend.friendsAdd(id, path);
      } catch (e) {
        refusal = (e as Error).message;
        break;
      }
    }
    adding = false;
  }

  async function pick() {
    const paths = await shell.pickFiles("Choose your friends' files", ["yaml", "yml"], true);
    if (paths?.length) await addFiles(paths);
  }

  // shortcut: a browser drop gives only the file name; in Tauri the full paths arrive through shell.onFileDrop.
  function drop(e: DragEvent) {
    e.preventDefault();
    dropTargeted = false;
    const dropped = e.dataTransfer?.files[0];
    if (dropped) void addFiles([dropped.name]);
  }

  // rom-warning: a friend's game that can't be shuffled without its ROM; the list is read again once the Library has looked.
  async function addRomFolder() {
    error = "";
    const path = await shell.pickFolder("Choose the folder with your ROMs");
    if (!path) return;
    try {
      await backend.libraryAddFolder(path);
      await load();
    } catch (e) {
      error = (e as Error).message;
    }
  }

  async function remove(name: string) {
    error = "";
    try {
      game = await backend.friendsRemove(id, name);
    } catch (e) {
      error = (e as Error).message;
    }
  }

  async function copyInvite() {
    await shell.copyText(INVITE_MESSAGE);
    copied = true;
  }

  async function start() {
    busy = true;
    error = "";
    try {
      await backend.friendsStart(id, website);
      onStarted(id);
    } catch (e) {
      error = (e as Error).message;
      busy = false;
    }
  }

  async function discard() {
    error = "";
    try {
      await backend.gameForget(id);
      onDone();
    } catch (e) {
      error = (e as Error).message;
    }
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Escape" && !busy) onDone(); }} />

<div class="wrap" role="region" aria-label="Invite your friends">
  <FlowSteps at={3} labels={FRIENDS_STEPS} />

  {#if missing}
    <h1 class="rounded">Invite your friends</h1>
    <p class="sub muted">pallago doesn't remember that game.</p>
    <div class="foot">
      <button class="plain back" onclick={onDone}><Icon name="chevronLeft" size={12} /> Home</button>
    </div>
  {:else if game}
    <h1 class="rounded">Invite your friends</h1>
    <p class="sub muted">Send each friend this message. They pick their own game and send you back a file.</p>

    <section class="card invite" aria-label="Your invite">
      <p class="message">{INVITE_MESSAGE}</p>
      <div class="actions">
        <button class="accent-button" aria-label="Copy the invite" onclick={copyInvite}>{copied ? "Copied" : "Copy"}</button>
      </div>
    </section>

    <section class="card who" aria-labelledby="who-heading">
      <h2 id="who-heading">Who's in</h2>
      <ul>
        <li class="person">
          <span class="pair-player-file"><Tile size={30} radius={10}><Icon name="play" size={13} /></Tile></span>
          <span class="who-text"><b>{game.name}</b><small class="muted">{game.game}</small></span>
          <small class="muted">You</small>
        </li>
        {#each game.friends ?? [] as friend (friend.name)}
          <li class="person">
            <span class="pair-join"><Tile size={30} radius={10}><Icon name="people" size={13} /></Tile></span>
            <span class="who-text"><b>{friend.name}</b>
              {#if friend.missing}<small class="missing">Their file is missing from this computer. Add it again, or remove them.</small>
              {:else}<small class="muted">{friend.game}</small>
                {#if friend.needsRom}<small class="missing">To shuffle {friend.name}'s {friend.game}, pallago needs its ROM on this computer.
                  {#if friend.romAddable}<button class="plain strong rom" onclick={addRomFolder}>Add a ROM folder…</button>{/if}</small>{/if}{/if}</span>
            <button class="plain remove" aria-label="Remove {friend.name}" onclick={() => remove(friend.name)}>
              <Icon name="xmarkCircle" size={18} />
            </button>
          </li>
        {/each}
      </ul>

      <div class="drop" class:targeted={dropTargeted} role="group" aria-label="Friends' files"
        ondragover={(e) => { e.preventDefault(); dropTargeted = true; }}
        ondragleave={() => (dropTargeted = false)} ondrop={drop}>
        {#if adding}
          <Spinner label="Reading the file" /> <span class="small">Reading the file…</span>
        {:else}
          <span class="drop-title">Drop a friend's file here</span>
          <button class="plain small strong" onclick={pick}>Add a friend's file…</button>
        {/if}
      </div>
      {#if refusal}<p class="small hint" role="alert">{refusal}</p>{/if}
    </section>

    <fieldset class="where">
      <legend>Where it runs</legend>
      <div class="options">
        <label class="opt">
          <input type="radio" class="sr-only" name="where" value={true} bind:group={website} />
          <span class="indicator" aria-hidden="true"></span>
          <span class="copy">
            <b>On archipelago.gg</b>
            <span class="small muted">Recommended when your friends are somewhere else. Everyone joins from anywhere with one link. Needs an internet connection.</span>
          </span>
        </label>
        <label class="opt">
          <input type="radio" class="sr-only" name="where" value={false} bind:group={website} />
          <span class="indicator" aria-hidden="true"></span>
          <span class="copy">
            <b>On this computer</b>
            <span class="small muted">Friends on your Wi-Fi can join. Friends elsewhere need your router to let them in (port forwarding, port 38281). Stops when you quit pallago.{firewall ? ` ${firewall}` : ""}</span>
          </span>
        </label>
      </div>
    </fieldset>
    {#if website}
      <p class="small muted">Start sends your shuffled game to archipelago.gg, a community website that pallago doesn't run, and it runs your game there.</p>
    {/if}

    {#if error}<p class="small hint" role="alert">{error}</p>{/if}

    <div class="foot">
      <button class="plain back" onclick={onDone}><Icon name="chevronLeft" size={12} /> Home</button>
      <div class="end">
        <button class="plain small muted" onclick={discard} disabled={busy || adding}>Discard this game</button>
        <button class="accent-button" disabled={!canStart} onclick={start}>Start the game</button>
      </div>
    </div>
    {#if !(game.friends?.length)}<p class="small muted note">Add at least one friend's file to start.</p>{/if}
  {/if}
</div>

<style>
  .wrap { width: 660px; max-width: 100%; margin: 0 auto; padding: 26px 0; }
  h1 { font-size: 22px; margin-top: 18px; }
  .sub { font-size: 13px; margin-top: 3px; }
  h2 { font-size: 15px; font-weight: 600; }
  .small { font-size: 12px; }
  .strong { font-weight: 600; color: var(--accent-text); }
  .hint { margin-top: 6px; }
  .card { margin-top: 14px; padding: 16px; }
  .invite .message { font-size: 13px; line-height: 1.5; margin: 0; }
  .actions { display: flex; justify-content: flex-end; margin-top: 10px; }
  .who { display: flex; flex-direction: column; gap: 10px; }
  ul { list-style: none; margin: 0; padding: 0; }
  .person { display: flex; align-items: center; gap: 10px; padding: 6px 0; }
  .who-text { flex: 1; display: flex; flex-direction: column; min-width: 0; }
  .who-text b { font-size: 13px; }
  .who-text small { font-size: 12px; }
  .remove { color: var(--muted); display: grid; place-items: center; }
  .remove:hover { color: var(--hint); }
  .missing { color: var(--hint); }
  .rom { font-size: 12px; }
  .drop {
    display: flex; align-items: center; justify-content: center; gap: 8px; flex-wrap: wrap; padding: 14px 12px;
    text-align: center; border: 1.5px dashed color-mix(in srgb, var(--accent) 50%, transparent); border-radius: 10px;
    background: color-mix(in srgb, var(--accent) 7%, transparent);
  }
  .drop.targeted { background: color-mix(in srgb, var(--accent) 16%, transparent); }
  .drop-title { font-size: 13px; font-weight: 600; }
  fieldset { border: 0; margin: 14px 0 0; padding: 0; }
  legend { font-size: 15px; font-weight: 600; padding: 0; margin-bottom: 2px; }
  .options { display: flex; flex-direction: column; gap: 10px; margin-top: 10px; }
  .opt {
    position: relative; display: flex; gap: 12px; align-items: flex-start; padding: 12px; border-radius: 12px;
    border: 2px solid var(--separator); cursor: pointer;
    transition: border-color var(--dur-base) var(--ease-out), background-color var(--dur-base) var(--ease-out);
  }
  .opt:has(:checked) { border-color: var(--accent); background: color-mix(in srgb, var(--accent) 8%, transparent); }
  .opt:has(:focus-visible) { outline: 2px solid var(--focus); outline-offset: 2px; }
  .indicator { flex: none; width: 18px; height: 18px; border-radius: 50%; border: 2px solid var(--muted); margin-top: 1px; }
  .opt:has(:checked) .indicator { border: 6px solid var(--accent); }
  .opt .copy { display: flex; flex-direction: column; gap: 2px; }
  .note { margin-top: 10px; text-align: right; }
  .foot { display: flex; justify-content: space-between; align-items: center; margin-top: 18px; }
  .end { display: flex; align-items: center; gap: 14px; }
  .back { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted); }
</style>
