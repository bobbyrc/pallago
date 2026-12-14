<script lang="ts">
  import { tick, untrack } from "svelte";
  import { flip } from "svelte/animate";
  import { slide } from "svelte/transition";
  import type { RegionView, SessionView, TrackerFilter } from "../lib/api";
  import { checkedSince, snapshot, type Snapshot } from "../lib/checked";
  import Icon from "../lib/Icon.svelte";
  import { BASE, EASE_OUT, FAST, SLOW, ms, play, pop } from "../lib/motion";
  import { burst, centre } from "../lib/particles";
  import Pill from "../lib/Pill.svelte";
  import ProgressBar from "../lib/ProgressBar.svelte";
  import Segmented from "../lib/Segmented.svelte";
  import Spinner from "../lib/Spinner.svelte";

  let { session, onFilter }: { session: SessionView; onFilter: (f: TrackerFilter) => void } = $props();

  const LABELS: Record<TrackerFilter, string> = { available: "Available", all: "All", left: "Left", done: "Done" };
  const EMPTY: Record<TrackerFilter, string> = {
    done: "Nothing checked yet. Go find something!",
    left: "Nothing left. You found it all.",
    all: "No checks in this game yet.",
    available: "Nothing reachable right now. New items will open more up.",
  };

  let overrides = $state<Record<string, boolean>>({});   // region name -> expanded, once the player has toggled it

  const ready = $derived(session.availability.kind === "ready");
  const regions = $derived(session.regions);
  const fewRegions = $derived(regions.length <= 3);
  const fewAvailable = $derived(regions.filter((r) => r.available > 0).length <= 3);
  const availableNow = $derived(regions.reduce((n, r) => n + r.available, 0));

  function expanded(r: RegionView) {
    return overrides[r.name]
      ?? ((!(r.done === r.total && r.total > 0) && fewRegions) || (r.available > 0 && fewAvailable));
  }

  function checkState(done: boolean, available: boolean) {
    return done ? "done" : available ? "available" : ready ? "not yet reachable" : "not done";
  }

  // polish-room: the "location checked" moment. Each snapshot is compared with the one before; a baseline
  // (first, after a reconnect, after a filter change) animates nothing. Up to five checks at once each get
  // their tick, sparks and exit; past five only the counts and bars move.
  const BULK = 5;
  let root = $state<HTMLElement>();
  let num = $state<HTMLElement>();
  let last: Snapshot | null = null;
  let checked = new Set<number>();   // this update's checked ids whose rows animate; read by the exit below
  let hit = new Set<string>();   // the regions those checks are in
  $effect.pre(() => {
    const next = snapshot(session);
    untrack(() => {
      const ids = checkedSince(last, next) ?? [];
      const bulk = ids.length > BULK;
      const regionsHit = new Set(ids.map((id) => last?.region.get(id) ?? next.region.get(id) ?? ""));
      hit = bulk ? new Set() : regionsHit;
      last = next;
      checked = new Set(bulk ? [] : ids);
      if (ids.length) void tick().then(() => celebrate(regionsHit, bulk));
    });
  });

  function celebrate(regionsHit: Set<string>, bulk: boolean) {
    pop(num);
    for (const name of regionsHit) {
      const row = root?.querySelector(`[data-region="${CSS.escape(name)}"]:not([data-leaving])`);
      if (!bulk) play(row?.querySelector(".flash"), [{ opacity: 0 }, { opacity: 1, offset: 0.3 }, { opacity: 0 }], { duration: SLOW * 2, easing: EASE_OUT });
      pop(row?.querySelector(".count"));
    }
    for (const id of checked) {
      const mark = root?.querySelector(`[data-check="${id}"].done:not([data-leaving]) .mark`);   // a leaving row sparked in exit()
      if (mark) burst(...centre(mark), 10, 30);
    }
  }

  /** A row (a check, or a whole region) the snapshot dropped: ticks, sparks and slides away if it was just checked. */
  function exit(node: HTMLElement) {
    const rows = [node, ...node.querySelectorAll<HTMLElement>("[data-check]")].filter((r) => checked.has(Number(r.dataset.check)));
    const region = node.dataset.region !== undefined && hit.has(node.dataset.region);
    if ((!rows.length && !region) || !ms(1)) return { duration: 0 };
    node.dataset.leaving = "";
    for (const r of rows) {
      r.classList.add("done");
      const mark = r.querySelector(".mark");
      if (mark) burst(...centre(mark), 10, 30);
    }
    // The tick draws first, then the row leaves; 340 ms in all, and nothing waits for it.
    return { delay: FAST, duration: BASE, easing: (t: number) => 1 - Math.pow(1 - t, 3), css: (t: number) => `opacity: ${t}; transform: translateX(${(1 - t) * 14}px)` };
  }

  // Rows close the gap a leaving row makes only in a moment; a filter change or a new snapshot just redraws.
  const shift = () => ({ duration: checked.size ? ms(SLOW) : 0 });
