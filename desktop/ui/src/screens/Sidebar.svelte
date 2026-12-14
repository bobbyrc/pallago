<script lang="ts">
  import type { SessionView } from "../lib/api";
  import Pill from "../lib/Pill.svelte";
  import Tile from "../lib/Tile.svelte";
  import type { Destination, Section } from "../lib/routing";

  let { session, section, unread, onSection, onDisconnect, onOpen }: {
    session: SessionView; section: Section; unread: number; onSection: (s: Section) => void; onDisconnect: () => void;
    // twitch-screen: opens a stream screen over the tracker.
    onOpen: (d: Destination) => void;
  } = $props();

  const itemCount = $derived(session.items.reduce((n, i) => n + i.count, 0));
  const openHints = $derived(session.hints.filter((h) => !h.found).length);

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
  <button class="plain entry" class:on={section === "tracker"} aria-current={section === "tracker" ? "page" : undefined}
    onclick={() => onSection("tracker")}>
    <span>Tracker</span>
    <span class="sr-only">, {session.doneCount} of {session.totalCount} done</span>
    <span aria-hidden="true"><Pill text="{session.doneCount} / {session.totalCount}" style="onDark" /></span>
  </button>
  <button class="plain entry" class:on={section === "items"} aria-current={section === "items" ? "page" : undefined}
    onclick={() => onSection("items")}>
    <span>Items</span><span class="sr-only">, {itemCount} received</span>
    <span class="badge" aria-hidden="true">{itemCount}</span>
  </button>
  <button class="plain entry" class:on={section === "hints"} aria-current={section === "hints" ? "page" : undefined}
    onclick={() => onSection("hints")}>
    <span>Hints</span><span class="sr-only">, {openHints} not found</span>
    <span class="badge" aria-hidden="true">{openHints}</span>
  </button>
  <button class="plain entry" class:on={section === "chat"} aria-current={section === "chat" ? "page" : undefined}
    onclick={() => onSection("chat")}>
    <span>Chat</span>
    {#if unread > 0}
      <span class="sr-only">, {unread} unread</span>
      <span class="badge" aria-hidden="true"><span class="unread"></span>{unread}</span>
    {/if}
  </button>
  <div class="spacer"></div>
  <!-- twitch-screen: the stream screens, reachable while in a room on every OS. -->
  <div class="group" role="group" aria-labelledby="stream-group">
    <div class="group-label" id="stream-group">Stream</div>
    <button class="plain entry" onclick={() => onOpen({ kind: "overlay" })}>Stream overlay</button>
    <button class="plain entry" onclick={() => onOpen({ kind: "twitch" })}>Twitch</button>
  </div>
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
  .entry {
    display: flex; align-items: center; justify-content: space-between; padding: 7px 10px; border-radius: 12px;
    font-size: 13px; color: var(--sidebar-text);
  }
  .entry.on { background: var(--sidebar-selection); font-weight: 600; }
  .entry:focus-visible { outline-color: var(--sidebar-text); }
  .badge { display: inline-flex; align-items: center; gap: 5px; font-size: 11px; color: var(--sidebar-muted); font-variant-numeric: tabular-nums; }
  .on .badge { color: var(--sidebar-text); }
  .unread { width: 7px; height: 7px; border-radius: 50%; background: var(--sidebar-muted); }
  .spacer { flex: 1; min-height: 120px; }
  /* twitch-screen: */
  .group { display: flex; flex-direction: column; gap: 2px; padding-bottom: 10px; }
  .group-label { padding: 0 10px 4px; font-size: 11px; color: var(--sidebar-muted); }
  .status {
    font-size: 12px; padding: 10px; border-radius: 12px; background: var(--status-card);
    border: 1px solid var(--status-border); display: flex; flex-direction: column; gap: 4px;
  }
  .state { display: flex; align-items: center; gap: 6px; }
  .dot { width: 8px; height: 8px; border-radius: 50%; }
  .disconnect { font-size: 11px; color: var(--sidebar-muted); align-self: flex-start; }
  .disconnect:focus-visible { outline-color: var(--sidebar-text); }
</style>
