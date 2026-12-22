<script lang="ts">
  // runs: the games the player started, each as a row with its action; a row's details open in a drawer.
  import { onMount, tick } from "svelte";
  import type { Backend, SavedGame, Shell } from "../lib/api";
  import { artLoader } from "../lib/art";
  import CoverArt from "../lib/CoverArt.svelte";
  import GameDrawer from "../lib/GameDrawer.svelte";
  import HomeShell from "../lib/HomeShell.svelte";
  import Pill from "../lib/Pill.svelte";
  import ProgressBar from "../lib/ProgressBar.svelte";
  import RunDetails from "../lib/RunDetails.svelte";
  import Segmented from "../lib/Segmented.svelte";
  import Spinner from "../lib/Spinner.svelte";
  import type { HomePage } from "../lib/routing";
  import { type Live, actionOf, metaOf, pillOf, withLive } from "../lib/runs";

  // runs is null until the first list arrives; App keeps the last good list, so a return to this page shows it at once.
  // failed and onRefresh come from App, which does the reading.
  let { backend, shell, runs = $bindable(null), failed, onRefresh, live, onTracker, onDisconnect, onOpen, onPage, onInvited, onPatch, onWorld, onHostFile }: {
    backend: Backend; shell: Shell;
    runs: SavedGame[] | null;
    failed: boolean;
    onRefresh: () => Promise<void> | void;
    live: Live | null;                  // the live connection: its row shows Open tracker
    onTracker: () => void; onDisconnect: () => void;
    onOpen: (id: string) => void;       // the row's action: App decides Inviting or Starting
    onPage: (page: HomePage) => void; onInvited: () => void; onPatch: (path: string) => void;
    onWorld: (path: string) => void; onHostFile: (path: string) => void;
  } = $props();

  const load = artLoader((game) => backend.libraryArt(game));

  onMount(() => {
    void onRefresh();
    return backend.onEvent((e) => { if (e.kind === "start") void onRefresh(); });
  });

  const all = $derived(runs ? withLive(runs, live) : null);
  const activeRuns = $derived(all?.filter((g) => !g.finished) ?? []);
  const finishedRuns = $derived(all?.filter((g) => g.finished) ?? []);
  let tab = $state<"active" | "finished">("active");
  // Nothing finished means no tabs: the active list shows whatever tab was picked before.
  const shown = $derived(tab === "finished" && finishedRuns.length > 0 ? finishedRuns : activeRuns);
  // The header button stands in for the live row only when that row is not on screen.
  const headerLive = $derived(live && !(live.run && shown.some((g) => g.id === live.run?.id)) ? live : null);

  // The drawer shows one run, looked up again by id so it stays fresh; closing puts focus back on its row.
  let openedId = $state<string | null>(null);
  const opened = $derived(all?.find((g) => g.id === openedId) ?? null);
  let pageEl = $state<HTMLElement>();
  const openerOf = (id: string) => pageEl?.querySelector<HTMLElement>(`[data-run="${id}"] .open`) ?? null;
  function close() {
    const id = openedId;
    openedId = null;
    void tick().then(() => { if (id) openerOf(id)?.focus(); });
  }
  $effect(() => { if (openedId !== null && !opened) close(); });

  // A deleted run leaves the list at once and reads again. Focus moves only when its drawer is still the one open.
  function deleted(g: SavedGame) {
    const list = shown;
    const i = list.findIndex((x) => x.id === g.id);
    const next = list[i + 1] ?? list[i - 1];
    runs = runs?.filter((x) => x.id !== g.id) ?? null;
    void onRefresh();
    if (openedId !== g.id) return;
    openedId = null;
    void tick().then(() => (next ? openerOf(next.id) : pageEl?.querySelector<HTMLElement>(".fresh"))?.focus());
  }
  // A rename also reads again, so an older read still in flight cannot bring back the old title.
  const renamed = (r: SavedGame) => { runs = runs?.map((x) => (x.id === r.id ? r : x)) ?? null; lateError = ""; void onRefresh(); };
  // A rename or delete that fails after its drawer closed has no field to show it, so the page does.
  let lateError = $state("");
  const lateFailed = (id: string, message: string) => { if (openedId !== id) lateError = message; };
  function openRun(id: string) { openedId = id; lateError = ""; }
</script>

