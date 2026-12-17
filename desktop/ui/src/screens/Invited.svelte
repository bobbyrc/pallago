<script lang="ts">
  import { onMount } from "svelte";
  import type { Backend, RoomPlayer, Shell } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
  import Spinner from "../lib/Spinner.svelte";
  import Tile from "../lib/Tile.svelte";

  // invited: "I was invited". One box takes the link or the file a friend sent. A link asks which player you are,
  // then the Play step (Starting) joins; a friend's file goes straight there. "I don't have a link yet" opens noLink.
  let { backend, shell, file, onDone, onStarted, onNoLink }: {
    backend: Backend; shell: Shell; file: string | null;
    onDone: () => void; onStarted: (id: string) => void; onNoLink: () => void;
  } = $props();

  type Step = { kind: "box" } | { kind: "looking" } | { kind: "who"; target: string; players: RoomPlayer[] | null };
  let step = $state<Step>({ kind: "box" });
  let link = $state("");
  let name = $state("");
  let runTitle = $state("");   // run-names: optional; empty lets pallago pick one
  let error = $state("");
  let busy = $state(false);
  let dropTargeted = $state(false);

  const players = $derived(step.kind === "who" ? step.players : null);
  const picked = $derived(players?.find((p) => p.name === name) ?? null);
  const canJoin = $derived(!busy && name.trim() !== "" && (players === null || picked !== null));

  onMount(() => {
    if (file) void useFile(file);
    return shell.onFileDrop((d) => {
      dropTargeted = d.kind === "hover";
      if (d.kind === "drop" && d.paths[0]) void useFile(d.paths[0]);
    });
  });

  async function lookUp() {
    if (step.kind !== "box" || !link.trim()) return;
    error = "";
    step = { kind: "looking" };
    try {
      const found = await backend.inviteLookUp(link);
      step = { kind: "who", target: found.target, players: found.players };
      name = found.players?.length === 1 ? found.players[0].name : "";
    } catch (e) {
      step = { kind: "box" };
      error = (e as Error).message;
    }
  }

  async function join() {
    if (step.kind !== "who" || !canJoin) return;
    busy = true;
    error = "";
    try {
      const saved = await backend.gameJoin(step.target, name.trim(), picked?.game ?? "", runTitle);
      onStarted(saved.id);
    } catch (e) {
      error = (e as Error).message;
      busy = false;
    }
  }

  async function useFile(path: string) {
    busy = true;
    error = "";
    try {
      const saved = await backend.gameJoinFile(path);
      onStarted(saved.id);
    } catch (e) {
      error = (e as Error).message;
      busy = false;
    }
  }

  async function chooseFile() {
    const paths = await shell.pickFiles("Choose the file your friend sent", [], false);
    if (paths?.[0]) await useFile(paths[0]);
  }

  // shortcut: a browser drop gives only the file name; in Tauri the full paths arrive through shell.onFileDrop.
  function drop(e: DragEvent) {
    e.preventDefault();
    dropTargeted = false;
    const dropped = e.dataTransfer?.files[0];
    if (dropped) void useFile(dropped.name);
  }

  function back() {
    error = "";
    if (step.kind === "who") step = { kind: "box" };
    else onDone();
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Escape" && !busy) back(); }} />

<div class="wrap" class:targeted={dropTargeted} role="region" aria-label="I was invited"
  ondragover={(e) => { e.preventDefault(); dropTargeted = true; }}
  ondragleave={() => (dropTargeted = false)} ondrop={drop}>
  <h1 class="rounded">You were invited</h1>
  <p class="sub muted">Paste the link your friend sent, or drop the file they sent.</p>

  {#if step.kind !== "who"}
    <form class="card box" onsubmit={(e) => { e.preventDefault(); void lookUp(); }}>
      <label class="small muted" for="invite-link">Link from your friend</label>
      <div class="row">
        <!-- svelte-ignore a11y_autofocus -->
        <input id="invite-link" class="field" bind:value={link} autocomplete="off" spellcheck="false" autofocus
          placeholder="https://archipelago.gg/…" disabled={step.kind === "looking" || busy} />
        <button class="accent-button" type="submit" disabled={!link.trim() || step.kind === "looking" || busy}>Continue</button>
      </div>
      {#if step.kind === "looking"}<p class="row small muted"><Spinner label="Looking it up" /> Looking it up…</p>{/if}
      {#if busy}<p class="row small muted"><Spinner label="Opening the file" /> Opening the file…</p>{/if}
      <p class="small muted">Got a file instead? Drop it anywhere on this window, or
        <button type="button" class="plain small strong inline" onclick={chooseFile} disabled={busy}>choose it…</button></p>
    </form>
  {:else}
    <form class="card box" onsubmit={(e) => { e.preventDefault(); void join(); }}>
      {#if players}
        <fieldset>
          <legend class="small muted">Which one are you?</legend>
          <div class="players">
            {#each players as player (player.name)}
              <label class="player">
                <input type="radio" name="player" value={player.name} bind:group={name} />
                <span class="player-name">{player.name}</span>
                <span class="player-game">{player.game}</span>
              </label>
            {/each}
          </div>
        </fieldset>
      {:else}
        <label class="small muted" for="invite-name">Your name in the game</label>
        <!-- svelte-ignore a11y_autofocus -->
        <input id="invite-name" class="field" bind:value={name} autocomplete="off" spellcheck="false" autofocus
          style="max-width: 240px" />
        <p class="small muted">The name your friend added you as.</p>
      {/if}
      <label class="small muted" for="invite-title">Name this run (optional)</label>
      <input id="invite-title" class="field" bind:value={runTitle} autocomplete="off" spellcheck="false" maxlength="40"
        style="max-width: 240px" />
      <p class="small muted">pallago picks a name if you leave this empty.</p>
      <div class="row end">
        {#if busy}<Spinner label="Joining" />{/if}
        <button class="accent-button" type="submit" disabled={!canJoin}>Join</button>
      </div>
    </form>
  {/if}

  {#if error}<p class="small hint" role="alert">{error}</p>{/if}

  {#if step.kind !== "who"}
    <div class="card no-link">
      <span class="pair-player-file"><Tile size={40} radius={12}><Icon name="play" size={16} /></Tile></span>
      <span class="copy">
        <b>I don't have a link yet</b>
        <small class="muted">Your friend is still setting the game up. Pick your game and settings, and pallago makes the file to send them.</small>
      </span>
      <button class="plain small strong" onclick={onNoLink}>Pick my game</button>
    </div>
  {/if}

  <div class="foot">
    <button class="plain back" onclick={back} disabled={busy}><Icon name="chevronLeft" size={12} /> Back</button>
  </div>
</div>

<style>
  .wrap { width: 660px; max-width: 100%; margin: 0 auto; padding: 26px 0; border-radius: 16px; }
  .wrap.targeted { outline: 2px dashed var(--accent); outline-offset: 6px; }
  h1 { font-size: 22px; margin-top: 18px; }
  .sub { font-size: 13px; margin-top: 3px; }
  .small { font-size: 12px; }
  .strong { font-weight: 600; color: var(--accent-text); }
  .inline { padding: 0; }
  .row { display: flex; align-items: center; gap: 10px; }
  .row.end { justify-content: flex-end; margin-top: 6px; }
  .row .field { flex: 1; }
  .box { display: flex; flex-direction: column; gap: 8px; padding: 16px; margin-top: 14px; }
  .hint { margin-top: 10px; }
  fieldset { border: 0; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  legend { padding: 0; margin-bottom: 6px; }
  .players { max-height: 240px; overflow-y: auto; background: var(--window); border: 1px solid var(--separator); border-radius: 10px; }
  .player { display: flex; align-items: center; gap: 8px; padding: 8px 12px; cursor: pointer; }
  .player + .player { border-top: 1px solid var(--separator); }
  .player input {
    appearance: none; margin: 0; width: 16px; height: 16px; border-radius: 50%; flex: none;
    border: 1.5px solid var(--muted);
  }
  .player input:checked { border-color: var(--accent); background: var(--accent) var(--check-mark) center / 12px no-repeat; }
  .player input:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .player-name { flex: 1; font-size: 13px; }
  .player:has(:checked) .player-name { font-weight: 600; }
  .player-game { font-size: 12px; color: var(--muted); }
  .no-link { display: flex; align-items: center; gap: 12px; padding: 14px 16px; margin-top: 14px; }
  .no-link .copy { flex: 1; display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .no-link b { font-size: 13px; }
  .no-link small { font-size: 12px; }
  .foot { display: flex; justify-content: space-between; align-items: center; margin-top: 18px; }
  .back { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted); }
</style>
