<script lang="ts">
  import { onMount } from "svelte";
  import type { Backend, CommunityView, InstalledWorld, ListedWorld, Shell } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
  import Pill from "../lib/Pill.svelte";
  import Spinner from "../lib/Spinner.svelte";
  import Tile from "../lib/Tile.svelte";
  import { relativeTime } from "../lib/time";
  // polish-library: the installed rows and the install status fade in; motion is off when the OS asks for less
  import { fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { BASE, ms } from "../lib/motion";

  // Community games: .apworld files that add games to Archipelago. Every install is confirmed first,
  // because a community game is Python code that runs on this computer.
  let { backend, shell, file = null, onDone }: {
    backend: Backend; shell: Shell;
    file?: string | null;   // an .apworld the player opened or dropped: confirm installing it
    onDone: () => void;     // back to the Library
  } = $props();

  /** What the confirmation names, and what Install then does. */
  interface Confirm { game: string; version: string | null; from: string; replaces: string | null; install: () => Promise<CommunityView> }

  const SHOWN = 100;
  let view = $state<CommunityView>({ installed: [], list: { kind: "loading" }, showAfterDark: false, busy: null, checking: false });
  let seen = false;   // a snapshot event arrived, so the first community() reply is older
  let search = $state("");
  let problem = $state("");
  let confirm = $state<Confirm | null>(null);
  let dialog = $state<HTMLDialogElement>();

  onMount(() => {
    const stop = backend.onEvent((e) => { if (e.kind === "community") { seen = true; view = e.value; } });
    backend.community().then((v) => { if (!seen) view = v; });
    if (file) void askFile(file);
    const stopDrop = shell.onFileDrop((d) => { if (d.kind === "drop" && d.paths[0]) void askFile(d.paths[0]); });
    return () => { stop(); stopDrop(); };
  });

  $effect(() => {
    if (confirm && dialog && !dialog.open) dialog.showModal();
    if (!confirm && dialog?.open) dialog.close();
  });

  async function askFile(path: string) {
    problem = "";
    try {
      const pending = await backend.communityInspectFile(path);
      confirm = { game: pending.game, version: pending.version, from: `From the file ${pending.file}.`,
        replaces: pending.replaces, install: () => backend.communityInstallFile(path, pending.sha256) };
    } catch (e) {
      problem = String(e instanceof Error ? e.message : e);
    }
  }

  async function chooseFile() {
    const picked = await shell.pickFiles("Choose a game file (.apworld)", ["apworld"], false);
    if (picked?.[0]) await askFile(picked[0]);
  }

  function askListed(id: string, game: string, version: string, repo: string, installed: string | null) {
    problem = "";
    confirm = { game, version, from: `From ${repo} on GitHub.`, replaces: installed, install: () => backend.communityInstall(id) };
  }

  async function install() {
    const chosen = confirm;
    confirm = null;
    if (!chosen) return;
    try {
      view = await chosen.install();
    } catch (e) {
      problem = String(e instanceof Error ? e.message : e);
    }
  }

  async function remove(world: InstalledWorld) {
    problem = "";
    try { view = await backend.communityRemove(world.path); } catch (e) { problem = String(e instanceof Error ? e.message : e); }
  }

  const matches = (w: ListedWorld, words: string[]) => {
    const text = `${w.game} ${w.description} ${w.authors.join(" ")}`.toLowerCase();
    return words.every((word) => text.includes(word));
  };
  const words = $derived(search.toLowerCase().split(/\s+/).filter(Boolean));
  const found = $derived(view.list.kind === "ready" ? view.list.worlds.filter((w) => matches(w, words)) : []);
  // A traceback ends with the exception itself; a plain sentence is one line.
  const lastLine = (text: string) => text.split("\n").filter(Boolean).at(-1) ?? text;
  const origin = (w: InstalledWorld) =>
    w.repo ? `From ${w.repo}` : w.fromFile ? `From ${w.fromFile}` : w.error ? "" : "Added by hand";
  const busy = $derived(view.busy !== null);
</script>

<div class="scroll">
  <section class="community card pair-library">
    <button class="plain back" onclick={onDone}><Icon name="chevronLeft" size={12} /> Library</button>
    <div class="header">
      <Tile size={40}><Icon name="people" size={20} /></Tile>
      <div>
        <h1 class="rounded">Community games</h1>
        <p class="subtitle">Games other players made for Archipelago. pallago adds them to its own copy of Archipelago.</p>
      </div>
    </div>

    {#if view.busy}
      <p class="status" aria-live="polite" in:fly={{ y: 6, duration: ms(BASE), easing: cubicOut }}><Spinner label="Installing" /> Installing {view.busy}…</p>
    {/if}
    {#if problem}<p class="note hint" role="alert">{problem}</p>{/if}

    <div class="stack">
      <h2 class="label caps">INSTALLED</h2>
      {#if view.installed.length === 0}
        <p class="note muted">No community games yet. Install one from the list below, or from a .apworld file someone sent you.</p>
      {:else}
        <ul class="list">
          {#each view.installed as world (world.path)}
            <li class="installed" in:fly={{ y: 6, duration: ms(BASE), easing: cubicOut }}>
              <div class="world">
              <div class="who">
                <div class="name">{world.game}{#if world.version}<span class="version">&nbsp;{world.version}</span>{/if}</div>
                {#if origin(world)}<div class="detail">{origin(world)}</div>{/if}
              </div>
              {#if world.update && world.listId}
                {@const listId = world.listId}
                {@const update = world.update}
                <button class="accent-button" disabled={busy}
                  onclick={() => askListed(listId, world.game, update, world.repo ?? "", world.version ?? "")}>Update to {world.update}</button>
              {/if}
              <button class="plain muted" disabled={busy} onclick={() => remove(world)} aria-label="Remove {world.game}">Remove</button>
              </div>
              {#if world.error}
                <div class="error">
                  <Pill text="Couldn't load" style="hint" />
                  <span class="error-text">{lastLine(world.error)}</span>
                </div>
                {#if world.error.includes("\n")}
                  <details><summary class="detail">Archipelago's error</summary><pre>{world.error}</pre></details>
                {/if}
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
      <div class="row">
        <button class="plain link" onclick={chooseFile} disabled={busy}>Install from file…</button>
        {#if view.checking}<span class="status"><Spinner label="Checking" /> Checking which games load…</span>{/if}
      </div>
    </div>

    <div class="stack">
      <h2 class="label caps">COMMUNITY LIST</h2>
      <p class="note muted">
        Kept by players at github.com/silasary/apworlds. Nobody checks what these games do, so install only games from
        people you trust.
      </p>
      <div class="row">
        <input class="field" type="search" placeholder="Search games, descriptions and authors" aria-label="Search the community list" bind:value={search} />
        <label class="toggle"><input type="checkbox" checked={view.showAfterDark}
          onchange={(e) => backend.communityShowAfterDark(e.currentTarget.checked)} /> Show 18+ games</label>
      </div>
      {#if view.list.kind === "loading"}
        <p class="status"><Spinner label="Loading" /> Getting the community list…</p>
      {:else if view.list.kind === "failed"}
        <div class="row">
          <p class="note hint" role="alert">{view.list.message}</p>
          <button class="plain link" onclick={async () => (view = await backend.communityRetry())}>Try again</button>
        </div>
      {:else}
        {#if view.list.stale}
          <p class="note muted">Couldn't refresh the list, so this is the copy from {relativeTime(view.list.fetchedAt * 1000, Date.now())}.</p>
        {/if}
        {#if found.length === 0}
          <p class="note muted">No games match “{search}”.</p>
        {:else}
          <ul class="list">
            {#each found.slice(0, SHOWN) as w (w.id)}
              {@const update = view.installed.find((i) => i.listId === w.id)?.update}
              <li class="world">
                <div class="who">
                  <div class="name">{w.game}<span class="version">&nbsp;{w.version}</span></div>
                  <div class="detail">{[w.authors.join(", "), w.repo].filter(Boolean).join(" · ")}</div>
                  {#if w.description}<div class="description">{w.description}</div>{/if}
                </div>
                {#if w.installedVersion !== null && !update}
                  <Pill text="Installed" style="muted" />
                {:else}
                  <button class="accent-button" disabled={busy} aria-label="{w.installedVersion ? 'Update' : 'Install'} {w.game}"
                    onclick={() => askListed(w.id, w.game, w.version, w.repo, w.installedVersion)}>{w.installedVersion ? "Update" : "Install"}</button>
                {/if}
              </li>
            {/each}
          </ul>
          {#if found.length > SHOWN}
            <p class="note muted">and {found.length - SHOWN} more: search to find them.</p>
          {/if}
        {/if}
      {/if}
    </div>
  </section>
</div>

<dialog bind:this={dialog} aria-labelledby="confirm-title" onclose={() => (confirm = null)}>
  {#if confirm}
    <h2 id="confirm-title" class="rounded">Install {confirm.game}{confirm.version ? ` ${confirm.version}` : ""}?</h2>
    <p>{confirm.from}</p>
    <p>Community games are Python code that runs on this computer with your permissions. Install only games from people you trust.</p>
    {#if confirm.replaces !== null}
      <p>{confirm.replaces ? `Replaces version ${confirm.replaces}.` : "Replaces the copy that's installed."}</p>
    {/if}
    <div class="buttons">
      <button class="plain" onclick={() => (confirm = null)}>Cancel</button>
      <button class="accent-button" onclick={install}>Install</button>
    </div>
  {/if}
</dialog>

<style>
  .scroll { flex: 1; padding: 24px 0; display: flex; justify-content: center; align-items: flex-start; }
  .community { width: 560px; padding: 24px; display: flex; flex-direction: column; gap: 18px; }
  .community > .back { align-self: flex-start; }
  .header { display: flex; align-items: center; gap: 12px; }
  h1 { font-size: 17px; }
  .subtitle { font-size: 12px; color: var(--muted); margin-top: 2px; }
  .caps { letter-spacing: 0.6px; }
  .stack { display: flex; flex-direction: column; gap: 8px; }
  .row { display: flex; align-items: center; gap: 10px; font-size: 13px; }
  .row .field { flex: 1; }
  .note { font-size: 12px; }
  .status { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted); }
  .toggle { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; white-space: nowrap; }
  ul.list {
    list-style: none; margin: 0; padding: 0;
    background: var(--window); border: 1px solid var(--separator); border-radius: 8px;
    /* polish-library: clip row hover tints to the rounded corners */
    overflow: hidden;
  }
  .list > li { padding: 8px 12px; }
  .list > li + li { border-top: 1px solid var(--separator); }
  .world { display: flex; align-items: center; gap: 10px; }
  .who { flex: 1; min-width: 0; }
  .name { font-size: 13px; font-weight: 600; }
  /* polish-library: a version never breaks at its hyphen. */
  .version { font-weight: 400; color: var(--muted); white-space: nowrap; }
  .detail { font-size: 11px; color: var(--muted); margin-top: 2px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .description {
    font-size: 12px; margin-top: 4px;
    display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden;
  }
  .error { display: flex; align-items: flex-start; gap: 8px; margin-top: 6px; font-size: 12px; min-width: 0; }
  .error-text { min-width: 0; overflow-wrap: anywhere; }
  details summary { cursor: pointer; }
  pre {
    font-size: 11px; white-space: pre-wrap; overflow-wrap: anywhere; margin: 4px 0 0; padding: 8px;
    background: var(--panel); border: 1px solid var(--separator); border-radius: 6px; max-height: 160px; overflow: auto;
  }
  .link { font-size: 12px; color: var(--accent-text); }
  .link:disabled { opacity: 0.45; cursor: default; }
  dialog {
    width: 400px; padding: 20px; border: 1px solid var(--separator); border-radius: 12px;
    background: var(--panel); color: var(--text); display: flex; flex-direction: column; gap: 10px; font-size: 13px;
    /* polish-library: lift the confirmation dialog off the window */
    box-shadow: var(--shadow-lift);
  }
  dialog:not([open]) { display: none; }
  dialog::backdrop { background: rgb(0 0 0 / 0.35); }
  dialog h2 { font-size: 15px; }
  .buttons { display: flex; justify-content: flex-end; gap: 14px; margin-top: 6px; }
  /* polish-library: rows tint on hover, text buttons underline, Remove warns, the error and dialog arrive. */
  .list > li { transition: background-color var(--dur-base) var(--ease-out); }
  .list > li:hover { background: color-mix(in srgb, var(--c) 5%, transparent); }
  .plain:not(.back):hover:not(:disabled) { text-decoration: underline; text-underline-offset: 2px; }
  .plain.muted { transition: color var(--dur-base) var(--ease-out), transform var(--dur-fast) var(--ease-out); }
  .plain.muted:hover:not(:disabled) { color: var(--hint); }
  .plain:disabled { opacity: 0.45; cursor: default; }
  .toggle { cursor: pointer; }
  details summary { transition: color var(--dur-base) var(--ease-out); }
  details summary:hover { color: var(--text); }
  details[open] pre { animation: rise var(--dur-base) var(--ease-out); }
  dialog[open] { animation: rise var(--dur-base) var(--ease-out); }
  /* polish-library: app.css's reduce-motion rule doesn't reach ::backdrop, so the fade asks for motion itself. */
  @media (prefers-reduced-motion: no-preference) { dialog[open]::backdrop { animation: backdrop-in var(--dur-base) var(--ease-out); } }
  @keyframes backdrop-in { from { opacity: 0; } }
</style>
