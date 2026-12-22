<script module lang="ts">
  // library-home: one rescan per backend, so a screen that is shown again does not rescan every time.
  const rescanned = new WeakSet<object>();
</script>

<script lang="ts">
  import { onMount, type Snippet } from "svelte";
  import type { Backend, Shell } from "./api";
  import mark from "../assets/mark.png";
  import Icon from "./Icon.svelte";
  import type { HomePage } from "./routing";
  import type { Live } from "./runs";

  // The first screen's frame: the two pages (Runs and Games) share its header and its file drops.
  let { backend, shell, page, label, onPage, onInvited, onPatch, onWorld, onHostFile, live, onTracker, tools, children }: {
    backend: Backend; shell: Shell;
    page: HomePage;
    label: string;                      // the hidden h1 and the region's name
    onPage: (page: HomePage) => void;
    onInvited: () => void;              // "I was invited"
    live: Live | null;                  // the live connection's button; null shows none
    onTracker: () => void;              // back to the tracker for the live connection
    onPatch: (path: string) => void;    // a patch file dropped on the screen
    onWorld: (path: string) => void;    // an .apworld dropped on the screen
    onHostFile: (path: string) => void; // "Host a game with this" for a dropped .yaml
    tools?: Snippet;                    // the page's own controls, after the spacer
    children: Snippet<[Snippet]>;       // gets the drop notes to render at the top of its scroll area
  } = $props();

  // library-home: a patch, world or settings file dropped on the screen opens the right step.
  let dropTargeted = $state(false);
  let settingsFile = $state<string | null>(null);
  let cannotOpen = $state<string | null>(null);
  const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;

  onMount(() => {
    if (!rescanned.has(backend)) { rescanned.add(backend); void backend.libraryRescan(); }
    return shell.onFileDrop((d) => {
      dropTargeted = d.kind === "hover";
      if (d.kind === "drop" && d.paths[0]) void open(d.paths[0]);
    });
  });

  // library-home: open a dropped file by what it is: a patch, an .apworld, or a settings file.
  async function open(path: string) {
    settingsFile = null;
    cannotOpen = null;
    if (await backend.isPatchFile(path)) { onPatch(path); return; }
    if (await backend.isWorldFile(path)) { onWorld(path); return; }
    const name = fileName(path);
    if (/\.ya?ml$/i.test(name)) { settingsFile = path; return; }
    cannotOpen = name;
  }

  // shortcut: a browser drop gives only the file name; in Tauri the full paths arrive through shell.onFileDrop.
  function drop(e: DragEvent) {
    e.preventDefault();
    dropTargeted = false;
    const file = e.dataTransfer?.files[0];
    if (file) void open(file.name);
  }
</script>

