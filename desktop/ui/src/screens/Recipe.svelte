<script lang="ts">
  import { onMount } from "svelte";
  // polish-library: the panels and the busy line fade and rise in.
  import { fly } from "svelte/transition";
  // polish-library: a settling curve for Svelte transitions, as Celebration uses svelte/easing.
  import { cubicOut } from "svelte/easing";
  // polish-library: the timing token, switched off under reduce motion.
  import { BASE, ms } from "../lib/motion";
  import type { Backend, RecipePlan, RecipeProgress, RecipeRemoval, RecipeView, Shell } from "../lib/api";
  // runfix-setup: a measured stage's bar.
  import ProgressBar from "../lib/ProgressBar.svelte";
  import Icon from "../lib/Icon.svelte";
  import Spinner from "../lib/Spinner.svelte";
  import Tile from "../lib/Tile.svelte";

  // A PC game's set-up checklist: find its folder, set it up after the player confirms, play it, then remove the setup.
  let { backend, shell, id, onDone, onSolo }: {
    backend: Backend; shell: Shell;
    id: string;
    onDone: () => void;   // back to the Library
    onSolo: () => void;   // runfix-setup: Play by myself, which starts a game of it
  } = $props();

  let view = $state<RecipeView | null>(null);
  let seen = false;   // a snapshot event arrived, so the first recipeOpen() reply is older
  let error = $state("");
  /** The plan Pallago prepared for Set up; its confirmation is open while this is set. */
  let plan = $state<RecipePlan | null>(null);
  let confirmingRemove = $state(false);
  let removal = $state<RecipeRemoval | null>(null);
  /** The result panel's heading: Remove setup's, or deleting what it left over. */
  let removalTitle = $state("Setup removed");
  /** The confirmation for deleting what Remove left over is open. */
  let confirmingDelete = $state(false);
  let address = $state("");
  let slot = $state("");
  let password = $state("");
  let prefilled = false;   // the room's details were copied into the fields once, so typing isn't overwritten
  // runfix-setup: the stage running now; the core sends it far more often than the whole view.
  let stage = $state<RecipeProgress | null>(null);

  onMount(() => {
    const stop = backend.onEvent((e) => {
      if (e.kind === "recipe" && e.value.id === id) { seen = true; view = e.value; stage = e.value.progress; }
      // runfix-setup:
      if (e.kind === "recipeProgress" && e.value.id === id) stage = e.value.progress;
    });
    backend.recipeOpen(id).then((v) => { if (!seen) view = v; }, (e) => { error = message(e); });
    return stop;
  });

  $effect(() => {
    if (view && !prefilled && (view.address || view.slot)) {
      address = view.address;
      slot = view.slot;
      password = view.password;
      prefilled = true;
    }
  });

  const message = (e: unknown) => String(e instanceof Error ? e.message : e);
  const busy = $derived(view?.busy ?? null);
  // runfix-setup: a stage shows only while busy; `total` 0 is a stage that can't be measured.
  const progress = $derived(busy === null ? null : stage);
  const percent = $derived(progress && progress.total > 0 ? Math.min(100, Math.floor((100 * progress.done) / progress.total)) : null);
  const canPlay = $derived(address.trim() !== "" && slot.trim() !== "" && !(view?.running) && busy === null);
  /** Why Play is off; the running game already says so in its own line. */
  const playWhyNot = $derived(
    view?.running ? "" :
    busy !== null ? "Play is off while pallago is busy with this game." :
    address.trim() === "" || slot.trim() === "" ? "Enter the address and your name first." : "",
  );
  const leftovers = $derived(view?.leftovers ?? []);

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
    removalTitle = "Setup removed";
    try { removal = await backend.recipeRemove(id); } catch (e) { error = message(e); } finally { confirmingRemove = false; }
  }

  async function deleteLeftovers() {
    error = "";
    try {
      const result = await backend.recipeDeleteLeftovers(id);
      removalTitle = "Leftovers deleted";
      removal = result;
    } catch (e) { error = message(e); } finally { confirmingDelete = false; }
  }

  async function keepLeftovers() {
    error = "";
    try { view = await backend.recipeKeepLeftovers(id); removal = null; } catch (e) { error = message(e); }
  }
</script>