<HomeShell page="runs" label="Your runs" {backend} {shell} {onPage} {onInvited} {onPatch} {onWorld} {onHostFile} live={headerLive} {onTracker}>
  {#snippet children(notes)}
    <div class="body">
      <div class="page" bind:this={pageEl}>
        {@render notes()}
        {#if lateError}<p class="hint small" role="alert">{lateError}</p>{/if}
        {#if runs === null && !failed}
          <p class="muted" aria-live="polite"><Spinner label="Loading" /> Getting your runs…</p>
        {:else}
          {#if failed}
            <div class="banner">
              <p class="hint" role="alert">{runs === null ? "pallago couldn't read your runs." : "pallago couldn't refresh your runs, so this list may be out of date."}</p>
              <button class="second retry" onclick={() => onRefresh()}>Try again</button>
            </div>
          {/if}
          {#if runs && runs.length === 0}
            <div class="empty">
              <h2 class="rounded">No runs yet</h2>
              <p class="muted">A run is one shuffled playthrough of a game, by yourself or with friends. Every run you start is kept here.</p>
              <button class="accent-button fresh" onclick={() => onPage("games")}>Pick a game</button>
            </div>
          {:else if runs}
            <div class="tabs-row">
              {#if finishedRuns.length > 0}
                <Segmented name="Show" options={["active", "finished"] as ("active" | "finished")[]}
                  label={(v) => (v === "active" ? `Active ${activeRuns.length}` : `Finished ${finishedRuns.length}`)}
                  selected={tab} onSelect={(v) => (tab = v)} />
              {/if}
              <button class="second fresh new" onclick={() => onPage("games")}>New run</button>
            </div>
            {#if shown.length === 0}
              <p class="muted">Every run here is finished.</p>
            {:else}
              <ul class="runs" role="list">
                {#each shown as g (g.id)}
                  {@const playing = live?.run?.id === g.id}
                  {@const action = actionOf(g, playing)}
                  {@const pill = pillOf(g, live)}
                  <li class="run" class:is-live={playing} data-run={g.id}>
                    <button class="open" aria-label="Details for {g.title}" aria-describedby="run-meta-{g.id}" onclick={() => openRun(g.id)}></button>
                    <span class="mini"><CoverArt name={g.game} platform="other" {load} /></span>
                    <span class="text">
                      <span class="title-line">
                        <b class="title">{g.title}</b>
                        {#if pill}<Pill text={pill.text} icon={pill.icon} style={pill.style} dot={pill.dot} />{/if}
                      </span>
                      <span class="meta" id="run-meta-{g.id}">{metaOf(g, Date.now(), playing)}</span>
                      {#if g.total > 0}
                        <span class="progress">
                          <span class="bar"><ProgressBar done={g.done} total={g.total} /></span>
                          <span class="count">{g.done} of {g.total}</span>
                        </span>
                      {/if}
                    </span>
                    {#if playing && !g.starting}
                      <button class="accent-button act" aria-label={action.name} onclick={onTracker}>{action.text}</button>
                    {:else}
                      <button class="second act" aria-label={action.name} onclick={() => onOpen(g.id)}>{action.text}</button>
                    {/if}
                  </li>
                {/each}
              </ul>
            {/if}
          {/if}
        {/if}
      </div>
    </div>
    {#if opened}
      {@const run = opened}
      <GameDrawer label={run.title} onclose={close}>
        <!-- Keyed by run: a drawer switched to another run must not keep the old run's pending rename, delete or callbacks. -->
        {#key run.id}
          <RunDetails {backend} {shell} {run} {load} live={live?.run?.id === run.id ? live : null} onopen={() => onOpen(run.id)} onrenamed={renamed}
              onrenamefailed={lateFailed} ondeleted={deleted} ontracker={onTracker} ondisconnect={onDisconnect}
              ondeletefailed={lateFailed} />
        {/key}
      </GameDrawer>
    {/if}
  {/snippet}
</HomeShell>

<style>
  .body { flex: 1; min-height: 0; display: flex; flex-direction: column; }
  .page {
    flex: 1; min-height: 0; overflow-y: auto; box-sizing: border-box;
    padding: 14px 20px 24px; display: flex; flex-direction: column; gap: 14px;
  }
  .banner {
    --c: var(--hint);
    display: flex; align-items: center; gap: 10px; padding: 10px 12px; border-radius: 8px; font-size: 12px;
    background: color-mix(in srgb, var(--c) 8%, var(--window)); border: 1px solid var(--separator);
  }
  .banner p { margin: 0; flex: 1; min-width: 0; }
  /* Contrast: the quiet button, not the accent link colour, which fails in light mode. */
  .retry { flex: none; padding: 5px 14px; font-size: 12px; }
  .small { font-size: 12px; }
  .empty { margin: auto; display: flex; flex-direction: column; align-items: center; gap: 8px; text-align: center; max-width: 380px; }
  .empty h2 { font-size: 17px; }
  .tabs-row { display: flex; align-items: center; gap: 10px; }
  .new { margin-left: auto; padding: 5px 16px; font-size: 13px; }
  .runs { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 10px; }
  .run {
    position: relative; display: flex; align-items: center; gap: 12px; box-sizing: border-box;
    padding: 10px 14px 10px 10px; background: var(--panel); border: 1px solid var(--separator); border-radius: 12px;
    box-shadow: var(--shadow-rest); transition: border-color var(--dur-base) var(--ease-out);
  }
  .run:hover, .run.is-live { border-color: var(--accent); }
  /* Covers the row so a click anywhere opens its details; the action button sits above it. */
  .open { position: absolute; inset: 0; border: 0; border-radius: 12px; padding: 0; background: none; cursor: pointer; }
  .text { display: flex; flex-direction: column; gap: 4px; flex: 1; min-width: 0; }
  .title-line { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .title { font-size: 14px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; min-width: 0; }
  .meta { font-size: 12px; color: var(--muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; min-width: 0; }
  /* The row's button covers the bar, so the bar's fill must not take the click. */
  .progress { display: flex; align-items: center; gap: 10px; min-width: 0; pointer-events: none; }
  .bar { flex: 1; max-width: 340px; min-width: 0; display: flex; }
  .count { font-size: 12px; color: var(--muted); white-space: nowrap; font-variant-numeric: tabular-nums; }
  .act { position: relative; flex: none; min-width: 118px; padding: 6px 16px; }
  .mini { width: 42px; flex: none; }
  .mini :global(.short), .mini :global(.title), .mini :global(.missing), .mini :global(svg) { display: none; }
</style>
