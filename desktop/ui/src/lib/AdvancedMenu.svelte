<script lang="ts">
  import { tick } from "svelte";
  import type { Backend, RecentRoom } from "./api";
  import type { Destination } from "./routing";
  import Icon from "./Icon.svelte";
  // polish-library: the menu arrives with a short drop; the chevron turns when it is open.
  import { fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import { BASE, ms } from "./motion";

  // flows: the screens for people who know Archipelago, behind one menu in the title bar.
  let { backend, onOpen }: { backend: Backend; onOpen: (d: Destination) => void } = $props();

  const entries: [string, Destination][] = [
    ["Player file", { kind: "playerFile" }],
    ["Host a game", { kind: "host" }],
    ["Join by address", { kind: "join", resume: null }],
    ["Library", { kind: "library" }],
    ["Community games", { kind: "community", file: null }],
    ["Stream overlay", { kind: "overlay" }],
    // twitch-screen:
    ["Twitch", { kind: "twitch" }],
  ];

  let open = $state(false);
  let recents = $state<RecentRoom[]>([]);
  let root = $state<HTMLElement>();
  let button = $state<HTMLButtonElement>();
  let menu = $state<HTMLElement>();

  const itemsIn = () => [...(menu?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])];

  async function show(focusFirst: boolean) {
    open = true;
    backend.recentRooms().then((r) => (recents = r.slice(0, 3)), () => (recents = []));
    await tick();
    if (focusFirst) itemsIn()[0]?.focus();
  }

  function toggle(e: MouseEvent) {
    // A click from the keyboard (Enter or Space) has detail 0; it opens the menu and focuses its first item.
    if (open) close(false); else void show(e.detail === 0);
  }

  function close(returnFocus: boolean) {
    open = false;
    if (returnFocus) button?.focus();
  }

  function choose(d: Destination) {
    close(false);
    onOpen(d);
  }

  function onButtonKey(e: KeyboardEvent) {
    if (e.key === "ArrowDown") { e.preventDefault(); if (!open) void show(true); else itemsIn()[0]?.focus(); }
    else if (e.key === "Escape" && open) { e.preventDefault(); close(true); }
  }

  function onMenuKey(e: KeyboardEvent) {
    const list = itemsIn();
    const i = list.indexOf(document.activeElement as HTMLElement);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const next = e.key === "ArrowDown" ? (i + 1) % list.length : i <= 0 ? list.length - 1 : i - 1;
      list[next]?.focus();
    } else if (e.key === "Escape") {
      e.preventDefault();
      close(true);
    } else if (e.key === "Tab") {
      // Tab closes the menu and moves on from the button, as it would from any control.
      close(false);
      button?.focus();
    }
  }

  function outside(e: PointerEvent) {
    if (open && root && !root.contains(e.target as Node)) close(false);
  }
</script>

<svelte:window onpointerdown={outside} />

<div class="advanced" bind:this={root}>
  <button class="plain advanced-button" bind:this={button} aria-haspopup="menu" aria-expanded={open}
    onclick={toggle} onkeydown={onButtonKey}>
    Advanced <Icon name="chevronDown" size={10} />
  </button>
  {#if open}
    <div class="menu" role="menu" tabindex="-1" aria-label="Advanced" bind:this={menu} onkeydown={onMenuKey}
      in:fly={{ y: -4, duration: ms(BASE), easing: cubicOut }}>
      {#each entries as [label, d] (label)}
        <button role="menuitem" class="plain item" onclick={() => choose(d)}>{label}</button>
      {/each}
      {#if recents.length}
        <div class="separator" role="separator"></div>
        <div class="heading" role="presentation">Recent rooms</div>
        {#each recents as room (room.target + "\n" + room.name)}
          <button role="menuitem" class="plain item" onclick={() => choose({ kind: "join", resume: room })}>
            Resume {room.game || room.target} as {room.name} on {room.target}
          </button>
        {/each}
      {/if}
    </div>
  {/if}
</div>

<style>
  .advanced { position: relative; }
  .advanced-button { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted); }
  .advanced-button:hover, .advanced-button[aria-expanded="true"] { color: var(--text); }
  .menu {
    position: absolute; top: calc(100% + 6px); right: 0; z-index: 10; min-width: 220px; padding: 4px;
    background: var(--panel); border: 1px solid var(--separator); border-radius: 10px; box-shadow: var(--shadow-lift);
    display: flex; flex-direction: column;
  }
  .item {
    display: block; width: 100%; padding: 7px 12px; font-size: 13px; text-align: left; color: var(--text); border-radius: 6px;
  }
  .item:hover, .item:focus-visible { background: color-mix(in srgb, var(--accent) 12%, transparent); outline: none; }
  .separator { height: 1px; margin: 4px 0; background: var(--separator); }
  .heading { padding: 4px 12px 2px; font-size: 11px; color: var(--muted); }
  /* polish-library: hover eases, and the chevron turns while the menu is open. */
  .advanced-button { transition: color var(--dur-base) var(--ease-out), transform var(--dur-fast) var(--ease-out); }
  .advanced-button :global(svg) { transition: transform var(--dur-base) var(--ease-out); }
  .advanced-button[aria-expanded="true"] :global(svg) { transform: rotate(180deg); }
  .item { transition: background-color var(--dur-base) var(--ease-out), transform var(--dur-fast) var(--ease-out); }
</style>
