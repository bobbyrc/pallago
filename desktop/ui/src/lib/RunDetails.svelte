<script lang="ts">
  // The drawer for one run: its cover, progress, the action, the facts and the less common actions.
  import { tick } from "svelte";
  import type { Backend, SavedGame, Shell } from "./api";
  import { artLoader } from "./art";
  import CoverArt from "./CoverArt.svelte";
  import ProgressBar from "./ProgressBar.svelte";
  import { actionOf, runsOn, type Live } from "./runs";
  import { exactTime, relativeTime } from "./time";

  // live is set only when this run is the live connection.
  let { backend, shell, run, load, live, onopen, onrenamed, onrenamefailed, ondeleted, ontracker, onlaunch, ondisconnect, ondeletefailed }: {
    backend: Backend; shell: Shell; run: SavedGame;
    load: ReturnType<typeof artLoader>;
    live: Live | null;
    onopen: () => void; onrenamed: (run: SavedGame) => void; onrenamefailed: (id: string, message: string) => void;
    ondeleted: (run: SavedGame) => void; ontracker: () => void; onlaunch: () => void; ondisconnect: () => void; ondeletefailed: (id: string, message: string) => void;
  } = $props();

  let error = $state("");
  const now = Date.now();
  const playing = $derived(live !== null && !run.starting);
  let primary = $state<HTMLButtonElement>();
  const action = $derived(actionOf(run, playing));
  const players = $derived([run.name, ...(run.friends ?? []).map((f) => f.name)].join(", "));
  const when = (ms: number) => ({ iso: new Date(ms).toISOString(), exact: exactTime(ms), rel: relativeTime(ms, now) });
  const made = $derived(when(run.createdMs));
  const played = $derived(run.playedMs === null ? null : when(run.playedMs));

  // Rename: the headline becomes a field; Enter or leaving it saves, Escape cancels.
  let renaming = $state<string | null>(null);
  let renameButton = $state<HTMLButtonElement>();
  const editing = (node: HTMLInputElement) => { node.focus(); node.select(); };
  async function saveRename() {
    if (renaming === null) return;
    const typed = renaming.trim();
    const mine = run;   // the drawer may show another run by the time the save returns
    renaming = null;
    if (typed === mine.title) return;
    try {
      onrenamed(await backend.gameRename(mine.id, typed));
      error = "";
    } catch (e) {
      error = (e as Error).message;
      onrenamefailed(mine.id, error);   // the drawer may be closed by now, so the page shows it too
    }
  }
  async function renameKey(e: KeyboardEvent) {
    if (e.key === "Enter") { e.preventDefault(); void saveRename(); void tick().then(() => renameButton?.focus()); }
    else if (e.key === "Escape") { e.stopPropagation(); renaming = null; void tick().then(() => renameButton?.focus()); }
  }

  // Copy the invite link: a joined or own run's link is kept by pallago.
  let copied = $state(false);
  async function copy() {
    if (!run.link) return;
    try { await shell.copyText(run.link); copied = true; error = ""; } catch (e) { error = (e as Error).message; }
  }

  // Save a copy of the settings file, as the Starting screen does.
  let savedPath = $state("");
  async function saveSettings() {
    const path = await shell.pickSavePath("Save your settings file", `${run.name}.yaml`);
    if (!path) return;
    try { await backend.gameSaveSettings(run.id, path); savedPath = path; error = ""; } catch (e) { error = (e as Error).message; }
  }

  // Delete: a confirmation box replaces the link; Keep it or Escape closes only the box.
  let asking = $state(false);
  let busy = $state(false);
  let deleteError = $state("");
  let deleteLink = $state<HTMLButtonElement>();
  let keep = $state<HTMLButtonElement>();
  const focusIt = (node: HTMLElement) => node.focus();
  async function askDelete() { asking = true; deleteError = ""; }
  async function closeAsk() { asking = false; await tick(); deleteLink?.focus(); }
  function askKey(e: KeyboardEvent) {
    if (e.key === "Escape") { e.stopPropagation(); void closeAsk(); }
  }
  async function confirmDelete() {
    const mine = run;   // the drawer may show another run by the time the delete returns
    busy = true;
    deleteError = "";
    try { await backend.gameForget(mine.id); ondeleted(mine); } catch (e) {
      // Re-enable first: a disabled button drops focus, so the refusal is shown and Keep it takes focus.
      deleteError = (e as Error).message;
      ondeletefailed(mine.id, deleteError);   // the drawer may be closed by now, so the page shows it too
      busy = false;
      await tick();
      keep?.focus();
    }
  }
</script>

