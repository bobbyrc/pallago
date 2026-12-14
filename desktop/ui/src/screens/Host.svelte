<script lang="ts">
  import { onMount, untrack } from "svelte";
  import type { Backend, ConnectionStatus, HostedGame, HostView, Shell } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
  import Pill from "../lib/Pill.svelte";
  import Spinner from "../lib/Spinner.svelte";
  import Tile from "../lib/Tile.svelte";
  import { fade, fly } from "svelte/transition";
  import { flip } from "svelte/animate";
  import { cubicOut } from "svelte/easing";
  import { ms, pop, shake, BASE, FAST, SLOW } from "../lib/motion";
  import { currentOs, FIREWALL } from "../lib/os";

  // Host a game: collect everyone's player files, create the game on archipelago.gg or this computer, share the link.
  let { backend, shell, status, onDone }: {
    backend: Backend; shell: Shell; status: ConnectionStatus; onDone: () => void;
  } = $props();

  let host = $state<HostView>({ players: [], problems: [], phase: { kind: "collecting" }, busy: false });
  let onThisComputer = $state(false);
  let password = $state("");
  let me = $state("");
  let joining = $state(false);
  let copied = $state(false);
  let dropTargeted = $state(false);
  let seen = false;   // a snapshot event arrived, so the first host() reply is older
  let error = $state("");
  const firewall = FIREWALL[currentOs()];

  onMount(() => {
    const stop = backend.onEvent((e) => { if (e.kind === "host") { seen = true; host = e.value; } });
    backend.host().then((h) => { if (!seen) host = h; });
    // Only the drop zone takes files, so a drop while the game is starting or running is ignored.
    const stopDrop = shell.onFileDrop((d) => {
      dropTargeted = d.kind === "hover";
      if (d.kind === "drop" && d.paths.length && dropZoneShown) add(d.paths);
    });
    return () => { stop(); stopDrop(); };
  });

  $effect(() => { if (status.kind === "refused" || status.kind === "idle") joining = false; });
  $effect(() => {
    if (!host.players.some((p) => p.name === me)) me = host.players[0]?.name ?? "";
  });

  const failedPlayer = $derived(host.phase.kind === "failed" ? host.phase.player : null);
  const dropZoneShown = $derived(host.phase.kind !== "hosted" && host.phase.kind !== "creating");

  async function choose() {
    const paths = await shell.pickFiles("Choose player files", ["yaml", "yml"], true);
    if (paths?.length) await add(paths);
  }

  // shortcut: a browser drop gives only file names; in Tauri the full paths arrive through shell.onFileDrop.
  function drop(e: DragEvent) {
    e.preventDefault();
    dropTargeted = false;
    const names = [...(e.dataTransfer?.files ?? [])].map((f) => f.name);
    if (names.length) add(names);
  }

  async function add(paths: string[]) {
    error = "";
    try { await backend.hostAdd(paths); } catch (e) { error = (e as Error).message; }
  }

  async function create() {
    error = "";
    try { await backend.hostCreate(onThisComputer ? { kind: "thisComputer", password } : { kind: "website" }); }
    catch (e) { error = (e as Error).message; }
  }

  async function join(game: HostedGame) {
    joining = true;
    error = "";
    try { await backend.join(game.joinAddress, me, game.password); } catch (e) { joining = false; error = (e as Error).message; }
  }

  // The web view's clipboard: local to the window, so it needs no Shell call.
  async function copy(link: string) {
    copied = await navigator.clipboard.writeText(link).then(() => true, () => false);
    if (copied) pop(copyButton);
  }

  function another() { backend.hostReset(); copied = false; me = ""; }
  const port = (address: string) => address.split(":").pop() ?? "";

  // polish-setup: a new failure shakes the Create button once; Copied pops its button.
  let createRow = $state<HTMLElement>();
  let copyButton = $state<HTMLElement>();
  const failure = $derived(host.phase.kind === "failed" ? host.phase.message : error);
  $effect(() => { if (failure) shake(untrack(() => createRow)); });
</script>

