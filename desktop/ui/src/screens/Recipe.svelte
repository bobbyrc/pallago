<script lang="ts">
  import { onMount } from "svelte";
  import type { Backend, RecipePlan, RecipeRemoval, RecipeView, Shell } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
  import Spinner from "../lib/Spinner.svelte";
  import Tile from "../lib/Tile.svelte";

  // A PC game's set-up checklist: find its folder, set it up after the player confirms, play it, then remove the setup.
  let { backend, shell, id, onDone }: {
    backend: Backend; shell: Shell;
    id: string;
    onDone: () => void;   // back to the Library
  } = $props();

  let view = $state<RecipeView | null>(null);
  let seen = false;   // a snapshot event arrived, so the first recipeOpen() reply is older
  let error = $state("");
  /** The plan Pallago prepared for Set up; its confirmation is open while this is set. */
  let plan = $state<RecipePlan | null>(null);
  let confirmingRemove = $state(false);
  let removal = $state<RecipeRemoval | null>(null);
  let address = $state("");
  let slot = $state("");
  let password = $state("");
  let prefilled = false;   // the room's details were copied into the fields once, so typing isn't overwritten

  onMount(() => {
    const stop = backend.onEvent((e) => { if (e.kind === "recipe" && e.value.id === id) { seen = true; view = e.value; } });
    backend.recipeOpen(id).then((v) => { if (!seen) view = v; }, (e) => { error = message(e); });
    return stop;
  });

  $effect(() => {
    if (view && !prefilled && (view.address || view.slot)) {
      address = view.address;
      slot = view.slot;
      prefilled = true;
    }
  });

  const message = (e: unknown) => String(e instanceof Error ? e.message : e);
  const busy = $derived(view?.busy ?? null);
  const canPlay = $derived(address.trim() !== "" && slot.trim() !== "" && !(view?.running) && busy === null);

  async function chooseFolder() {
    if (!view) return;
    error = "";
    const picked = await shell.pickFolder(`Choose the ${view.game} folder`);
    if (!picked) return;
    try { view = await backend.recipeChooseFolder(id, picked); } catch (e) { error = message(e); }
  }

  async function prepare() {
    error = "";
    try { plan = await backend.recipePrepare(id); } catch (e) { error = message(e); }
  }

  async function install() {
    error = "";
    try { view = await backend.recipeInstall(id); } catch (e) { error = message(e); } finally { plan = null; }
  }

  async function play() {
    error = "";
    try { view = await backend.recipePlay(id, address, slot, password); } catch (e) { error = message(e); }
  }

  async function remove() {
    error = "";
    try { removal = await backend.recipeRemove(id); } catch (e) { error = message(e); } finally { confirmingRemove = false; }
  }
</script>

