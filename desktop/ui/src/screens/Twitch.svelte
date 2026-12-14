<script lang="ts">
  // twitch-screen: the Twitch screen: connect an account, then start, watch and cancel predictions pallago settles itself.
  import { onMount } from "svelte";
  import type { Backend, PredictionPhase, PredictionSettings, Shell, TwitchView } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
  import Pill from "../lib/Pill.svelte";
  import Tile from "../lib/Tile.svelte";

  // twitch-screen: backLabel is "Back" when the screen was opened over the tracker.
  let { backend, shell, onDone, backLabel = "Home" }: { backend: Backend; shell: Shell; onDone: () => void; backLabel?: string } = $props();

  let view = $state<TwitchView | null>(null);
  let copied = $state(false);

  onMount(() => {
    backend.twitch().then((v) => (view ??= v));
    return backend.onEvent((e) => { if (e.kind === "twitch") view = e.value; });
  });

  const PHASE: Record<PredictionPhase, string> = { starting: "Starting", betting: "Betting", counting: "Counting", ending: "Ending" };
  const account = $derived(view?.account);
  // Shown until an account has been connected; a signed-out account was connected before.
  const intro = $derived(account?.kind === "disconnected" || account?.kind === "waiting" || account?.kind === "keychainUnavailable");

  async function act(call: Promise<TwitchView>) { view = await call; }

  async function copyCode(code: string) {
    await shell.copyText(code);
    copied = true;
  }

  // The core clamps each setting to its range, so the field shows what was saved, not what was typed.
  async function setSetting(input: HTMLInputElement, key: keyof PredictionSettings, scale = 1) {
    const value = Number(input.value) * scale;
    if (view && input.value !== "" && Number.isFinite(value)) await act(backend.twitchSetSettings({ ...view.settings, [key]: value }));
    if (view) input.value = String(Math.round(view.settings[key] / scale));
  }

  // The core starts a device login only from no account, so new permissions mean signing in again.
  async function reconnect() {
    await act(backend.twitchDisconnect());
    await act(backend.twitchConnect());
  }
</script>