{#snippet header(title: string, subtitle: string, icon: string)}
  <div class="header">
    <Tile size={40} radius={12}><Icon name={icon} size={16} /></Tile>
    <div>
      <h1 class="rounded">{title}</h1>
      <p class="subtitle">{subtitle}</p>
    </div>
  </div>
{/snippet}

<div class="scroll">
  <section class="host card pair-host">
    <button class="plain back" onclick={onDone}><Icon name="chevronLeft" size={12} /> Home</button>
    {#if host.phase.kind === "hosted"}
      {@const game = host.phase.game}
      <div class="phase" in:fly={{ y: 8, duration: ms(SLOW), easing: cubicOut }}>
      {@render header("Your game is ready",
        game.onThisComputer ? "Running on this computer. Keep pallago open while you play." : "Running on archipelago.gg.", "check")}
      <div class="stack">
        <p class="label">Send your friends this link</p>
        <div class="link">
          <span class="mono">{game.link}</span>
          <button class="plain strong" bind:this={copyButton} onclick={() => copy(game.link)}>{copied ? "Copied" : "Copy"}</button>
        </div>
        {#if game.link !== game.address}<p class="note muted">Room address: {game.address}</p>{/if}
        {#if game.password}<p class="note muted">Password: {game.password}</p>{/if}
        {#if game.onThisComputer}
          <p class="note muted">Friends on other networks can join only if your router forwards port {port(game.address)} to this computer.</p>
        {/if}
      </div>
      <div class="stack">
        <label class="label" for="me">Playing too? Join as</label>
        <div class="row">
          <select id="me" class="field select field-select" bind:value={me}>
            {#each host.players as player (player.id)}<option value={player.name}>{player.name}</option>{/each}
          </select>
          <button class="accent-button" disabled={!me || joining} onclick={() => join(game)}>Join as {me}</button>
          {#if joining}<Spinner label="Joining" />{/if}
        </div>
        {#if status.kind === "refused"}<p class="note hint" role="alert">{status.message}</p>{/if}
        {#if error}<p class="note hint" role="alert">{error}</p>{/if}
      </div>
      <div class="row wide">
        {#if game.onThisComputer}<button class="plain hint" onclick={() => backend.hostStop()}>Stop game</button>{/if}
        <button class="plain muted" onclick={another}>Host another game</button>
      </div>
      </div>
    {:else if host.phase.kind === "creating"}
      <div class="phase" in:fly={{ y: 8, duration: ms(SLOW), easing: cubicOut }}>
      {@render header("Creating your game", "This usually takes a few seconds.", "people")}
      <div class="row" role="status"><Spinner label="Creating" /> <span>{host.phase.message}</span></div>
      <button class="plain muted cancel" onclick={() => backend.hostStop()}>Cancel</button>
      </div>
    {:else}
      <div class="phase" in:fly={{ y: 8, duration: ms(SLOW), easing: cubicOut }}>
      {@render header("Host a game", "Ask each friend for their player file, add them all here, then create the game.", "people")}
      <div class="drop" class:targeted={dropTargeted} role="group" aria-label="Player files"
        ondragover={(e) => { e.preventDefault(); dropTargeted = true; }}
        ondragleave={() => (dropTargeted = false)} ondrop={drop}>
        {#if host.phase.kind === "reading"}
          <Spinner label="Reading files" />
          <span class="note muted">Reading files…</span>
        {:else}
          <span class="pair-player-file"><Tile size={36} radius={11}><Icon name="doc" size={16} /></Tile></span>
          <span class="drop-title">Drop player files here</span>
          <span class="note muted">Each friend makes one for their game. Its name ends in .yaml.</span>
          <button class="plain strong" onclick={choose}>Choose files…</button>
        {/if}
      </div>
      {#if host.players.length > 0}
        <ul class="list">
          {#each host.players as player (player.id)}
            <li class="player" in:fly={{ y: -6, duration: ms(BASE), easing: cubicOut }} out:fade={{ duration: ms(FAST) }}
              animate:flip={{ duration: ms(BASE), easing: cubicOut }}>
              <span class="pair-player-file"><Tile size={30} radius={9}><Icon name="doc" size={13} /></Tile></span>
              <div class="who">
                <div class="name">{player.name}</div>
                <div class="game">{player.game}</div>
              </div>
              {#if player.name === failedPlayer}<Pill text="Needs a fix" style="hint" />{/if}
              <button class="plain remove" disabled={host.busy} onclick={() => backend.hostRemove(player.id)}
                aria-label="Remove {player.name}"><Icon name="xmarkCircle" size={16} /></button>
            </li>
          {/each}
        </ul>
      {/if}
      {#each host.problems as problem (problem)}<p class="note hint" in:fly={{ y: -4, duration: ms(BASE), easing: cubicOut }}>{problem}</p>{/each}
      {#if host.players.length > 0}
        <fieldset class="stack">
          <legend class="label">Where should the game run?</legend>
          <label class="choice" class:on={!onThisComputer}>
            <input type="radio" name="where" value={false} bind:group={onThisComputer} />
            <span><span class="choice-title">On archipelago.gg</span>
              <span class="choice-detail">Recommended. Friends join from anywhere with the link. Needs an internet connection.</span></span>
          </label>
          <label class="choice" class:on={onThisComputer}>
            <input type="radio" name="where" value={true} bind:group={onThisComputer} />
            <span><span class="choice-title">On this computer</span>
              <span class="choice-detail">Friends on your Wi-Fi can join. Friends elsewhere need your router to let them in (port forwarding, port 38281). Stops when you quit pallago.{firewall ? ` ${firewall}` : ""}</span></span>
          </label>
          {#if onThisComputer}
            <input class="field" bind:value={password} placeholder="Password for friends (optional)" in:fly={{ y: -4, duration: ms(BASE), easing: cubicOut }}
              aria-label="Password for friends, optional" autocomplete="off" />
          {/if}
        </fieldset>
      {/if}
      {#if host.phase.kind === "failed"}<p class="note hint" role="alert">{host.phase.message}</p>{/if}
      {#if error}<p class="note hint" role="alert">{error}</p>{/if}
      <div bind:this={createRow}><button class="accent-button" disabled={host.players.length === 0 || host.busy} onclick={create}>Create game</button></div>
      </div>
    {/if}
  </section>
</div>

<style>
  .scroll { flex: 1; padding: 24px 0; display: flex; justify-content: center; align-items: flex-start; }
  .host { width: 480px; max-width: calc(100% - 32px); padding: 24px; display: flex; flex-direction: column; gap: 16px; }
  .host > .back { align-self: flex-start; }
  .phase { display: flex; flex-direction: column; gap: 16px; }
  .back, .row .plain, .cancel { transition: color var(--dur-base) var(--ease-out), transform var(--dur-fast) var(--ease-out); }
  .back:hover, .row .plain.muted:hover, .cancel:hover { color: var(--text); }
  .strong:hover, .row .plain.hint:hover { text-decoration: underline; text-underline-offset: 2px; }
  .header { display: flex; align-items: center; gap: 12px; }
  h1 { font-size: 17px; }
  .subtitle { font-size: 12px; color: var(--muted); margin-top: 2px; }
  .stack { display: flex; flex-direction: column; gap: 6px; }
  fieldset.stack { border: 0; margin: 0; padding: 0; gap: 8px; }
  legend { padding: 0; margin-bottom: 8px; }
  .row { display: flex; align-items: center; gap: 10px; }
  .row.wide { gap: 16px; }
  .row .plain, .cancel { font-size: 13px; }
  .cancel { align-self: flex-start; }
  .note { font-size: 12px; }
  .strong { font-size: 12px; font-weight: 600; color: var(--accent-text); }
  .link {
    display: flex; align-items: center; gap: 8px; padding: 9px 12px;
    background: var(--window); border: 1px solid var(--separator); border-radius: 8px;
  }
  .mono { flex: 1; font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace; font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; user-select: text; }
  /* Sized to the longest name; a long name moves the Join button to the next line instead of clipping. */
  .select { width: auto; min-width: 140px; max-width: 100%; flex: none; }
  .stack .row { flex-wrap: wrap; }
  .row .accent-button { flex: none; white-space: nowrap; }
  .drop {
    display: flex; flex-direction: column; align-items: center; gap: 6px; padding: 18px 12px; text-align: center;
    border: 1.5px dashed color-mix(in srgb, var(--c) 55%, var(--separator)); border-radius: 12px;
    background:
      radial-gradient(120% 140% at 0% 0%, color-mix(in srgb, var(--c) 10%, transparent), transparent 60%),
      radial-gradient(120% 140% at 100% 100%, color-mix(in srgb, var(--c2) 10%, transparent), transparent 60%),
      var(--window);
    transition: border-color var(--dur-base) var(--ease-out), box-shadow var(--dur-base) var(--ease-out),
      transform var(--dur-base) var(--ease-out);
  }
  .drop:hover, .drop.targeted { border-color: var(--c); box-shadow: var(--shadow-rest); }
  .drop :global(.tile) { margin-bottom: 4px; }
  /* The grow and the chip's tip are movement, so reduce motion leaves them out. */
  @media (prefers-reduced-motion: no-preference) {
    .drop.targeted { transform: scale(1.01); }
    .drop:hover :global(.tile), .drop.targeted :global(.tile) { transform: rotate(-6deg) scale(1.08); }
  }
  .drop-title { font-size: 13px; font-weight: 600; }
  ul { list-style: none; margin: 0; padding: 0; }
  .player { display: flex; align-items: center; gap: 10px; padding: 8px 12px; }
  .who { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .name { font-size: 13px; font-weight: 600; }
  .game { font-size: 11px; color: var(--muted); margin-top: 1px; }
  .remove {
    color: var(--muted); display: inline-flex; border-radius: 50%;
    transition: color var(--dur-base) var(--ease-out), transform var(--dur-fast) var(--ease-out);
  }
  .remove:hover:not(:disabled) { color: var(--hint); }
  .remove:disabled { opacity: 0.45; }
  .choice {
    display: flex; align-items: flex-start; gap: 10px; padding: 10px 12px; border-radius: 12px; cursor: pointer;
    background: var(--window); border: 1.5px solid var(--separator);
    transition: border-color var(--dur-base) var(--ease-out), background-color var(--dur-base) var(--ease-out);
  }
  .choice:hover { border-color: color-mix(in srgb, var(--accent) 45%, var(--separator)); }
  .choice.on { background: color-mix(in srgb, var(--accent) 8%, var(--window)); border-color: var(--accent); }
  .choice input {
    appearance: none; flex: none; width: 18px; height: 18px; margin: 0; border-radius: 50%;
    border: 2px solid var(--muted); background: var(--panel);
  }
  .choice input:checked { border: 6px solid var(--accent); }
  .choice input:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .choice-title { display: block; font-size: 13px; font-weight: 600; }
  .choice-detail { display: block; font-size: 11px; color: var(--muted); margin-top: 2px; }
</style>
