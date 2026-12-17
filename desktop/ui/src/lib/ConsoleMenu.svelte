<script lang="ts">
  // community-library: the Library's console filter: "All consoles", then each console in the list with its count.
  // Keyboard as the Advanced menu: Enter, Space or Down opens it on the chosen item; arrows move; Escape closes.
  import { tick } from "svelte";
  import { fly } from "svelte/transition";
  import { cubicOut } from "svelte/easing";
  import type { Platform } from "./api";
  import Icon from "./Icon.svelte";
  import { BASE, ms } from "./motion";

  let { options, total, selected, onSelect }: {
    options: { id: Platform; label: string; count: number }[];
    total: number;
    selected: Platform | "all";
    onSelect: (id: Platform | "all") => void;
  } = $props();

  const items = $derived([{ id: "all" as Platform | "all", label: "All consoles", count: total }, ...options]);
  const current = $derived(items.find((i) => i.id === selected) ?? items[0]);

  let open = $state(false);
  let root = $state<HTMLElement>();
  let button = $state<HTMLButtonElement>();
  let menu = $state<HTMLElement>();
  const itemsIn = () => [...(menu?.querySelectorAll<HTMLElement>('[role="menuitemradio"]') ?? [])];

  async function show(focus: boolean) {
    open = true;
    await tick();
    if (focus) (itemsIn().find((el) => el.getAttribute("aria-checked") === "true") ?? itemsIn()[0])?.focus();
  }
  function close(returnFocus: boolean) {
    open = false;
    if (returnFocus) button?.focus();
  }
  function choose(id: Platform | "all") {
    close(true);
    onSelect(id);
  }
  function onButtonKey(e: KeyboardEvent) {
    if (e.key === "ArrowDown") { e.preventDefault(); void show(true); }
    else if (e.key === "Escape" && open) { e.preventDefault(); close(true); }
  }
  function onMenuKey(e: KeyboardEvent) {
    const list = itemsIn();
    const i = list.indexOf(document.activeElement as HTMLElement);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      list[e.key === "ArrowDown" ? (i + 1) % list.length : i <= 0 ? list.length - 1 : i - 1]?.focus();
    } else if (e.key === "Home" || e.key === "End") {
      e.preventDefault();
      list[e.key === "Home" ? 0 : list.length - 1]?.focus();
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close(true);
    } else if (e.key === "Tab") {
      close(false);
      button?.focus();
    }
  }
  function outside(e: PointerEvent) {
    if (open && root && !root.contains(e.target as Node)) close(false);
  }
</script>

<svelte:window onpointerdown={outside} />

<div class="consoles" bind:this={root}>
  <button class="console-button" bind:this={button} aria-haspopup="menu" aria-expanded={open}
    onclick={(e) => (open ? close(false) : void show(e.detail === 0))} onkeydown={onButtonKey}>
    <span class="sr-only">Console:</span> {current.label} <Icon name="chevronDown" size={10} />
  </button>
  {#if open}
    <div class="menu" role="menu" tabindex="-1" aria-label="Console" bind:this={menu} onkeydown={onMenuKey}
      in:fly={{ y: -4, duration: ms(BASE), easing: cubicOut }}>
      {#each items as item (item.id)}
        <button role="menuitemradio" aria-checked={item.id === selected} class="item" onclick={() => choose(item.id)}>
          <span class="check" aria-hidden="true">{#if item.id === selected}<Icon name="check" size={11} />{/if}</span>
          <span class="label">{item.label}</span><span class="count">{item.count}</span>
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .consoles { position: relative; }
  .console-button {
    display: inline-flex; align-items: center; gap: 6px; font-size: 12px; padding: 5px 10px; border-radius: 999px;
    border: 1px solid var(--separator); background: var(--panel); color: var(--text); cursor: pointer; white-space: nowrap;
    transition: border-color var(--dur-base) var(--ease-out);
  }
  .console-button:hover, .console-button[aria-expanded="true"] { border-color: var(--accent); }
  .console-button:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .console-button :global(svg) { transition: transform var(--dur-base) var(--ease-out); }
  .console-button[aria-expanded="true"] :global(svg) { transform: rotate(180deg); }
  .menu {
    position: absolute; top: calc(100% + 6px); left: 0; z-index: 10; min-width: 200px; padding: 4px;
    background: var(--panel); border: 1px solid var(--separator); border-radius: 10px; box-shadow: var(--shadow-lift);
    display: flex; flex-direction: column;
  }
  .item {
    display: flex; align-items: center; gap: 8px; width: 100%; padding: 7px 10px; font: inherit; font-size: 13px; text-align: left;
    color: var(--text); background: none; border: 0; border-radius: 6px; cursor: pointer;
    transition: background-color var(--dur-base) var(--ease-out);
  }
  .item:hover, .item:focus-visible { background: color-mix(in srgb, var(--accent) 12%, transparent); outline: none; }
  .check { width: 12px; display: inline-grid; place-items: center; color: var(--accent-text); }
  .label { flex: 1; }
  .count { color: var(--muted); font-variant-numeric: tabular-nums; }
</style>
