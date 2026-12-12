<script lang="ts">
  import { onMount } from "svelte";
  import type { Backend, ConnectionStatus, HostedGame, HostView, Shell } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
  import Pill from "../lib/Pill.svelte";
  import Spinner from "../lib/Spinner.svelte";
  import Tile from "../lib/Tile.svelte";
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
  }

  function another() { backend.hostReset(); copied = false; me = ""; }
  const port = (address: string) => address.split(":").pop() ?? "";
</script>

{#snippet header(title: string, subtitle: string)}
  <div class="header">
    <Tile size={40} />
    <div>
      <h1 class="rounded">{title}</h1>
      <p class="subtitle">{subtitle}</p>
    </div>
  </div>
{/snippet}

<div class="scroll">
  <section class="host card">
    <button class="plain back" onclick={onDone}><Icon name="chevronLeft" size={12} /> Home</button>
    {#if host.phase.kind === "hosted"}
      {@const game = host.phase.game}
      {@render header("Your game is ready",
        game.onThisComputer ? "Running on this computer. Keep Pallago open while you play." : "Running on archipelago.gg.")}
      <div class="stack">
        <p class="label">Send your friends this link</p>
        <div class="link">
          <span class="mono">{game.link}</span>
          <button class="plain strong" onclick={() => copy(game.link)}>{copied ? "Copied" : "Copy"}</button>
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
          <select id="me" class="field select" bind:value={me}>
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
    {:else if host.phase.kind === "creating"}
      {@render header("Creating your game", "This usually takes a few seconds.")}
      <div class="row" role="status"><Spinner label="Creating" /> <span>{host.phase.message}</span></div>
      <button class="plain muted cancel" onclick={() => backend.hostStop()}>Cancel</button>
    {:else}
      {@render header("Host a game", "Ask each friend for their player file, add them all here, then create the game.")}
      <div class="drop" class:targeted={dropTargeted} role="group" aria-label="Player files"
        ondragover={(e) => { e.preventDefault(); dropTargeted = true; }}
        ondragleave={() => (dropTargeted = false)} ondrop={drop}>
        {#if host.phase.kind === "reading"}
          <Spinner label="Reading files" />
          <span class="note muted">Reading files…</span>
        {:else}
          <span class="accent-icon"><Icon name="doc" size={20} /></span>
          <span class="drop-title">Drop player files here</span>
          <span class="note muted">Each friend makes one for their game. Its name ends in .yaml.</span>
          <button class="plain strong" onclick={choose}>Choose files…</button>
        {/if}
      </div>
      {#if host.players.length > 0}
        <ul class="list">
          {#each host.players as player (player.id)}
            <li class="player">
              <Tile size={30} />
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
      {#each host.problems as problem (problem)}<p class="note hint">{problem}</p>{/each}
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
              <span class="choice-detail">Friends on your Wi-Fi can join. Friends elsewhere need your router to let them in (port forwarding, port 38281). Stops when you quit Pallago.{firewall ? ` ${firewall}` : ""}</span></span>
          </label>
          {#if onThisComputer}
            <input class="field" bind:value={password} placeholder="Password for friends (optional)"
              aria-label="Password for friends, optional" autocomplete="off" />
          {/if}
        </fieldset>
      {/if}
      {#if host.phase.kind === "failed"}<p class="note hint" role="alert">{host.phase.message}</p>{/if}
      {#if error}<p class="note hint" role="alert">{error}</p>{/if}
      <div><button class="accent-button" disabled={host.players.length === 0 || host.busy} onclick={create}>Create game</button></div>
    {/if}
  </section>
</div>

<style>
  .scroll { flex: 1; padding: 24px 0; display: flex; justify-content: center; align-items: flex-start; }
  .host { width: 480px; padding: 24px; display: flex; flex-direction: column; gap: 16px; }
  .host > .back { align-self: flex-start; }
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
  .select { width: 180px; }
  .drop {
    display: flex; flex-direction: column; align-items: center; gap: 6px; padding: 18px 12px; text-align: center;
    border: 1.5px dashed color-mix(in srgb, var(--accent) 50%, transparent); border-radius: 10px;
    background: color-mix(in srgb, var(--accent) 7%, transparent);
  }
  .drop.targeted { background: color-mix(in srgb, var(--accent) 16%, transparent); }
  .accent-icon { color: var(--accent-text); }
  .drop-title { font-size: 13px; font-weight: 600; }
  ul { list-style: none; margin: 0; padding: 0; }
  .player { display: flex; align-items: center; gap: 10px; padding: 8px 12px; }
  .who { flex: 1; }
  .name { font-size: 13px; font-weight: 600; }
  .game { font-size: 11px; color: var(--muted); margin-top: 1px; }
  .remove { color: var(--muted); display: inline-flex; }
  .remove:disabled { opacity: 0.45; }
  .choice {
    display: flex; align-items: flex-start; gap: 10px; padding: 10px; border-radius: 10px; cursor: pointer;
    background: var(--window); border: 1px solid var(--separator);
  }
  .choice.on { background: color-mix(in srgb, var(--accent) 8%, transparent); border-color: color-mix(in srgb, var(--accent) 60%, transparent); }
  .choice input { accent-color: var(--accent-text); margin: 2px 0 0; }
  .choice-title { display: block; font-size: 13px; font-weight: 600; }
  .choice-detail { display: block; font-size: 11px; color: var(--muted); margin-top: 2px; }
</style>