</script>

<section class="tracker" aria-labelledby="tracker-heading" bind:this={root}>
  <div class="header">
    <div class="head-card pair-tracker">
      <div class="top">
        <h1 id="tracker-heading" class="rounded">
          {#if session.finished}
            <span class="seal"><Icon name="seal" size={17} /></span> <span class="title">All {session.totalCount} checks done!</span>
          {:else}
            <span class="title"><span class="num" bind:this={num}>{session.doneCount}</span> of {session.totalCount} checks</span>
          {/if}
        </h1>
        {#if ready}<Pill text="{availableNow} available now" />{/if}
      </div>
      <div class="total"><ProgressBar done={session.doneCount} total={session.totalCount} flow /></div>
      <Segmented name="Show checks" options={ready ? ["available", "all", "done"] : ["left", "all", "done"]}
        label={(f) => LABELS[f]} selected={session.filter} onSelect={onFilter} />
      {#if session.availability.kind === "working"}
        <p class="note"><Spinner label="Working" /> Working out what's available…</p>
      {:else if session.availability.kind === "off" && session.availability.note}
        <p class="note"><Icon name="info" size={13} /> {session.availability.note}</p>
      {/if}
    </div>
  </div>
  {#if regions.length === 0}
    <p class="empty">{EMPTY[session.filter]}</p>
  {:else}
    <ul class="regions">
      {#each regions as region (region.name)}
        {@const open = expanded(region)}
        <li data-region={region.name} out:exit animate:flip={shift()}>
          <button class="plain region room-row" aria-expanded={open} onclick={() => (overrides[region.name] = !open)}>
            <span class="flash" aria-hidden="true"></span>
            <span class="region-name">
              <span class="chevron" class:open><Icon name="chevronRight" size={10} /></span>
              <span class="rounded">{region.name}</span>{#if region.available > 0}<span class="sr-only">,</span>{/if}
            </span>
            <span class="bar"><ProgressBar done={region.done} total={region.total} /></span>
            <span class="avail">{#if region.available > 0}<Pill text="{region.available} available" />{/if}</span>
            <span class="count" aria-hidden="true">{region.done} / {region.total}</span>
            <span class="sr-only">, {region.done} of {region.total} done</span>
          </button>
          {#if open}
            <ul class="checks" transition:slide={{ duration: ms(SLOW), easing: (t) => 1 - Math.pow(1 - t, 3) }}>
              {#each region.checks as check (check.id)}
                <li class="check" class:done={check.done} data-check={check.id} out:exit animate:flip={shift()}>
                  <span class="mark" aria-hidden="true">
                    <svg width="10" height="10" viewBox="0 0 16 16"><path d="M3 8.5 6.5 12 13 4.5" /></svg>
                  </span>
                  <span class="check-name">{check.name}</span>
                  {#if check.hint && !check.done}<Pill text="hinted: {check.hint}" style="hint" />{/if}
                  {#if check.available}<Pill text="available" />
                  {:else if ready && !check.done && !check.hint}<Pill text="not yet reachable" style="muted" />
                  {:else}<span class="sr-only">, {checkState(check.done, check.available)}</span>{/if}
                </li>
              {/each}
            </ul>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .tracker { flex: 1; min-width: 0; display: flex; flex-direction: column; border-left: 1px solid var(--separator); }
  /* polish-room: the headline sits in the header card; the region list below stays flat and calm. */
  .header { padding: 14px 14px 8px; }
  .head-card { display: flex; flex-direction: column; gap: 10px; }
  .top { display: flex; align-items: center; justify-content: space-between; gap: 12px; min-width: 0; }
  h1 { font-size: 20px; white-space: nowrap; display: flex; align-items: center; gap: 6px; min-width: 0; }
  .title {
    overflow: hidden; text-overflow: ellipsis;
    background: linear-gradient(90deg, #0f7a5a, #1769b8); -webkit-background-clip: text; background-clip: text; color: transparent;
  }
  :global(:root[data-appearance="dark"]) .title { background-image: linear-gradient(90deg, var(--lime), var(--cyan)); }
  @media (prefers-color-scheme: dark) {
    :global(:root:not([data-appearance="light"])) .title { background-image: linear-gradient(90deg, var(--lime), var(--cyan)); }
  }
  .num { display: inline-block; }
  .seal { color: var(--accent); display: inline-flex; }
  .total { display: flex; }
  .total :global(.bar) { height: 12px; border-radius: 6px; }
  .note { font-size: 12px; color: var(--head-muted); display: flex; align-items: center; gap: 6px; }
  .empty { flex: 1; display: grid; place-items: center; font-size: 13px; color: var(--muted); padding: 0 24px; text-align: center; }
  ul { list-style: none; margin: 0; padding: 0; }
  .regions { flex: 1; overflow-y: auto; overflow-x: hidden; }
  .region {
    position: relative; width: 100%; display: grid; align-items: center; gap: 12px; padding: 11px 18px;
    grid-template-columns: minmax(0, 3fr) minmax(48px, 2fr) 92px minmax(44px, auto);
    border-top: 1px solid var(--separator);
  }
  .region:focus-visible { outline-offset: -2px; border-radius: 0; }
  .flash { position: absolute; inset: 0; opacity: 0; pointer-events: none; background: color-mix(in srgb, var(--accent) 22%, transparent); }
  .region-name { min-width: 0; display: flex; align-items: center; gap: 6px; font-size: 13px; white-space: nowrap; }
  .region-name .rounded { overflow: hidden; text-overflow: ellipsis; }
  .chevron { display: inline-flex; color: var(--muted); transition: transform var(--dur-base) var(--ease-out); }
  .chevron.open { transform: rotate(90deg); }
  .bar { display: flex; }
  .bar :global(.bar) { height: 7px; }
  .avail { display: flex; }
  .count { font-size: 12px; color: var(--muted); font-variant-numeric: tabular-nums; text-align: right; white-space: nowrap; }
  .checks { overflow: hidden; background: color-mix(in srgb, var(--panel) 50%, var(--window)); }
  .check { display: flex; align-items: center; gap: 10px; padding: 7px 18px 7px 36px; font-size: 13px; }
  .check-name { flex: 1; min-width: 0; overflow-wrap: anywhere; transition: color var(--dur-base) var(--ease-out); }
  .check.done .check-name { color: var(--muted); text-decoration: line-through; }
  /* The checkbox fills, then draws its tick. */
  .mark {
    width: 16px; height: 16px; border-radius: 5px; border: 1.5px solid var(--muted); flex: none;
    display: grid; place-items: center;
    transition: background-color var(--dur-base) var(--ease-out), border-color var(--dur-base) var(--ease-out);
  }
  .mark svg { fill: none; stroke: var(--on-accent); stroke-width: 2.6; stroke-linecap: round; stroke-linejoin: round;
    stroke-dasharray: 14; stroke-dashoffset: 14; transition: stroke-dashoffset var(--dur-base) var(--ease-out) var(--dur-fast); }
  .check.done .mark { background: var(--accent); border-color: var(--accent); }
  .check.done .mark svg { stroke-dashoffset: 0; }
</style>
