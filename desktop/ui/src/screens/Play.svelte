<script lang="ts">
  import { onMount, untrack } from "svelte";
  import type { Backend, ChecklistItem, PlayView, Shell, StepState } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
  import Spinner from "../lib/Spinner.svelte";
  import Tile from "../lib/Tile.svelte";
  import { fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { ms, shake, SLOW } from "../lib/motion";

  // From a patch file to playing: a checklist of only what this game needs, then the launch steps.
  let { backend, shell, path, onDone }: { backend: Backend; shell: Shell; path: string; onDone: () => void } = $props();

  const STEP_TITLES = ["Game patched", "RetroArch opened", "Game linked", "Joining the room"];
  let view = $state<PlayView | null>(null);
  let loadError = $state("");
  let launching = $state(false);
  let installing = $state(false);
  let coreError = $state("");
  let checkingRom = $state(false);
  let romError = $state("");
  let roomAddress = $state("");
  let password = $state("");

  onMount(() => {
    const stop = backend.onEvent((e) => {
      if (e.kind !== "play") return;
      view = e.value;
      if (e.value.retroarchClosed) launching = false;
    });
    // Coming back to the window may mean the player just installed RetroArch or the core.
    const stopFocus = shell.onWindowFocus(() => backend.playRefresh());
    backend.playOpen(path).then((v) => { view ??= v; }, (e: Error) => (loadError = e.message));
    return () => { stop(); stopFocus(); };
  });

  const showSteps = $derived(launching || (view?.running ?? false));
  const steps = $derived(view?.steps.length ? view.steps : STEP_TITLES.map((title) => ({ title, state: { kind: "waiting" } as StepState })));
  const failed = $derived(steps.some((s) => s.state.kind === "failed"));
  const anyRunning = $derived(steps.some((s) => s.state.kind === "running"));
  const address = $derived(view?.patch.server || roomAddress.trim());
  // finished-rom: the website that makes this game's ROM, for the ROM row's Open button.
  const site = $derived(view?.site ?? null);

  function stepDetail(index: number, state: StepState) {
    if (state.kind === "failed") return state.message;
    const done = state.kind === "done";
    switch (index) {
      case 0: return done ? "Saved in pallago's own folder; your ROM is untouched" : "Applying your patch to a copy of your ROM";
      case 1: return done ? `${view?.patch.game} is running` : "Opening the game in RetroArch";
      case 2: return done ? "pallago can see your game" : "Waiting for the game to start in RetroArch";
      default: return `Connecting to ${address}`;
    }
  }

  const markLabel = (s: StepState) =>
    s.kind === "done" ? "Done" : s.kind === "running" ? "In progress" : s.kind === "failed" ? "Failed" : "Not done yet";

  // A done row has moved past any earlier error, e.g. a core installed by hand after a failed install.
  const errorFor = (item: ChecklistItem) =>
    item.done ? "" : item.row === "core" ? coreError : item.row === "rom" ? romError : "";
  const rowDetail = (item: ChecklistItem) => errorFor(item) || item.detail;
  const isProblem = (item: ChecklistItem) => !!errorFor(item);

  async function chooseRetroArch() {
    const picked = await shell.pickFiles("Choose RetroArch", [], false);
    if (picked?.[0]) await backend.playChooseRetroarch(picked[0]);
  }

  async function installCore() {
    installing = true;
    try { await backend.playInstallCore(); coreError = ""; } catch (e) { coreError = (e as Error).message; }
    installing = false;
  }

  async function openRetroArch() {
    try { await backend.playOpenRetroarch(); } catch (e) { coreError = (e as Error).message; }
  }

  async function chooseRom() {
    const picked = await shell.pickFiles("Choose your ROM", [], false);
    if (!picked?.[0]) return;
    checkingRom = true;
    try { await backend.playChooseRom(picked[0]); romError = ""; } catch (e) { romError = (e as Error).message; }
    checkingRom = false;
  }

  let startError = $state("");
  // polish-setup: a new start error shakes the Play button once.
  let playButton = $state<HTMLElement>();
  $effect(() => { if (startError) shake(untrack(() => playButton)); });

  async function play() {
    launching = true;
    startError = "";
    try { await backend.playStart(); } catch (e) { launching = false; startError = (e as Error).message; }
  }
</script>

{#snippet mark(state: StepState, number: number)}
  <span class="mark {state.kind}" role="img" aria-label={markLabel(state)}>
    {#if state.kind === "done"}<Icon name="check" size={11} />
    {:else if state.kind === "running"}<span class="spinner small"></span>
    {:else if state.kind === "failed"}<Icon name="exclamation" size={11} />
    {:else}{number}{/if}
  </span>
{/snippet}

{#snippet header(title: string, subtitle: string)}
  <div class="header">
    <Tile size={44} radius={13}><Icon name="play" size={18} /></Tile>
    <div>
      <h1 class="rounded">{title}</h1>
      <p class="subtitle">{subtitle}</p>
    </div>
  </div>
{/snippet}

<div class="scroll">
  <section class="play card pair-player-file">
    <button class="plain back" onclick={onDone} disabled={showSteps && anyRunning}><Icon name="chevronLeft" size={12} /> Home</button>
    {#if view?.retroarchClosed && !showSteps}
      <div class="phase" in:fly={{ y: 8, duration: ms(SLOW), easing: cubicOut }}>
        {@render header("RetroArch closed", "pallago stopped the link to your game.")}
        <button class="accent-button wide" onclick={play}>Play again</button>
      </div>
    {:else if view && showSteps}
      <div class="phase" in:fly={{ y: 8, duration: ms(SLOW), easing: cubicOut }}>
        {@render header("Starting your game", failed ? "Something needs your attention." : "This takes a few seconds.")}
        <ol class="rows">
          {#each steps as step, i (step.title)}
            <li>
              {@render mark(step.state, i + 1)}
              <div class="text">
                <div class="title">{step.title}</div>
                <div class="detail" class:hint={step.state.kind === "failed"}>{stepDetail(i, step.state)}</div>
              </div>
            </li>
          {/each}
        </ol>
        {#if failed}
          <div class="row">
            <button class="accent-button" onclick={play}>Try again</button>
            <button class="plain muted small" onclick={() => (launching = false)}>Back to the checklist</button>
          </div>
        {:else}
          <p class="small muted centered">Then the tracker opens by itself.</p>
        {/if}
      </div>
    {:else if view}
      <div class="phase" in:fly={{ y: 8, duration: ms(SLOW), easing: cubicOut }}>
        {@render header(view.patch.game, `Playing as ${view.patch.playerName}${view.patch.server ? ` · room ${view.patch.server}` : ""}`)}
        <p class="small muted">Read from your patch file. Check these, then you're in:</p>
        <ol class="rows">
          {#each view.checklist as item, i (item.row)}
            <li>
              {@render mark(item.done ? { kind: "done" } : { kind: "waiting" }, i + 1)}
              <div class="text">
                <div class="title">{item.title}</div>
                {#if item.row === "roomAddress"}
                  <input class="field address" bind:value={roomAddress} placeholder="archipelago.gg:38281" aria-label="Room address"
                    oninput={() => backend.playSetRoomAddress(roomAddress)} autocomplete="off" spellcheck="false" />
                {/if}
                <div class="detail" class:hint={isProblem(item)}>{rowDetail(item)}</div>
              </div>
              {#if !item.done}
                <div class="fix">
                  {#if item.row === "retroArch"}
                    <button class="accent-button" onclick={() => shell.openLink("https://www.retroarch.com/?page=platforms")}>Get RetroArch</button>
                    <button class="plain muted tiny" onclick={chooseRetroArch}>I have it elsewhere…</button>
                  {:else if item.row === "core"}
                    {#if installing}<Spinner label="Installing" />
                    {:else if coreError}<button class="accent-button" onclick={openRetroArch}>Open RetroArch</button>
                    {:else}<button class="accent-button" onclick={installCore}>Install</button>{/if}
                  {:else if item.row === "rom"}
                    {#if checkingRom}<Spinner label="Checking" />
                    {:else}<button class="accent-button" onclick={chooseRom}>Choose file…</button>{/if}
                    {#if site}<button class="plain muted tiny" onclick={() => shell.openLink(site.site)}>Open {site.siteName}</button>{/if}
                  {/if}
                </div>
              {/if}
            </li>
          {/each}
        </ol>
        {#if view.checklist[0]?.row !== "unsupported"}
          <div class="password">
            <label class="small muted" for="room-password">Room password, if your room has one</label>
            <input id="room-password" class="field" type="password" bind:value={password}
              oninput={() => backend.playSetPassword(password)} autocomplete="off" />
          </div>
        {/if}
        <button class="accent-button wide" bind:this={playButton} disabled={!view.canPlay} onclick={play}>Play</button>
        {#if startError}<p class="small hint" role="alert" in:fly={{ y: -4, duration: ms(SLOW), easing: cubicOut }}>{startError}</p>{/if}
      </div>
    {:else if loadError}
      <div class="phase" in:fly={{ y: 8, duration: ms(SLOW), easing: cubicOut }}>
        {@render header("Can't open this file", loadError)}
      </div>
    {:else}
      <div class="phase" in:fly={{ y: 8, duration: ms(SLOW), easing: cubicOut }}>
        <div class="loading"><Spinner label="Reading your patch file" /></div>
      </div>
    {/if}
  </section>
</div>

<style>
  .scroll { flex: 1; padding: 24px 0; display: flex; justify-content: center; align-items: flex-start; }
  .play { width: 480px; max-width: calc(100% - 32px); padding: 24px; display: flex; flex-direction: column; gap: 16px; }
  .play > .back { align-self: flex-start; }
  .back:disabled { opacity: 0.45; cursor: default; }
  .header { display: flex; align-items: center; gap: 12px; }
  .header > div { min-width: 0; overflow-wrap: anywhere; }
  .phase { display: flex; flex-direction: column; gap: 16px; }
  h1 { font-size: 19px; }
  .subtitle { font-size: 12px; color: var(--muted); margin-top: 2px; }
  .small { font-size: 12px; }
  .tiny { font-size: 11px; }
  .centered { text-align: center; }
  .loading { display: grid; place-items: center; }
  .rows { list-style: none; margin: 0; padding: 0; background: var(--window); border: 1px solid var(--separator); border-radius: 12px; }
  .rows li { display: flex; align-items: center; gap: 12px; padding: 11px 14px; }
  .rows li + li { border-top: 1px solid var(--separator); }
  .text { flex: 1; display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .title { font-size: 13px; font-weight: 600; }
  .detail { font-size: 12px; color: var(--muted); }
  .detail.hint { color: var(--hint); }
  .address { font-size: 12px; padding: 4px 8px; background: var(--panel); }
  .password { display: flex; flex-direction: column; gap: 4px; }
  .password .field { font-size: 12px; padding: 6px 8px; }
  .fix { display: flex; flex-direction: column; align-items: flex-end; gap: 4px; flex: none; }
  .row { display: flex; align-items: center; gap: 10px; }
  .wide { width: 100%; }
  .mark {
    width: 22px; height: 22px; border-radius: 50%; flex: none; display: grid; place-items: center;
    font-size: 11px; font-weight: 700;
  }
  .mark.done { background: var(--accent); color: var(--on-accent); }
  .mark.running { background: var(--track); }
  .mark.failed { background: var(--hint); color: var(--on-accent); }
  .mark.waiting { border: 1.5px solid var(--muted); color: var(--muted); }
  .spinner.small { width: 11px; height: 11px; border-width: 1.5px; }
  .back, .plain.muted { transition: color var(--dur-base) var(--ease-out), transform var(--dur-fast) var(--ease-out); }
  .back:hover:not(:disabled), .plain.muted:hover { color: var(--text); }
  .mark { transition: background-color var(--dur-base) var(--ease-out), color var(--dur-base) var(--ease-out); }
  /* A step that just finished or failed pops its mark once. */
  .mark.done, .mark.failed { animation: pop var(--dur-slow) var(--ease-spring); }
</style>