{#snippet mark(done: boolean)}
  <span class="mark {done ? 'done' : 'waiting'}" role="img" aria-label={done ? "Done" : "Not done"}>
    {#if done}<Icon name="check" size={11} />{/if}
  </span>
{/snippet}

<div class="scroll">
  <section class="recipe card">
    <button class="plain back" onclick={onDone}><Icon name="chevronLeft" size={12} /> Library</button>
    {#if view}
      <div class="header">
        <Tile size={40} />
        <div>
          <h1 class="rounded">{view.game}</h1>
          <p class="subtitle">Set up once, then Play. Pallago records every file it changes, and Remove setup puts the game folder back.</p>
        </div>
      </div>

      {#if view.status.kind === "mismatch"}
        <p class="note hint" role="alert">{view.status.message}</p>
      {:else if view.status.kind === "unsupported"}
        <p class="note muted">Pallago can't set this game up on this computer yet.</p>
      {:else}
        <div class="stack">
          <h2 class="label caps">SET UP</h2>
          <ul class="list">
            {#each view.rows as row (row.kind)}
              <li class="row-item">
                {@render mark(row.done)}
                <div class="text">
                  <div class="title">{row.title}</div>
                  <div class="detail">{row.detail}</div>
                </div>
                {#if row.kind === "folder"}
                  <button class="plain" onclick={chooseFolder} disabled={busy !== null}>
                    {row.done ? "Choose another…" : "Choose folder…"}
                  </button>
                {/if}
              </li>
            {/each}
          </ul>
        </div>

        {#if busy}
          <p class="status" aria-live="polite"><Spinner label={busy} /> {busy}</p>
        {/if}
        {#if view.error ?? error}
          <p class="note hint" role="alert">{view.error ?? error}</p>
        {/if}

        {#if (view.status.kind === "found" || view.status.kind === "setUpAgain") && !plan && busy === null}
          <button class="accent-button" onclick={prepare}>Set up…</button>
        {/if}

        {#if plan}
          <section class="panel">
            <h2 class="rounded">Set up {view.game}?</h2>
            <p class="muted path" title={plan.folder}>In {plan.folder}</p>
            {#each plan.runs as run}
              <div class="block">
                <h3 class="label caps">PROGRAM THAT WILL RUN</h3>
                <p><code>{run.program}</code> from {run.release}</p>
                <code class="args">{run.args.join(" ")}</code>
                <p class="note muted">It will change the game folder. Pallago records the folder first and checks it afterwards; Remove setup runs it again to undo.</p>
              </div>
            {/each}
            <div class="block">
              <h3 class="label caps">FILES PALLAGO WILL ADD ({plan.add.length})</h3>
              <!-- Scrolls when long, so keyboard users can reach it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<ul class="files" tabindex="0" aria-label="Files Pallago will add">
                {#each plan.add as path}<li>{path}</li>{/each}
              </ul>
            </div>
            {#if plan.replace.length}
              <div class="block">
                <h3 class="label caps">FILES PALLAGO WILL REPLACE ({plan.replace.length})</h3>
                <!-- Scrolls when long, so keyboard users can reach it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<ul class="files" tabindex="0" aria-label="Files Pallago will replace">
                  {#each plan.replace as path}<li>{path}</li>{/each}
                </ul>
                <p class="note muted">Pallago keeps a copy of each and puts it back on Remove setup.</p>
              </div>
            {/if}
            {#each plan.notes as note}<p class="note">{note}</p>{/each}
            <div class="actions">
              <button class="plain" onclick={() => (plan = null)}>Cancel</button>
              <button class="accent-button" onclick={install}>Set up</button>
            </div>
          </section>
        {/if}

        {#if view.status.kind === "ready"}
          <div class="stack">
            <h2 class="label caps">ROOM</h2>
            <div class="block">
              <label class="small muted" for="recipe-address">Address</label>
              <div class="entry">
                <input id="recipe-address" class="field" bind:value={address} autocomplete="off" spellcheck="false" />
                {#if view.manual}<button class="plain" onclick={() => shell.copyText(address)} aria-label="Copy address">Copy</button>{/if}
              </div>
            </div>
            <div class="block">
              <label class="small muted" for="recipe-slot">Slot name</label>
              <div class="entry">
                <input id="recipe-slot" class="field" bind:value={slot} autocomplete="off" spellcheck="false" />
                {#if view.manual}<button class="plain" onclick={() => shell.copyText(slot)} aria-label="Copy slot name">Copy</button>{/if}
              </div>
            </div>
            <div class="block">
              <label class="small muted" for="recipe-password">Password</label>
              <div class="entry">
                <input id="recipe-password" class="field" type="password" bind:value={password} autocomplete="off" />
                {#if view.manual}<button class="plain" onclick={() => shell.copyText(password)} aria-label="Copy password">Copy</button>{/if}
              </div>
            </div>
            {#if view.manual}<p class="note muted">{view.note}</p>{/if}
          </div>
          <div class="actions">
            {#if view.running}<p class="note muted">{view.game} is running. Pallago's tracker follows your slot.</p>{/if}
            <button class="accent-button" onclick={play} disabled={!canPlay}>Play</button>
          </div>
        {/if}

        {#if (view.setUp || removal) && busy === null}
          {#if removal}
            <section class="panel">
              <h2 class="rounded">Setup removed</h2>
              <p>Deleted {removal.removed.length} files · put back {removal.restored.length}</p>
              {#if removal.left.length}
                <h3 class="label caps">STILL DIFFERENT FROM BEFORE SETUP</h3>
                <!-- Scrolls when long, so keyboard users can reach it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<ul class="files" tabindex="0" aria-label="Still different from before setup">
                  {#each removal.left as left}<li>{left.path} — {left.why}</li>{/each}
                </ul>
                <p class="note muted">Pallago left these alone. Delete them yourself if you don't want them.</p>
              {/if}
              {#if removal.problem}<p class="note hint" role="alert">{removal.problem}</p>{/if}
              <div class="actions"><button class="plain" onclick={() => (removal = null)}>Done</button></div>
            </section>
          {:else if confirmingRemove}
            <section class="panel">
              <h2 class="rounded">Remove setup?</h2>
              <p class="note">Pallago deletes the files it added, puts back the ones it replaced, runs the mod loader's uninstaller, then checks the game folder against how it was before setup.</p>
              <div class="actions">
                <button class="plain" onclick={() => (confirmingRemove = false)}>Cancel</button>
                <button class="accent-button" onclick={remove}>Remove setup</button>
              </div>
            </section>
          {:else}
            <button class="plain muted" onclick={() => (confirmingRemove = true)}>Remove setup…</button>
          {/if}
        {/if}
      {/if}
    {:else if error}
      <p class="note hint" role="alert">{error}</p>
    {/if}
  </section>
</div>

<style>
  .scroll { flex: 1; padding: 24px 0; display: flex; justify-content: center; align-items: flex-start; }
  .recipe { width: 560px; padding: 24px; display: flex; flex-direction: column; gap: 18px; }
  .recipe > .back { align-self: flex-start; }
  .header { display: flex; align-items: center; gap: 12px; }
  h1 { font-size: 17px; }
  .subtitle { font-size: 12px; color: var(--muted); margin-top: 2px; }
  .caps { letter-spacing: 0.6px; }
  .stack, .block, .panel { display: flex; flex-direction: column; gap: 8px; }
  .panel { padding: 16px; border: 1px solid var(--separator); border-radius: 12px; background: var(--window); }
  .note { font-size: 12px; }
  .status { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted); }
  .path, .detail { font-size: 11px; color: var(--muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .path { font-size: 12px; }
  .actions { display: flex; align-items: center; justify-content: flex-end; gap: 12px; }
  .entry { display: flex; align-items: center; gap: 8px; }
  .entry .field { flex: 1; min-width: 0; }
  ul.list, ul.files {
    list-style: none; margin: 0; padding: 0;
    background: var(--window); border: 1px solid var(--separator); border-radius: 8px;
  }
  ul.files { max-height: 140px; overflow: auto; font-size: 11px; padding: 6px 12px; }
  .list > li { padding: 8px 12px; }
  .list > li + li { border-top: 1px solid var(--separator); }
  .row-item { display: flex; align-items: center; gap: 10px; }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .title { font-size: 13px; font-weight: 600; }
  .mark {
    width: 16px; height: 16px; border-radius: 50%; flex: none; display: grid; place-items: center;
  }
  .mark.done { background: var(--accent); color: var(--on-accent); }
  .mark.waiting { border: 1.5px solid var(--muted); }
  code { font-family: ui-monospace, Menlo, monospace; font-size: 11px; }
  .args { display: block; overflow-wrap: anywhere; white-space: normal; color: var(--muted); }
</style>
