<script lang="ts">
  import { onMount, untrack } from "svelte";
  import type { Backend, ConnectionStatus, RecentRoom, RoomPlayer } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
  import Spinner from "../lib/Spinner.svelte";
  import Tile from "../lib/Tile.svelte";
  import { fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { ms, shake, SLOW } from "../lib/motion";

  // Join a room someone else hosts: paste the link, pick your name, join. The app closes it once connected.
  let { backend, status, resume, onDone }: {
    backend: Backend; status: ConnectionStatus; resume: RecentRoom | null; onDone: () => void;
  } = $props();

  type Step = { kind: "link" } | { kind: "looking" } | { kind: "name"; target: string; address: string; players: RoomPlayer[] };
  let step = $state<Step>({ kind: "link" });
  let target = $state("");
  let name = $state("");
  let password = $state("");   // never persisted
  let error = $state("");
  let joining = $state(false);   // true while a join this screen sent is in flight or connected

  const connecting = $derived(status.kind === "connecting");
  const trimmedName = $derived(name.trim());
  const canJoin = $derived(!connecting && trimmedName !== "");
  const ready = $derived(step.kind === "link" && target.trim() !== "");

  // Only a new refusal replaces the message, not every session snapshot.
  const refusal = $derived(status.kind === "refused" ? status.message : "");
  $effect(() => { if (refusal) { error = refusal; joining = false; } });
  // polish-setup: a new error shakes the form that failed, once.
  let form = $state<HTMLFormElement>();
  $effect(() => { if (error) shake(untrack(() => form)); });

  onMount(() => {
    if (!resume) return;
    target = resume.target;
    name = resume.name;
    lookUp(true);
  });

  /** Works out the room (asking the website for a room link), then shows the name step. */
  async function lookUp(thenJoin = false) {
    if (step.kind !== "link") return;
    error = "";
    step = { kind: "looking" };
    try {
      const room = await backend.lookUpRoom(target);
      const players = room.players ?? [];
      step = { kind: "name", target: room.target, address: room.address, players };
      // A name that isn't in this room (left over from another game) would only be refused.
      if (players.length && !players.some((p) => p.name === trimmedName)) name = players.length === 1 ? players[0].name : "";
    } catch (e) {
      step = { kind: "link" };
      error = (e as Error).message;
      return;
    }
    if (!thenJoin) return;
    if (canJoin) join();
    else error = "Your saved name isn't in this room any more. Pick your name, then press Join.";
  }

  async function join() {
    if (!canJoin || step.kind !== "name") return;
    error = "";
    try { await backend.join(step.target, trimmedName, password === "" ? null : password); joining = true; }
    catch (e) { error = (e as Error).message; }
  }

  // Home must not hang up the game the player is connected to: only a join this screen sent is ours to drop.
  function home() { if (joining) backend.disconnect(); onDone(); }
</script>

<div class="center">
  <section class="join card pair-join" aria-labelledby="join-heading">
    <button class="plain back" onclick={home}><Icon name="chevronLeft" size={12} /> Home</button>
    <div class="header">
      <Tile size={40} radius={12}><Icon name="envelope" size={16} /></Tile>
      <h1 id="join-heading" class="rounded">Join a game</h1>
    </div>
    {#if step.kind !== "name"}
      <form bind:this={form} in:fly={{ y: 8, duration: ms(SLOW), easing: cubicOut }} onsubmit={(e) => { e.preventDefault(); if (ready) lookUp(); }}>
        <label class="label" for="room-link">Room link</label>
        <!-- svelte-ignore a11y_autofocus -->
        <input id="room-link" class="field" bind:value={target} placeholder="https://archipelago.gg/room/…" autofocus
          autocomplete="off" spellcheck="false" />
        <p class="small muted">Your host sends a link like archipelago.gg/room/… or an address like archipelago.gg:38281.</p>
        <div class="row">
          <button class="accent-button" type="submit" disabled={!ready}>Continue</button>
          {#if step.kind === "looking" || connecting}<Spinner label="Looking up the room" />{/if}
        </div>
      </form>
    {:else}
      <form bind:this={form} in:fly={{ y: 8, duration: ms(SLOW), easing: cubicOut }} onsubmit={(e) => { e.preventDefault(); join(); }}>
        {#if step.players.length === 0}
          <label class="label" for="player-name">Your player name</label>
          <!-- svelte-ignore a11y_autofocus -->
          <input id="player-name" class="field" bind:value={name}
            placeholder="The name in your player file" autocomplete="off" autofocus />
        {:else}
          <fieldset>
            <legend class="label">Who are you?</legend>
            <div class="players" style:max-height="224px">
              {#each step.players as player (player.name)}
                <label class="player" class:on={player.name === trimmedName}>
                  <input type="radio" name="player" value={player.name} bind:group={name} />
                  <span class="player-name">{player.name}</span>
                  <span class="player-game">{player.game}</span>
                </label>
              {/each}
            </div>
          </fieldset>
        {/if}
        <label class="label" for="password">Password (only if your host set one)</label>
        <input id="password" class="field" type="password" bind:value={password} autocomplete="off" />
        <div class="row">
          <button class="accent-button" type="submit" disabled={!canJoin}>Join</button>
          {#if connecting}
            <Spinner label="Joining" />
            <button type="button" class="plain muted" onclick={() => { joining = false; backend.disconnect(); }}>Cancel</button>
          {:else}
            <button type="button" class="plain muted" onclick={() => { step = { kind: "link" }; error = ""; }}>Back</button>
          {/if}
        </div>
        <p class="small muted">Room: {step.address}</p>
      </form>
    {/if}
    {#if error}<p class="hint error" role="alert" in:fly={{ y: -4, duration: ms(SLOW), easing: cubicOut }}>{error}</p>{/if}
  </section>
</div>

<style>
  .center { flex: 1; display: grid; place-items: center; padding: 24px; }
  .join { width: 380px; max-width: calc(100% - 32px); padding: 22px; display: flex; flex-direction: column; gap: 14px; align-items: stretch; }
  .join > .back { align-self: flex-start; }
  .header { display: flex; align-items: center; gap: 12px; }
  .back, .row .plain { transition: color var(--dur-base) var(--ease-out), transform var(--dur-fast) var(--ease-out); }
  .back:hover, .row .plain:hover { color: var(--text); }
  h1 { font-size: 17px; }
  form { display: flex; flex-direction: column; gap: 4px; }
  form > .small, form > .row { margin-top: 10px; }
  form > label.label:not(:first-child) { margin-top: 10px; }
  .small { font-size: 11px; }
  .row { display: flex; align-items: center; gap: 10px; }
  .row .plain { font-size: 13px; }
  .error { font-size: 12px; }
  fieldset { border: 0; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; }
  legend { padding: 0; margin-bottom: 4px; }
  .players { overflow-y: auto; background: var(--window); border: 1px solid var(--separator); border-radius: 10px; }
  .player {
    display: flex; flex-wrap: wrap; align-items: center; gap: 2px 8px; padding: 8px 12px; cursor: pointer;
    transition: background-color var(--dur-base) var(--ease-out);
  }
  .player + .player { border-top: 1px solid var(--separator); }
  .player:hover { background: color-mix(in srgb, var(--text) 4%, transparent); }
  .player input {
    appearance: none; margin: 0; width: 16px; height: 16px; border-radius: 50%; flex: none;
    border: 1.5px solid var(--muted); transition: transform var(--dur-fast) var(--ease-spring);
  }
  .player:active input { transform: scale(0.9); }
  .player input:checked { border-color: var(--accent); background: var(--accent) var(--check-mark) center / 12px no-repeat; }
  .player input:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .player-name { flex: 1 0 auto; font-size: 13px; white-space: nowrap; }
  .player.on .player-name { font-weight: 600; }
  /* A long game name moves under the player's name rather than squeezing it. */
  .player-game { margin-left: auto; font-size: 12px; color: var(--muted); text-align: right; }
</style>
