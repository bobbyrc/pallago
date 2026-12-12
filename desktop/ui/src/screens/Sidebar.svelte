<script lang="ts">
  import type { SessionView } from "../lib/api";
  import Pill from "../lib/Pill.svelte";
  import Tile from "../lib/Tile.svelte";

  let { session, onDisconnect }: { session: SessionView; onDisconnect: () => void } = $props();

  const statusLabel = $derived(
    session.status.kind === "connected" ? "Connected"
      : session.status.kind === "connecting" ? "Connecting…"
        : session.status.kind === "reconnecting" ? "Reconnecting…" : "Not connected");
  const dot = $derived(
    session.status.kind === "connected" ? "var(--accent)"
      : session.status.kind === "connecting" || session.status.kind === "reconnecting" ? "var(--amber)" : "var(--sidebar-muted)");
</script>

<nav class="sidebar" aria-label="Game">
  <div class="game">
    <Tile size={34} radius={12} />
    <div>
      <div class="rounded name">{session.game || "Archipelago"}</div>
      {#if session.slotName}<div class="as">Playing as {session.slotName}</div>{/if}
    </div>
  </div>
  <div class="tracker" aria-current="page">
    <span>Tracker</span>
    <span class="sr-only">, {session.doneCount} of {session.totalCount} done</span>
    <span aria-hidden="true"><Pill text="{session.doneCount} / {session.totalCount}" style="onDark" /></span>
  </div>
  <div class="spacer"></div>
  <div class="status" role="status">
    <div class="state"><span class="dot" style:background={dot}></span>{statusLabel}</div>
    <button class="plain disconnect" onclick={onDisconnect}>Disconnect</button>
  </div>
</nav>

<style>
  .sidebar {
    flex: none; width: 196px; padding: 14px 10px; display: flex; flex-direction: column; gap: 2px;
    background: var(--sidebar); color: var(--sidebar-text);
  }
  .game { display: flex; align-items: center; gap: 10px; padding: 0 8px 14px; }
  .name { font-size: 13px; }
  .as { font-size: 11px; color: var(--sidebar-muted); margin-top: 1px; }
  .tracker {
    display: flex; align-items: center; justify-content: space-between; padding: 7px 10px; border-radius: 12px;
    background: var(--sidebar-selection); font-size: 13px; font-weight: 600;
  }
  .spacer { flex: 1; min-height: 120px; }
  .status {
    font-size: 12px; padding: 10px; border-radius: 12px; background: var(--status-card);
    border: 1px solid var(--status-border); display: flex; flex-direction: column; gap: 4px;
  }
  .state { display: flex; align-items: center; gap: 6px; }
  .dot { width: 8px; height: 8px; border-radius: 50%; }
  .disconnect { font-size: 11px; color: var(--sidebar-muted); align-self: flex-start; }
  .disconnect:focus-visible { outline-color: var(--sidebar-text); }
</style>