{#snippet mark(done: boolean)}
  <span class="mark {done ? 'done' : 'waiting'}" role="img" aria-label={done ? "Done" : "Not done"}>
    {#if done}<Icon name="check" size={11} />{/if}
  </span>
{/snippet}

<div class="scroll">
  <section class="recipe card pair-library">
    <button class="plain back" onclick={onDone}><Icon name="chevronLeft" size={12} /> Library</button>
    {#if view}
      <div class="header">
        <Tile size={40}><Icon name="play" size={20} /></Tile>
        <div>
          <h1 class="rounded">{view.game}</h1>
          <p class="subtitle">pallago records every file it changes, and Remove setup puts the game folder back.</p>
        </div>
      </div>

      {#if view.status.kind === "mismatch"}
        <p class="note hint" role="alert">{view.status.message}</p>
      {:else if view.status.kind === "unsupported"}
        <p class="note muted">pallago can't set this game up on this computer yet.</p>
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
          <!-- runfix-setup: the stage and its bar: measured where the core can count, else an honest unmeasured bar. -->
          <div class="progress" in:fly={{ y: 6, duration: ms(BASE), easing: cubicOut }}>
            <p class="status" aria-live="polite">
              {#if percent === null}<Spinner label={progress?.stage ?? busy} />{/if}
              {progress?.stage ?? busy}{#if percent !== null}<span aria-hidden="true">· {percent}%</span>{/if}
            </p>
            {#if progress}
              <div class="bar-row" role="progressbar" aria-label={progress.stage}
                aria-valuemin={percent === null ? undefined : 0} aria-valuemax={percent === null ? undefined : 100} aria-valuenow={percent ?? undefined}>
                {#if percent !== null}
                  <ProgressBar done={progress.done} total={progress.total} />
                {:else}
                  <div class="unmeasured" aria-hidden="true"><span class="sweep"></span></div>
                {/if}
              </div>
            {/if}
          </div>
        {/if}
        {#if view.error ?? error}
          <p class="note hint" role="alert">{view.error ?? error}</p>
        {/if}

        <!-- Setting up again would take what Remove left over for the player's own: decide on it first. -->
        {#if (view.status.kind === "found" || view.status.kind === "setUpAgain") && !plan && busy === null && leftovers.length === 0}
          <button class="accent-button" onclick={prepare}>Set up…</button>
        {/if}

        <!-- runfix-setup: the confirmation closes once its answer is running, so only the progress shows. -->
        {#if plan && busy === null}
          <section class="panel" in:fly={{ y: 6, duration: ms(BASE), easing: cubicOut }}>
            <h2 class="rounded">Set up {view.game}?</h2>
            <p class="muted path" title={plan.folder}>In {plan.folder}</p>
            {#each plan.runs as run}
              <div class="block">
                <h3 class="label caps">PROGRAM THAT WILL RUN</h3>
                <p><code>{run.program}</code> from {run.release}</p>
                <code class="args">{run.args.join(" ")}</code>
                <p class="note muted">It will change the game folder. pallago records the folder first and checks it afterwards; Remove setup runs it again to undo.</p>
              </div>
            {/each}
            <div class="block">
              <h3 class="label caps">FILES PALLAGO WILL ADD ({plan.add.length})</h3>
              <!-- Scrolls when long, so keyboard users can reach it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<ul class="files" tabindex="0" aria-label="Files pallago will add">
                {#each plan.add as path}<li>{path}</li>{/each}
              </ul>
            </div>
            {#if plan.replace.length}
              <div class="block">
                <h3 class="label caps">FILES PALLAGO WILL REPLACE ({plan.replace.length})</h3>
                <!-- Scrolls when long, so keyboard users can reach it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<ul class="files" tabindex="0" aria-label="Files pallago will replace">
                  {#each plan.replace as path}<li>{path}</li>{/each}
                </ul>
                <p class="note muted">pallago keeps a copy of each and puts it back on Remove setup.</p>
              </div>
            {/if}
            {#each plan.notes as note}<p class="note">{note}</p>{/each}
            <div class="actions">
              <button class="plain" onclick={() => (plan = null)}>Cancel</button>
              <button class="accent-button" onclick={install}>Set up</button>
            </div>
          </section>
        {/if}

        <!-- runfix-setup: Play is only for a game pallago is in; otherwise the way to play is to start one. -->
        {#if !view.joined}
          <div class="actions solo">
            <p class="note muted">To play, start a game. pallago sets it up first if it needs to.</p>
            <button class="plain link" onclick={onSolo}>Play by myself</button>
          </div>
        {/if}

        {#if view.status.kind === "ready" && view.joined}
          <div class="stack">
            <h2 class="label caps">YOUR GAME</h2>
            <div class="block">
              <label class="small muted" for="recipe-address">Address</label>
              <div class="entry">
                <input id="recipe-address" class="field" bind:value={address} autocomplete="off" spellcheck="false" />
                {#if view.manual}<button class="plain" onclick={() => shell.copyText(address)} aria-label="Copy address">Copy</button>{/if}
              </div>
            </div>
            <div class="block">
              <label class="small muted" for="recipe-slot">Your name</label>
              <div class="entry">
                <input id="recipe-slot" class="field" bind:value={slot} autocomplete="off" spellcheck="false" />
                {#if view.manual}<button class="plain" onclick={() => shell.copyText(slot)} aria-label="Copy your name">Copy</button>{/if}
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
            {#if view.running}<p class="note muted">{view.game} is running. pallago's tracker follows your progress.</p>{/if}
            {#if playWhyNot}<p class="note muted" id="recipe-play-why">{playWhyNot}</p>{/if}
            <button class="accent-button" onclick={play} disabled={!canPlay}
              aria-describedby={playWhyNot ? "recipe-play-why" : undefined}>Play</button>
          </div>
        {/if}

        {#snippet leftoverActions()}
          <div class="actions">
            <button class="plain" onclick={keepLeftovers}>Keep them</button>
            <button class="accent-button" onclick={() => (confirmingDelete = true)}>Delete these too…</button>
          </div>
        {/snippet}

        {#if (view.setUp || removal || leftovers.length) && busy === null}
          {#if confirmingDelete}
            <section class="panel" in:fly={{ y: 6, duration: ms(BASE), easing: cubicOut }}>
              <h2 class="rounded">Delete these too?</h2>
              <p class="note">pallago deletes these from the game folder. None of them was there before setup; pallago won't touch anything that was, or anything that changed since you removed setup.</p>
              <!-- Scrolls when long, so keyboard users can reach it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<ul class="files" tabindex="0" aria-label="Files and folders to delete">
                {#each leftovers as path}<li>{path}</li>{/each}
              </ul>
              <div class="actions">
                <button class="plain" onclick={() => (confirmingDelete = false)}>Cancel</button>
                <button class="accent-button" onclick={deleteLeftovers}>Delete</button>
              </div>
            </section>
          {:else if removal}
            <section class="panel" in:fly={{ y: 6, duration: ms(BASE), easing: cubicOut }}>
              <h2 class="rounded">{removalTitle}</h2>
              <p>Deleted {removal.removed.length} files{#if removal.restored.length}{` · put back ${removal.restored.length}`}{/if}</p>
              {#if removal.matches}<p class="note">The game folder matches how it was before setup.</p>{/if}
              {#if removal.left.length && leftovers.length}
                <h3 class="label caps">STILL DIFFERENT FROM BEFORE SETUP</h3>
                <!-- Scrolls when long, so keyboard users can reach it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<ul class="files" tabindex="0" aria-label="Still different from before setup">
                  {#each removal.left as left}<li>{left.path} — {left.why}</li>{/each}
                </ul>
                <p class="note muted">pallago left these alone. It can delete the ones that weren't there before setup.</p>
              {:else if removal.left.length}
                <h3 class="label caps">STILL DIFFERENT FROM BEFORE SETUP</h3>
                <!-- Scrolls when long, so keyboard users can reach it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<ul class="files" tabindex="0" aria-label="Still different from before setup">
                  {#each removal.left as left}<li>{left.path} — {left.why}</li>{/each}
                </ul>
                <p class="note muted">pallago left these alone. Delete them yourself if you don't want them.</p>
              {/if}
              {#if removal.problem}<p class="note hint" role="alert">{removal.problem}</p>{/if}
              {#if leftovers.length}
                {@render leftoverActions()}
              {:else}
                <div class="actions"><button class="plain" onclick={() => (removal = null)}>Done</button></div>
              {/if}
            </section>
          {:else if leftovers.length}
            <section class="panel" in:fly={{ y: 6, duration: ms(BASE), easing: cubicOut }}>
              <h2 class="rounded">Left over from setup</h2>
              <p class="note">When you last removed setup, these were in the game folder but weren't there before setup.</p>
              <!-- Scrolls when long, so keyboard users can reach it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<ul class="files" tabindex="0" aria-label="Left over from setup">
                {#each leftovers as path}<li>{path}</li>{/each}
              </ul>
              {@render leftoverActions()}
            </section>
          {:else if confirmingRemove}
            <section class="panel" in:fly={{ y: 6, duration: ms(BASE), easing: cubicOut }}>
              <h2 class="rounded">Remove setup?</h2>
              <p class="note">pallago deletes the files it added, puts back the ones it replaced, runs the mod loader's uninstaller, then checks the game folder against how it was before setup.</p>
              <!-- runfix-setup: what goes without a second question, said before it goes. -->
              {#if view.owns.length}
                <p class="note">It also deletes what the mod loader and the game added since setup in these folders:</p>
                <ul class="files" aria-label="Folders whose new files go too">
                  {#each view.owns as folder}<li>{folder}</li>{/each}
                </ul>
                {#if view.ownsNote}<p class="note">{view.ownsNote}</p>{/if}
                <p class="note muted">If anything else new is in the game folder, pallago asks before deleting it.</p>
              {/if}
              <div class="actions">
                <button class="plain" onclick={() => (confirmingRemove = false)}>Cancel</button>
                <button class="accent-button" onclick={remove}>Remove setup</button>
              </div>
            </section>
          {:else if view.setUp}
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
  /* polish-library: the confirmation panels carry the screen's colour on their border and rest on the depth token. */
  .panel { padding: 16px; border: 1px solid color-mix(in srgb, var(--c) 30%, var(--separator)); border-radius: 12px; background: var(--window); box-shadow: var(--shadow-rest); }
  .note { font-size: 12px; }
  .status { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted); }
  /* runfix-setup: the stage line over its bar; the unmeasured bar is ProgressBar's track with a sweep that, like the
     spinner, only says work is happening. Reduce motion hides the sweep: the spinner beside the stage still says so. */
  .progress { display: flex; flex-direction: column; gap: 6px; }
  .bar-row { display: flex; }
  .unmeasured { flex: 1; height: 10px; border-radius: 5px; background: var(--track); overflow: hidden; }
  .sweep {
    display: block; width: 30%; height: 100%; border-radius: 5px;
    background: linear-gradient(90deg, var(--green), var(--cyan));
    animation: sweep calc(var(--dur-slow) * 4) var(--ease-out) infinite;
  }
  @keyframes sweep { from { transform: translateX(-100%); } to { transform: translateX(340%); } }
  @media (prefers-reduced-motion: reduce) { .sweep { display: none; } }
  .solo { justify-content: space-between; }
  .link { flex: none; white-space: nowrap; font-weight: 600; color: var(--accent-text); }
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
  /* polish-library: long paths wrap, with a hanging indent so each entry stays distinct, instead of hiding past the edge. */
  ul.files li { overflow-wrap: anywhere; padding-left: 1.5em; text-indent: -1.5em; }
  /* polish-library: clips the rows' hover tint to the list's rounded corners. */
  ul.list { overflow: hidden; }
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
  /* polish-library: the checklist mark eases to done; rows tint on hover; text buttons underline; Remove warns. */
  .mark { transition: background-color var(--dur-base) var(--ease-out), border-color var(--dur-base) var(--ease-out); }
  .list > li { transition: background-color var(--dur-base) var(--ease-out); }
  .list > li:hover { background: color-mix(in srgb, var(--c) 5%, transparent); }
  .plain:not(.back):hover:not(:disabled) { text-decoration: underline; text-underline-offset: 2px; }
  .plain.muted { transition: color var(--dur-base) var(--ease-out), transform var(--dur-fast) var(--ease-out); }
  .plain.muted:hover:not(:disabled) { color: var(--hint); }
  .plain:disabled { opacity: 0.45; cursor: default; }
</style>
