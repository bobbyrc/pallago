<script lang="ts">
  import type { RegionView, SessionView, TrackerFilter } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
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
</script>

<section class="tracker" aria-labelledby="tracker-heading">
  <div class="header">
    <div class="top">
      <h1 id="tracker-heading" class="rounded">
        {#if session.finished}
          <span class="seal"><Icon name="seal" size={17} /></span> All {session.totalCount} checks done!
        {:else}
          {session.doneCount} of {session.totalCount} checks
        {/if}
      </h1>
      <ProgressBar done={session.doneCount} total={session.totalCount} />
      {#if ready}<Pill text="{availableNow} available now" />{/if}
    </div>
    <Segmented name="Show checks" options={ready ? ["available", "all", "done"] : ["left", "all", "done"]}
      label={(f) => LABELS[f]} selected={session.filter} onSelect={onFilter} />
    {#if session.availability.kind === "working"}
      <p class="note"><Spinner label="Working" /> Working out what's available…</p>
    {:else if session.availability.kind === "off" && session.availability.note}
      <p class="note"><Icon name="info" size={13} /> {session.availability.note}</p>
    {/if}
  </div>
  {#if regions.length === 0}
    <p class="empty">{EMPTY[session.filter]}</p>
  {:else}
    <ul class="regions">
      {#each regions as region (region.name)}
        {@const open = expanded(region)}
        <li>
          <button class="plain region" aria-expanded={open} onclick={() => (overrides[region.name] = !open)}>
            <span class="region-name">
              <Icon name={open ? "chevronDown" : "chevronRight"} size={10} />
              <span class="rounded">{region.name}</span>{#if region.available > 0}<span class="sr-only">,</span>{/if}
            </span>
            <ProgressBar done={region.done} total={region.total} />
            {#if region.available > 0}<Pill text="{region.available} available" />{/if}
            <span class="count" aria-hidden="true">{region.done} / {region.total}</span>
            <span class="sr-only">, {region.done} of {region.total} done</span>
          </button>
          {#if open}
            <ul class="checks">
              {#each region.checks as check (check.id)}
                <li class="check" class:done={check.done}>
                  <span class="mark" class:done={check.done} aria-hidden="true">{#if check.done}<Icon name="check" size={10} />{/if}</span>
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
  .header { padding: 16px 18px; display: flex; flex-direction: column; gap: 12px; border-bottom: 1px solid var(--separator); }
  .top { display: flex; align-items: center; gap: 14px; }
  h1 { font-size: 17px; white-space: nowrap; display: flex; align-items: center; gap: 6px; }
  .seal { color: var(--accent); display: inline-flex; }
  .note { font-size: 12px; color: var(--muted); display: flex; align-items: center; gap: 6px; }
  .empty { flex: 1; display: grid; place-items: center; font-size: 13px; color: var(--muted); }
  ul { list-style: none; margin: 0; padding: 0; }
  .regions { flex: 1; overflow-y: auto; }
  .region {
    width: 100%; display: flex; align-items: center; gap: 12px; padding: 11px 16px;
    border-bottom: 1px solid var(--separator);
  }
  .region:focus-visible { outline-offset: -2px; border-radius: 0; }
  .region-name { flex: none; width: 150px; display: flex; align-items: center; gap: 6px; font-size: 13px; overflow: hidden; white-space: nowrap; }
  .region-name .rounded { overflow: hidden; text-overflow: ellipsis; }
  .count { font-size: 11px; color: var(--muted); font-variant-numeric: tabular-nums; flex: none; }
  .check { display: flex; align-items: center; gap: 10px; padding: 7px 16px 7px 36px; font-size: 13px; }
  .check-name { flex: 1; }
  .check.done .check-name { color: var(--muted); text-decoration: line-through; }
  .mark {
    width: 15px; height: 15px; border-radius: 50%; border: 1.5px solid var(--muted); flex: none;
    display: grid; place-items: center; color: var(--on-accent);
  }
  .mark.done { background: var(--accent); border-color: var(--accent); }
</style>
