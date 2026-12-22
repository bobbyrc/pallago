<script lang="ts">
  import type { SavedGame, SessionView } from "../lib/api";
  import Icon from "../lib/Icon.svelte";
  import Pill from "../lib/Pill.svelte";
  import Tile from "../lib/Tile.svelte";
  import type { Destination, Section } from "../lib/routing";

  let { session, run, section, unread, onSection, onDisconnect, onOpen, onHome, onLaunch }: {
    session: SessionView; run: SavedGame | null; section: Section; unread: number; onSection: (s: Section) => void; onDisconnect: () => void;
    // twitch-screen: opens a stream screen over the tracker.
    onOpen: (d: Destination) => void;
    onHome: () => void;                 // back to the Runs and games pages, still connected
    onLaunch: (id: string) => void;     // the live run is connected but its game is closed: Starting launches it
  } = $props();

  // The live connection's saved run names the game; the second line says which game and slot.
  const asText = $derived(run ? `${run.game} · as ${session.slotName}` : session.slotName ? `Playing as ${session.slotName}` : "");

  const itemCount = $derived(session.items.reduce((n, i) => n + i.count, 0));
  const openHints = $derived(session.hints.filter((h) => !h.found).length);

  const statusLabel = $derived(
    session.status.kind === "connected" ? "Connected"
      : session.status.kind === "connecting" ? "Connecting…"
        : session.status.kind === "reconnecting" ? "Reconnecting…" : "Not connected");
  const dot = $derived(
    session.status.kind === "connected" ? "var(--accent)"
      : session.status.kind === "connecting" || session.status.kind === "reconnecting" ? "var(--amber)" : "var(--sidebar-muted)");
  // polish-room: the sliding highlight sits behind the selected section's row; rows are all one height.
  const selected = $derived((["tracker", "items", "hints", "chat"] as Section[]).indexOf(section));
</script>