<header class="head">
  <span class="cover"><CoverArt name={run.game} platform="other" {load} /></span>
  <div class="names">
    {#if renaming !== null}
      <input class="field rename" aria-label="Name for {run.title}" maxlength="40" autocomplete="off" spellcheck="false"
        bind:value={renaming} use:editing onkeydown={renameKey} onblur={saveRename} />
    {:else}
      <h2 class="rounded">{run.title}</h2>
    {/if}
    <p class="muted">{run.game}</p>
  </div>
</header>

{#if run.total > 0}
  <div class="progress">
    <div class="bar"><ProgressBar done={run.done} total={run.total} /></div>
    <span class="count">{run.done} of {run.total} checks</span>
  </div>
{/if}

<button class="accent-button wide" bind:this={primary} aria-label={action.name} onclick={playing ? ontracker : onopen}>{action.text}</button>
{#if playing}
  {#if !run.running}<button class="second wide" onclick={onlaunch}>Launch game</button>{/if}
  <button class="second wide" onclick={() => { primary?.focus(); ondisconnect(); }}>Disconnect</button>
{/if}

<dl>
  <dt>Players</dt><dd>{players}</dd>
  {#if run.joined}
    <dt>Set up by</dt><dd>A friend</dd>
  {:else}
    <dt>Runs on</dt><dd>{runsOn(run)}</dd>
  {/if}
  <dt>Made</dt>
  <dd><time datetime={made.iso} title={made.exact}>{made.rel}</time></dd>
  <dt>Last played</dt>
  {#if playing}
    <dd>{run.running ? "Playing now" : "Connected"}</dd>
  {:else if played}
    <dd><time datetime={played.iso} title={played.exact}>{played.rel}</time></dd>
  {:else}
    <dd>Not yet</dd>
  {/if}
</dl>

{#if run.link}
  <button class="second wide" onclick={copy}><span aria-live="polite">{copied ? "Copied" : "Copy invite link"}</span></button>
{/if}

<div class="links">
  <!-- Hidden, not removed, while renaming: the links below stay put and the button keeps its focus. -->
  <button class="plain link" bind:this={renameButton} style:visibility={renaming === null ? "visible" : "hidden"}
    onclick={() => (renaming = run.title)}>Rename</button>
  {#if !run.joined}
    <button class="plain link" onclick={saveSettings}>Save settings file…</button>
    {#if savedPath}
      <p class="small">Saved to <code>{savedPath}</code></p>
      <button class="plain link" onclick={() => shell.showInFolder(savedPath)}>Show in folder</button>
    {/if}
  {/if}
  {#if run.starting}
    <p class="muted small">This run is starting. Stop it before you delete it.</p>
  {:else if live}
    <p class="muted small">Disconnect before you delete it.</p>
  {:else if !asking}
    <button class="plain link delete" bind:this={deleteLink} onclick={askDelete}>Delete run…</button>
  {:else}
    <div class="ask" role="alertdialog" aria-labelledby="delete-title" aria-describedby="delete-text" tabindex="-1" onkeydown={askKey}>
      <h3 id="delete-title" class="rounded">Delete {run.title}?</h3>
      <p id="delete-text" class="small">This removes it and its files from this computer and can't be undone.{run.website && run.link ? " The game on archipelago.gg stays there." : ""}</p>
      {#if deleteError}<p class="hint small" role="alert">{deleteError}</p>{/if}
      <div class="row">
        <button class="second" style="color: var(--hint)" disabled={busy} onclick={confirmDelete}>Delete run</button>
        <button class="second" bind:this={keep} use:focusIt disabled={busy} onclick={closeAsk}>Keep it</button>
      </div>
    </div>
  {/if}
</div>

{#if error}<p class="hint small" role="alert">{error}</p>{/if}

<style>
  .head { display: flex; gap: 12px; align-items: center; padding-right: 24px; min-width: 0; }
  .cover { width: 56px; flex: none; }
  .names { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  h2 { font-size: 17px; overflow-wrap: anywhere; }
  .muted { font-size: 12.5px; }
  .rename { padding: 4px 8px; font-size: 15px; }
  .progress { display: flex; align-items: center; gap: 10px; }
  .bar { flex: 1; min-width: 0; display: flex; }
  .count { font-size: 12px; color: var(--muted); font-variant-numeric: tabular-nums; white-space: nowrap; }
  .wide { width: 100%; box-sizing: border-box; padding: 8px 14px; font-size: 13px; }
  dl { display: grid; grid-template-columns: 86px 1fr; gap: 8px 10px; margin: 0; font-size: 12.5px; }
  dt { color: var(--muted); }
  dd { margin: 0; min-width: 0; overflow-wrap: anywhere; }
  .links { display: flex; flex-direction: column; align-items: flex-start; gap: 10px; padding-top: 14px; border-top: 1px solid var(--separator); }
  .link { font-size: 12.5px; color: var(--accent-text); }
  .delete { color: var(--hint); }
  .small { font-size: 12px; }
  code { font-size: 12px; overflow-wrap: anywhere; }
  .ask { align-self: stretch; padding: 12px; border-radius: 12px; display: flex; flex-direction: column; gap: 8px;
    background: color-mix(in srgb, var(--gold) 14%, transparent); border: 1px solid color-mix(in srgb, var(--gold) 45%, transparent); }
  .ask h3 { font-size: 14px; }
  .row { display: flex; gap: 8px; }
  .ask .second { padding: 6px 14px; font-size: 13px; }
</style>