{#snippet notes()}
  {#if settingsFile}
    {@const path = settingsFile}
    <div class="card note-panel">
      <p>{fileName(path)} is a settings file for Archipelago.</p>
      <div class="row">
        <button class="accent-button" onclick={() => onHostFile(path)}>Host a game with this</button>
        <button class="plain small muted" onclick={() => (settingsFile = null)}>Dismiss</button>
      </div>
    </div>
  {/if}
  {#if cannotOpen}<p class="hint small" role="alert">pallago can't open {cannotOpen} here.</p>{/if}
{/snippet}

<!-- library-home: a patch, world or settings file dropped anywhere on the screen opens its step. -->
<div class="library pair-library" class:targeted={dropTargeted} role="region" aria-label={label}
  ondragover={(e) => { e.preventDefault(); dropTargeted = true; }}
  ondragleave={() => (dropTargeted = false)} ondrop={drop}>
  <header>
    <img src={mark} alt="" width="30" height="30" style="filter: drop-shadow(0 4px 10px rgb(31 143 229 / 0.4))" />
    <h1 class="sr-only">{label}</h1>
    <nav class="pages" aria-label="Pages">
      <button class="rounded" aria-current={page === "runs" ? "page" : undefined} onclick={() => onPage("runs")}>Runs</button>
      <button class="rounded" aria-current={page === "games" ? "page" : undefined} onclick={() => onPage("games")}>Games</button>
    </nav>
    <span class="spacer"></span>
    {#if live}
      <button class="live" onclick={onTracker} title={live.name}>
        <span class="live-dot" class:ring={live.reconnecting} aria-hidden="true"></span>
        <span class="live-name">{live.name}</span>
        <span class="live-act"><span class="sep" aria-hidden="true">· </span>Open tracker</span>
        {#if live.reconnecting}<span class="sr-only">, reconnecting</span>{/if}
      </button>
    {/if}
    {@render tools?.()}
    <!-- library-home: -->
    <button class="invited" onclick={onInvited}><Icon name="envelope" size={14} /> I was invited</button>
  </header>
  {@render children(notes)}
</div>

<style>
  /* minmax(0, 1fr): a long run name must not widen the page past the window. */
  .library { position: relative; display: grid; grid-template-rows: auto 1fr; grid-template-columns: minmax(0, 1fr); height: 100%; min-height: 0; flex: 1; }
  header {
    display: flex; align-items: center; gap: 12px; padding: 14px 20px 12px; border-bottom: 1px solid var(--separator);
  }
  header > * { flex: none; }
  header > .spacer { flex: 1; }
  /* Windows and Linux float the Advanced button there. */
  :global(.no-title-bar) header { padding-right: 100px; }
  /* The Runs and Games switch: the same track as Segmented, with the current page raised. */
  .pages { display: inline-flex; padding: 2px; border-radius: 10px; background: var(--track); }
  .pages button {
    border: 0; background: none; padding: 5px 16px; border-radius: 8px; font-size: 15px; font-weight: 700;
    color: var(--muted-on-track); cursor: pointer;
  }
  .pages button:hover { color: var(--text); }
  .pages button[aria-current="page"] { background: var(--panel); color: var(--text); box-shadow: 0 1px 2px var(--shadow); }
  .pages button:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
  .invited {
    display: inline-flex; align-items: center; gap: 6px; font-size: 12.5px; font-weight: 600; padding: 6px 12px;
    border-radius: 8px; border: 1px solid var(--separator); background: var(--panel); color: var(--accent-text);
    cursor: pointer; white-space: nowrap;
  }
  .invited:hover { border-color: var(--accent); }
  .invited:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .live {
    /* shrink 0.001: the search gives way first; the name only shrinks once the search is at its minimum. */
    flex: 0 0.001 auto; min-width: 0; max-width: 300px; display: inline-flex; align-items: center; gap: 6px;
    font-size: 12.5px; font-weight: 600; padding: 6px 12px; border-radius: 999px; border: 1px solid var(--accent);
    background: var(--panel); color: var(--text); cursor: pointer; white-space: nowrap; position: relative;
  }
  .live:hover { background: color-mix(in srgb, var(--accent) 8%, var(--panel)); }
  /* Room for the name: the button's own margins take back the gaps around it, so the logo and the Runs and Games switch stay put. */
  .spacer:has(+ .live) { margin-left: -12px; }
  .live ~ :global(*) { margin-left: -4px; }
  @media (max-width: 900px) {
    .sep { display: none; }
    .live { padding: 6px 8px; }   /* 10px left the name at 47px at 860; 8px gives it 51px */
    /* With Advanced floating in the header too, wide Linux and Windows fonts need more room than that. */
    :global(.no-title-bar) .pages button { padding-inline: 10px; }
    :global(.no-title-bar) .invited :global(svg) { display: none; }
  }
  .live:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .live-dot { flex: none; box-sizing: border-box; width: 8px; height: 8px; border-radius: 50%; background: var(--accent); }
  .live-dot.ring { background: transparent; border: 2px solid var(--amber); }
  .live-name { min-width: 40px; overflow: hidden; text-overflow: ellipsis; }
  .live-act { flex: none; color: var(--accent-text); }
  .library.targeted { outline: 2px dashed var(--accent); outline-offset: -6px; }
  .note-panel { padding: 14px 16px; display: flex; flex-direction: column; gap: 10px; font-size: 13px; }
  .row { display: flex; align-items: center; gap: 10px; }
  .hint { color: var(--hint); }
  .small { font-size: 12px; }
</style>