<nav class="sidebar" aria-label="Game">
  <button class="plain home" onclick={onHome}><Icon name="chevronLeft" size={12} /> Runs and games</button>
  <div class="game">
    <span class="glow"><Tile size={34} radius={12} /></span>
    <div class="who">
      <div class="rounded name" title={run?.title ?? (session.game || "Archipelago")}>{run?.title ?? (session.game || "Archipelago")}</div>
      {#if run}
        <!-- The game takes its ellipsis; "as Robin" moves to a line of its own when the two do not fit. -->
        <div class="as as-run" title={asText}><span class="as-game"><span class="as-name">{run.game}</span><span class="as-sep">{" "}·</span></span> <span class="as-slot">as {session.slotName}</span></div>
      {:else if asText}
        <div class="as" title={asText}>{asText}</div>
      {/if}
    </div>
  </div>
  <div class="sections">
    {#if selected >= 0}<span class="thumb" aria-hidden="true" style:--i={selected}></span>{/if}
    <button class="plain entry pair-tracker" class:on={section === "tracker"} aria-current={section === "tracker" ? "page" : undefined}
      onclick={() => onSection("tracker")}>
      <span class="entry-label"><Tile size={22} radius={7}><Icon name="check" size={12} /></Tile><span>Tracker</span></span>
      <span class="sr-only">, {session.doneCount} of {session.totalCount} done</span>
      <span aria-hidden="true"><Pill text="{session.doneCount} / {session.totalCount}" style="onDark" /></span>
    </button>
    <button class="plain entry pair-items" class:on={section === "items"} aria-current={section === "items" ? "page" : undefined}
      onclick={() => onSection("items")}>
      <span class="entry-label"><Tile size={22} radius={7}><Icon name="star" size={12} /></Tile><span>Items</span></span><span class="sr-only">, {itemCount} received</span>
      <span class="badge" aria-hidden="true">{itemCount}</span>
    </button>
    <button class="plain entry pair-hints" class:on={section === "hints"} aria-current={section === "hints" ? "page" : undefined}
      onclick={() => onSection("hints")}>
      <span class="entry-label"><Tile size={22} radius={7}><Icon name="question" size={12} /></Tile><span>Hints</span></span><span class="sr-only">, {openHints} not found</span>
      <span class="badge" aria-hidden="true">{openHints}</span>
    </button>
    <button class="plain entry pair-chat" class:on={section === "chat"} aria-current={section === "chat" ? "page" : undefined}
      onclick={() => onSection("chat")}>
      <span class="entry-label"><Tile size={22} radius={7}><Icon name="envelope" size={12} /></Tile><span>Chat</span></span>
      {#if unread > 0}
        <span class="sr-only">, {unread} unread</span>
        <span class="badge" aria-hidden="true"><span class="unread"></span>{unread}</span>
      {/if}
    </button>
  </div>
  <div class="spacer"></div>
  <!-- twitch-screen: the stream screens, reachable while in a room on every OS. -->
  <div class="group" role="group" aria-labelledby="stream-group">
    <div class="group-label" id="stream-group">Stream</div>
    <button class="plain entry pair-overlay" onclick={() => onOpen({ kind: "overlay" })}>
      <span class="entry-label"><Tile size={22} radius={7}><Icon name="broadcast" size={12} /></Tile><span>Stream overlay</span></span>
    </button>
    <button class="plain entry pair-twitch" onclick={() => onOpen({ kind: "twitch" })}>
      <span class="entry-label"><Tile size={22} radius={7}><Icon name="bars" size={11} /></Tile><span>Twitch</span></span>
    </button>
  </div>
  <div class="status" role="status">
    <div class="state"><span class="dot" class:live={session.status.kind === "connected"} style:background={dot}></span>{statusLabel}</div>
    {#if run && !run.running && !run.starting}<button class="plain launch" onclick={() => onLaunch(run.id)}>Launch game</button>{/if}
    <button class="plain disconnect" onclick={onDisconnect}>Disconnect</button>
  </div>
</nav>

<style>
  /* polish-room: a deep green-to-blue gradient with one slow glow drifting near the bottom. */
  .sidebar {
    position: relative; overflow: hidden; isolation: isolate;
    flex: none; width: 196px; padding: 14px 10px; display: flex; flex-direction: column; gap: 2px;
    background: linear-gradient(170deg, var(--sidebar), color-mix(in srgb, var(--sidebar) 90%, var(--cyan)) 55%,
      color-mix(in srgb, var(--sidebar) 84%, var(--blue)));
    color: var(--sidebar-text);
  }
  .sidebar::before {
    content: ""; position: absolute; z-index: -1; width: 300px; height: 300px; left: -150px; bottom: -150px; border-radius: 50%;
    background: radial-gradient(closest-side, color-mix(in srgb, var(--cyan) 14%, transparent), transparent);
    animation: drift 14s ease-in-out infinite alternate; pointer-events: none;
  }
  @keyframes drift { to { transform: translate(60px, -90px); } }
  .home {
    display: flex; align-items: center; gap: 6px; box-sizing: border-box; width: 100%; height: 32px; margin-bottom: 10px; padding: 0 10px;
    border: 1px solid var(--status-border); border-radius: 10px; font-size: 12.5px; font-weight: 600; color: var(--sidebar-text);
    transition: background-color var(--dur-base) var(--ease-out);
  }
  .home:hover { background: color-mix(in srgb, var(--sidebar-text) 7%, transparent); }
  .home:focus-visible { outline: 2px solid var(--sidebar-text); outline-offset: 2px; }
  .game { display: flex; align-items: center; gap: 10px; padding: 0 8px 14px; }
  .who { min-width: 0; }
  /* A long game name takes two lines at most, so the status card always fits at the window's minimum height. */
  .name { font-size: 13px; overflow: hidden; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow-wrap: anywhere; }
  .as-run { display: flex; flex-wrap: wrap; column-gap: 3px; }
  .as-game { display: flex; min-width: 0; max-width: 100%; }
  .as-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .as-sep { flex: none; white-space: pre; }
  .as-slot { max-width: 100%; overflow: hidden; text-overflow: ellipsis; }
  .as { font-size: 11px; color: var(--sidebar-muted); margin-top: 1px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  /* The game's chip glows slowly: a fixed shadow whose opacity breathes, so only opacity animates. */
  .glow { position: relative; display: inline-flex; flex: none; }
  .glow::after {
    content: ""; position: absolute; inset: 0; border-radius: 12px; opacity: 0; pointer-events: none;
    box-shadow: 0 0 0 4px color-mix(in srgb, var(--tile-top) 18%, transparent), 0 6px 18px color-mix(in srgb, var(--tile-top) 50%, transparent);
    animation: breathe 3s ease-in-out infinite;
  }
  @keyframes breathe { 50% { opacity: 1; } }
  .sections { position: relative; display: flex; flex-direction: column; gap: 2px; }
  .thumb {
    position: absolute; left: 0; right: 0; top: 0; height: 36px; border-radius: 10px; pointer-events: none;
    /* The cyan sits under the label, not the count pill, whose own tint leaves no room for it. */
    background: linear-gradient(90deg, color-mix(in srgb, var(--cyan) 16%, var(--sidebar-selection)), var(--sidebar-selection) 70%);
    box-shadow: inset 3px 0 0 var(--lime), 0 4px 14px rgb(0 0 0 / 0.25);
    transform: translateY(calc(var(--i) * 38px));
    transition: transform var(--dur-slow) var(--ease-spring);
  }
  .entry {
    position: relative; height: 36px; display: flex; align-items: center; justify-content: space-between; gap: 8px; padding: 0 10px;
    border-radius: 10px; font-size: 13px; color: var(--sidebar-text);
    transition: background-color var(--dur-base) var(--ease-out), transform var(--dur-fast) var(--ease-out);
  }
  .entry:hover:not(.on) { background: color-mix(in srgb, var(--sidebar-text) 7%, transparent); }
  .entry.on { font-weight: 600; }
  .entry:focus-visible { outline-color: var(--sidebar-text); }
  .entry-label { display: flex; align-items: center; gap: 9px; min-width: 0; white-space: nowrap; }
  .entry :global(.tile) { box-shadow: 0 3px 8px color-mix(in srgb, var(--c) 45%, transparent); }
  .entry:hover :global(.tile), .entry.on :global(.tile) { transform: rotate(-10deg) scale(1.15); }
  .badge { display: inline-flex; align-items: center; gap: 5px; font-size: 11px; color: var(--sidebar-muted); font-variant-numeric: tabular-nums; }
  .on .badge { color: var(--sidebar-text); }
  .unread { width: 7px; height: 7px; border-radius: 50%; background: var(--sidebar-muted); }
  .spacer { flex: 1; min-height: 16px; }
  /* twitch-screen: */
  .group { display: flex; flex-direction: column; gap: 2px; padding-bottom: 10px; }
  .group-label { padding: 0 10px 4px; font-size: 11px; color: var(--sidebar-muted); }
  .status {
    font-size: 12px; padding: 10px; border-radius: 12px; display: flex; flex-direction: column; gap: 4px;
    background: linear-gradient(135deg, color-mix(in srgb, var(--accent) 14%, transparent), color-mix(in srgb, var(--cyan) 8%, transparent)), var(--status-card);
    border: 1px solid color-mix(in srgb, var(--accent) 30%, var(--status-border));
  }
  .state { display: flex; align-items: center; gap: 6px; }
  .dot { position: relative; width: 8px; height: 8px; border-radius: 50%; flex: none; }
  /* The connected dot's ping: a ring that grows and fades. */
  .dot.live::after {
    content: ""; position: absolute; inset: 0; border-radius: 50%; border: 2px solid var(--accent); opacity: 0;
    animation: ping 2.4s var(--ease-out) infinite;
  }
  @keyframes ping { 0% { transform: scale(1); opacity: 0.7; } 70%, 100% { transform: scale(2.6); opacity: 0; } }
  /* A step lighter than --sidebar-muted: the status card's tint would take it under 4.5:1. */
  .disconnect { font-size: 11px; color: color-mix(in srgb, var(--sidebar-muted) 70%, var(--sidebar-text)); align-self: flex-start; transition: color var(--dur-base) var(--ease-out), transform var(--dur-fast) var(--ease-out); }
  .disconnect:hover { color: var(--sidebar-text); }
  .disconnect:focus-visible { outline-color: var(--sidebar-text); }
  .launch {
    display: block; box-sizing: border-box; width: 100%; height: 28px; padding: 0 10px; text-align: center;
    margin: 4px 0; border: 1px solid color-mix(in srgb, var(--sidebar-text) 35%, transparent); border-radius: 8px; font-size: 12px; font-weight: 600; color: var(--sidebar-text);
    transition: background-color var(--dur-base) var(--ease-out);
  }
  .launch:hover { background: color-mix(in srgb, var(--sidebar-text) 7%, transparent); }
  .launch:focus-visible { outline: 2px solid var(--sidebar-text); outline-offset: 2px; }
</style>
