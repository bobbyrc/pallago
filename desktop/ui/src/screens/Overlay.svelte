<script lang="ts">
  // The Overlay screen: turns the overlay on for OBS, and for each widget its theme, options, URL and a live preview.
  import { onMount } from "svelte";
  import { fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import type { Backend, OverlayView, Shell } from "../lib/api";
  import { inTauri } from "../lib/backend";
  import { BASE, ms, shake } from "../lib/motion";
  import Icon from "../lib/Icon.svelte";
  import Tile from "../lib/Tile.svelte";
  import { OPTIONS, optionValues, parseOptions, SIZES, WIDGET_NAMES, WIDGETS, widgetPath, type OptionValues } from "../overlay/options";
  import { DEFAULT_THEME, resolveTheme, themes } from "../overlay/themes";
  import type { Widget } from "../overlay/types";

  // twitch-screen: backLabel is "Back" when the screen was opened over the tracker.
  let { backend, shell, onDone, backLabel = "Home" }: { backend: Backend; shell: Shell; onDone: () => void; backLabel?: string } = $props();

  let view = $state<OverlayView | null>(null);
  let copied = $state<Widget | null>(null);
  let problem = $state("");
  // polish-library: the port field shakes once when its value is refused.
  let portInput = $state<HTMLInputElement>();

  onMount(() => {
    backend.overlay().then((v) => (view ??= v));
    return backend.onEvent((e) => { if (e.kind === "overlay") view = e.value; });
  });

  const themeOf = (w: Widget) => resolveTheme(view?.widgets[w]?.theme ?? DEFAULT_THEME);
  const optionsOf = (w: Widget) => parseOptions(w, view?.widgets[w]?.options ?? {});
  const pathOf = (w: Widget) => widgetPath(w, themeOf(w), view?.widgets[w]?.options ?? {});
  const urlOf = (w: Widget) => `http://127.0.0.1:${view?.port}${pathOf(w)}`;
  // Outside the app there is no server: the frames show the same page against a stand-in feed.
  function frameOf(w: Widget) {
    if (inTauri()) return urlOf(w);
    return `./overlay.html?widget=${w}&feed=fake&${pathOf(w).split("?")[1]}`;
  }

  async function setWidget(w: Widget, theme: string, options: OptionValues) {
    view = await backend.overlaySetWidget(w, { theme, options: optionValues(w, options) });
  }

  async function setPort(text: string) {
    const port = Number(text);
    if (!view || !Number.isInteger(port) || port < 1024 || port > 65535) {
      problem = "Pick a port from 1024 to 65535.";
      shake(portInput); // polish-library: signal the refused value
      return;
    }
    problem = "";
    view = await backend.overlaySet(view.on, port);
  }

  async function copy(w: Widget) {
    await shell.copyText(urlOf(w));
    copied = w;
  }

  async function preview() {
    try { await backend.overlayPreview(); problem = ""; } catch (e) { problem = (e as Error).message; }
  }
</script>

<div class="scroll">
  <section class="overlay card pair-overlay">
    <button class="plain back" onclick={onDone}><Icon name="chevronLeft" size={12} /> {backLabel}</button>
    <div class="header">
      <Tile size={40}><Icon name="broadcast" size={20} /></Tile>
      <div>
        <h1 class="rounded">Stream overlay</h1>
        <p class="subtitle">Put your room on stream: OBS shows each widget as a web page from pallago.</p>
      </div>
    </div>

    {#if view}
      <label class="row toggle">
        <input type="checkbox" role="switch" class="switch" checked={view.on}
          onchange={async (e) => { problem = ""; view = await backend.overlaySet(e.currentTarget.checked, view!.port); }} />
        Show the overlay to OBS
      </label>

      {#if !view.on}
        <p class="note muted" in:fly={{ y: 6, duration: ms(BASE), easing: cubicOut }}>While this is off, nothing listens on the network. When it's on, only this computer can open the overlay.</p>
      {:else}
        <div class="row" in:fly={{ y: 6, duration: ms(BASE), easing: cubicOut }}>
          <label for="port" class="muted">Port</label>
          <input id="port" class="field number" type="number" min="1024" max="65535" value={view.port} bind:this={portInput}
            onchange={(e) => setPort(e.currentTarget.value)} />
          <span class="muted note">Only this computer can open the overlay.</span>
        </div>
        {#if view.error || problem}
          <p class="note hint" role="alert">{view.error ?? problem}</p>
        {/if}
      {/if}

      {#if view.running}
        <div class="row actions">
          <button class="accent-button" onclick={preview} disabled={view.previewing}>{view.previewing ? "Previewing…" : "Preview"}</button>
          <button class="plain link" onclick={async () => (view = await backend.overlayShowRecap(!view!.recap))}>
            {view.recap ? "Hide recap" : "Show recap"}
          </button>
          <button class="plain link" onclick={() => backend.overlayResetSession()}>Reset session</button>
        </div>
        <p class="note muted">
          To add a widget to OBS: add a <b>Browser Source</b>, paste the widget's URL, and set its width and height to the suggested size.
          Preview plays made-up items through every widget, so you can place them without being in a room.
        </p>

        {#each WIDGETS as w (w)}
          {@const options = optionsOf(w)}
          {@const size = SIZES[w]}
          <section class="widget" aria-labelledby="title-{w}" in:fly={{ y: 6, duration: ms(BASE), easing: cubicOut }}>
            <div class="settings">
              <div class="row">
                <h2 id="title-{w}" class="widget-title">{WIDGET_NAMES[w]}</h2>
                <select class="field compact" aria-label="{WIDGET_NAMES[w]} theme" value={themeOf(w)}
                  onchange={(e) => setWidget(w, e.currentTarget.value, options)}>
                  {#each Object.entries(themes) as [id, theme] (id)}
                    <option value={id}>{theme.name}</option>
                  {/each}
                </select>
              </div>
              {#each OPTIONS[w] as def (def.key)}
                {#if def.kind === "boolean"}
                  <label class="row option">
                    <input type="checkbox" checked={options[def.key] as boolean}
                      onchange={(e) => setWidget(w, themeOf(w), { ...options, [def.key]: e.currentTarget.checked })} />
                    {def.label}
                  </label>
                {:else}
                  <label class="row option">
                    <input class="field number" type="number" min={def.min} max={def.max} value={options[def.key]}
                      onchange={(e) => setWidget(w, themeOf(w), { ...options, [def.key]: Number(e.currentTarget.value) })} />
                    {def.label}
                  </label>
                {/if}
              {/each}
              <div class="row url-row">
                <code class="url" title={urlOf(w)}>{urlOf(w)}</code>
                <button class="plain link" onclick={() => copy(w)} aria-label="Copy the {WIDGET_NAMES[w]} URL">
                  {copied === w ? "Copied" : "Copy"}
                </button>
              </div>
              <p class="label">Suggested size: {size.width} × {size.height}</p>
            </div>
            <iframe class="frame" title="{WIDGET_NAMES[w]} preview" src={frameOf(w)}
              width="240" height={Math.round((240 * size.height) / size.width)}></iframe>
          </section>
        {/each}
      {/if}
    {/if}
  </section>
</div>

<style>
  .scroll { flex: 1; padding: 24px 0; display: flex; justify-content: center; align-items: flex-start; }
  .overlay { width: 680px; padding: 24px; display: flex; flex-direction: column; gap: 14px; }
  .overlay > .back { align-self: flex-start; }
  .header { display: flex; align-items: center; gap: 12px; }
  h1 { font-size: 17px; }
  .subtitle { font-size: 12px; color: var(--muted); margin-top: 2px; }
  .row { display: flex; align-items: center; gap: 10px; font-size: 13px; }
  .toggle { font-weight: 600; cursor: pointer; }
  .note { font-size: 12px; }
  .actions { gap: 16px; }
  .link { color: var(--accent-text); font-size: 13px; }
  .number { width: 80px; padding: 4px 8px; text-align: right; background: var(--panel); }
  .compact { width: auto; padding: 4px 8px; background: var(--panel); margin-left: auto; }
  .widget { display: flex; gap: 16px; padding: 14px; border: 1px solid var(--separator); border-radius: 10px; background: var(--window); }
  .settings { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 8px; }
  .widget-title { font-size: 14px; font-weight: 600; }
  .option { font-size: 12px; }
  .url-row { min-width: 0; }
  .url { flex: 1; min-width: 0; overflow-wrap: anywhere; font-size: 11px; color: var(--muted); }
  .frame { flex: none; align-self: flex-start; border: 1px solid var(--separator); border-radius: 8px; background: #2b2f36; }
  .switch {
    appearance: none; width: 32px; height: 18px; border-radius: 9px; background: var(--track); position: relative;
    cursor: pointer; flex: none; margin: 0; border: 1px solid var(--separator);
  }
  /* polish-library: the switch thumb springs across on transform, and the track eases its colour. */
  .switch::after { content: ""; position: absolute; top: 1px; left: 1px; width: 14px; height: 14px; border-radius: 50%; background: #fff; box-shadow: 0 1px 1px var(--shadow); transition: transform var(--dur-base) var(--ease-spring); }
  .switch:checked::after { transform: translateX(14px); }
  .switch { transition: background-color var(--dur-base) var(--ease-out), border-color var(--dur-base) var(--ease-out); }
  .switch:hover:not(:checked) { border-color: color-mix(in srgb, var(--accent) 45%, var(--separator)); }
  .switch:checked { background: var(--accent); border-color: var(--accent); }
  /* polish-library: the theme select drops the OS chrome for the field look with a drawn chevron. */
  select.compact {
    appearance: none; -webkit-appearance: none; cursor: pointer; padding: 4px 28px 4px 10px;
    background-color: var(--panel);
    background-image: linear-gradient(45deg, transparent 50%, var(--muted) 50%), linear-gradient(135deg, var(--muted) 50%, transparent 50%);
    background-position: calc(100% - 15px) 50%, calc(100% - 10px) 50%;
    background-size: 5px 5px, 5px 5px; background-repeat: no-repeat;
  }
  /* polish-library: links underline on hover; options are clickable labels. */
  .link:hover:not(:disabled) { text-decoration: underline; text-underline-offset: 2px; }
  .link:disabled { opacity: 0.45; cursor: default; }
  .option { cursor: pointer; }
</style>