<div class="scroll">
  <section class="twitch card pair-twitch">
    <button class="plain back" onclick={onDone}><Icon name="chevronLeft" size={12} /> {backLabel}</button>
    <div class="header">
      <Tile size={40}><Icon name="broadcast" size={20} /></Tile>
      <div>
        <h1 class="rounded">Twitch</h1>
        <p class="subtitle">Predictions about your run that pallago opens and settles from what happens in the room.</p>
      </div>
    </div>

    {#if view && account}
      {#if intro}
        <p class="note">A prediction is a question on your stream. Viewers bet Channel Points on an answer, and pallago pays out the right one.</p>
      {/if}

      <!-- The account. -->
      {#if account.kind === "notSetUp"}
        <p class="note muted">Twitch is not set up in this build of pallago.</p>
      {:else if account.kind === "keychainUnavailable"}
        <p class="note hint" role="alert">{view.accountError ?? "pallago can't use this computer's keychain, so it can't keep a Twitch login."}</p>
      {:else if account.kind === "waiting"}
        <div class="code-box">
          <p class="note">Open this address in your browser, sign in to Twitch and enter the code:</p>
          <div class="row">
            <span class="label">Your code</span>
            <code class="code">{account.userCode}</code>
            <button class="plain link" onclick={() => copyCode(account.userCode)} aria-label="Copy the code">{copied ? "Copied" : "Copy"}</button>
          </div>
          <code class="address">{account.verificationUri}</code>
          <div class="row actions">
            <button class="accent-button" onclick={() => shell.openLink(account.verificationUri)}>Open in browser</button>
            <button class="plain link" onclick={() => act(backend.twitchCancelConnect())}>Cancel</button>
          </div>
          <p class="note muted">pallago waits here until you approve it at Twitch.</p>
        </div>
      {:else if account.kind === "connected"}
        <div class="row">
          <span>Connected as <b>{account.displayName}</b></span>
          <button class="plain link" onclick={() => act(backend.twitchDisconnect())}>Disconnect</button>
        </div>
        {#if account.needsReconnect}
          <div class="row">
            <p class="note hint">This version of pallago needs more Twitch permissions.</p>
            <button class="accent-button" onclick={reconnect}>Reconnect to grant new permissions</button>
          </div>
        {/if}
        {#if !account.canPredict}
          <p class="note hint">Twitch offers predictions only to Affiliates and Partners, because viewers bet Channel Points.</p>
        {/if}
      {:else}
        <!-- disconnected or signed out -->
        <div class="row">
          {#if account.kind === "signedOut"}<span>Signed out of Twitch.</span>{/if}
          <button class="accent-button" onclick={() => { copied = false; void act(backend.twitchConnect()); }}>
            {account.kind === "signedOut" ? "Connect again" : "Connect Twitch"}
          </button>
        </div>
      {/if}
      {#if view.accountError && account.kind !== "keychainUnavailable"}
        <p class="note hint" role="alert">{view.accountError}</p>
      {/if}

      {#if account.kind === "connected"}
        {#if view.notice}
          <p class="note hint" role="alert">{view.notice}</p>
        {/if}

        <!-- Now: the open prediction. -->
        {#if view.now}
          {@const now = view.now}
          <section class="block now" aria-labelledby="now-title">
            <div class="row">
              <h2 id="now-title" class="block-title">Now</h2>
              <Pill text={PHASE[now.phase]} style={now.phase === "ending" ? "muted" : "accent"} />
            </div>
            <p class="question">{now.title}</p>
            <ul class="outcomes" aria-label="Answers">
              {#each now.outcomes as o, i (i)}<li>{o}</li>{/each}
            </ul>
            <div class="row">
              <p class="note muted grow">{now.progress}</p>
              {#if now.phase !== "ending"}
                <button class="plain link" onclick={() => act(backend.twitchCancel())}>Cancel prediction</button>
              {/if}
            </div>
            {#if now.phase !== "ending"}
              <p class="note muted">Cancelling refunds every viewer's Channel Points.</p>
            {/if}
          </section>
        {/if}

        <!-- The five questions. -->
        <section class="block" aria-labelledby="questions-title">
          <div class="row">
            <h2 id="questions-title" class="block-title grow">Questions</h2>
            {#if view.paused}<Pill text="Auto-start paused" style="hint" />{/if}
            <button class="plain link" onclick={() => act(backend.twitchPause(!view!.paused))}>
              {view.paused ? "Resume auto-start" : "Pause auto-start"}
            </button>
          </div>
          {#each view.questions as q (q.question)}
            <div class="question-row">
              <div class="grow text">
                <p class="question">{q.title}</p>
                <p class="note muted">{q.description}</p>
                {#if !q.canStart && q.whyNot}<p class="note hint" id="why-{q.question}">{q.whyNot}</p>{/if}
              </div>
              <label class="auto">
                <input type="checkbox" role="switch" class="switch" checked={q.auto}
                  aria-label="Auto-start “{q.title}”"
                  onchange={(e) => act(backend.twitchSetAuto(q.question, e.currentTarget.checked))} />
                Auto
              </label>
              <button class="accent-button" disabled={!q.canStart} aria-label="Start “{q.title}”"
                aria-describedby={q.canStart ? undefined : `why-${q.question}`}
                onclick={() => act(backend.twitchStart(q.question))}>Start</button>
            </div>
          {/each}
        </section>

        <!-- Settings. -->
        <section class="block" aria-labelledby="settings-title">
          <h2 id="settings-title" class="block-title">Settings</h2>
          <label class="row option">
            <input class="field number" type="number" min="30" max="300" value={view.settings.windowSeconds}
              onchange={(e) => setSetting(e.currentTarget, "windowSeconds")} />
            Seconds viewers have to bet (30 to 300)
          </label>
          <label class="row option">
            <input class="field number" type="number" min="0" max="30" value={Math.round(view.settings.gapSeconds / 60)}
              onchange={(e) => setSetting(e.currentTarget, "gapSeconds", 60)} />
            Minutes auto-start waits between predictions (0 to 30)
          </label>
          <label class="row option">
            <input class="field number" type="number" min="3" max="30" value={view.settings.checkCount}
              onchange={(e) => setSetting(e.currentTarget, "checkCount")} />
            Checks in “Key item in my next … checks?” (3 to 30)
          </label>
        </section>

        <!-- Recent. -->
        {#if view.recent.length}
          <section class="block" aria-labelledby="recent-title">
            <h2 id="recent-title" class="block-title">Recent</h2>
            <ul class="recent">
              {#each view.recent as r, i (i)}
                <li><span class="question grow">{r.title}</span><span class="muted result">{r.result}</span></li>
              {/each}
            </ul>
          </section>
        {/if}
      {/if}
    {/if}
  </section>
</div>

<style>
  .scroll { flex: 1; padding: 24px 0; display: flex; justify-content: center; align-items: flex-start; }
  .twitch { width: 680px; max-width: calc(100% - 32px); padding: 24px; display: flex; flex-direction: column; gap: 14px; }
  .twitch > .back { align-self: flex-start; }
  .header { display: flex; align-items: center; gap: 12px; }
  h1 { font-size: 17px; }
  .subtitle { font-size: 12px; color: var(--muted); margin-top: 2px; }
  .row { display: flex; align-items: center; gap: 10px; font-size: 13px; min-width: 0; }
  .grow { flex: 1; min-width: 0; }
  .note { font-size: 12px; }
  .actions { gap: 16px; }
  .link { color: var(--accent-text); font-size: 13px; flex: none; }
  .code-box { display: flex; flex-direction: column; gap: 10px; padding: 14px; border: 1px solid var(--separator); border-radius: 10px; background: var(--window); }
  .code { font-size: 28px; font-weight: 700; letter-spacing: 0.12em; }
  .address { font-size: 12px; color: var(--muted); overflow-wrap: anywhere; }
  .block { display: flex; flex-direction: column; gap: 10px; padding: 14px; border: 1px solid var(--separator); border-radius: 10px; background: var(--window); }
  .block-title { font-size: 14px; font-weight: 600; }
  .question { font-size: 13px; font-weight: 600; overflow-wrap: anywhere; }
  .outcomes { list-style: none; display: flex; flex-wrap: wrap; gap: 6px; padding: 0; margin: 0; }
  .outcomes li { font-size: 12px; padding: 3px 10px; border-radius: 999px; border: 1px solid var(--separator); background: var(--panel); overflow-wrap: anywhere; }
  .question-row { display: flex; align-items: center; gap: 12px; padding-top: 10px; border-top: 1px solid var(--separator); }
  .text { display: flex; flex-direction: column; gap: 2px; }
  .auto { display: flex; align-items: center; gap: 6px; font-size: 12px; flex: none; cursor: pointer; }
  .question-row .accent-button { flex: none; }
  .option { font-size: 12px; }
  .number { width: 80px; padding: 4px 8px; text-align: right; background: var(--panel); flex: none; }
  .recent { list-style: none; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 6px; }
  .recent li { display: flex; gap: 12px; font-size: 12px; }
  .result { flex: 0 1 45%; min-width: 0; text-align: right; overflow-wrap: anywhere; }
  .switch {
    appearance: none; width: 32px; height: 18px; border-radius: 9px; background: var(--track); position: relative;
    cursor: pointer; flex: none; margin: 0; border: 1px solid var(--separator);
  }
  .switch::after { content: ""; position: absolute; top: 1px; left: 1px; width: 14px; height: 14px; border-radius: 50%; background: #fff; box-shadow: 0 1px 1px var(--shadow); transition: left 0.15s; }
  .switch:checked { background: var(--accent); border-color: var(--accent); }
  .switch:checked::after { left: 15px; }
</style>
