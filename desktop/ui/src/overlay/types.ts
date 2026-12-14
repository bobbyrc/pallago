// The overlay's types: the feed as Pallago sends it (docs/overlay-feed.md), and the props each
// theme's widget components receive. A theme gets only these props; it never reads the feed.

// ---------- The feed ----------

export type ItemKind = "progression" | "useful" | "filler" | "trap";

/** The streamer's part in an item event; "both" means they found their own item. */
export type Role = "sender" | "receiver" | "both" | "neither";

export interface FeedPlayer {
  slot: number;
  name: string;
  game: string;
  /** Reached their goal. */
  finished: boolean;
  /** The streamer's own slot. */
  own: boolean;
  /** Items they sent this session. */
  sent: number;
  /** Rises with each item event they took part in; 0 for none this session. */
  active: number;
}

export interface FeedItem {
  id: number;
  sender: number;
  senderName: string;
  receiver: number;
  receiverName: string;
  /** Named in the receiver's game. */
  item: string;
  kind: ItemKind;
  /** Where it was found, named in the sender's game. */
  location: string;
  role: Role;
  /** A fake event from Preview. */
  preview: boolean;
}

export interface WaitingOn {
  item: string;
  /** The player whose world holds it. */
  holder: string;
  location: string;
}

export type FeedStuck =
  /** Not in a room, or the tracker can't tell what is reachable: checks only. */
  | { kind: "unknown"; done: number; total: number }
  | { kind: "moving"; inLogic: number }
  /** No unchecked location reachable since `sinceMs` (Unix ms). */
  | { kind: "stuck"; sinceMs: number; waitingOn: WaitingOn[] }
  | { kind: "finished" };

export interface FeedStats {
  /** null until the session has connected. */
  checksAtStart: number | null;
  checksNow: number;
  total: number;
  /** The most recent progression item received from another player. */
  bestGift: { item: string; from: string } | null;
  /** The longest finished stuck stretch; null while availability has never been known. */
  longestStuckMs: number | null;
  topSender: { name: string; count: number } | null;
  /** Items the streamer sent to others. */
  sentOut: number;
}

export interface FeedSnapshot {
  connected: boolean;
  ownSlot: number;
  players: FeedPlayer[];
  stuck: FeedStuck;
  stats: FeedStats;
  recap: boolean;
  /** Preview's fake room. */
  preview: boolean;
}

// ---------- Widget props: everything a theme component receives ----------

export type Widget = "cards" | "map" | "stuck" | "recap";

/** Every widget's props carry this. */
export interface Common {
  /** False for "reduce motion" (the OS setting or `motion=off`): no travelling animation, events still appear. */
  motion: boolean;
}

/** received: from another player; sent: to another player; found: the streamer's own item in their own world. */
export type CardRole = "received" | "sent" | "found";

export interface Card {
  id: number;
  item: string;
  kind: ItemKind;
  role: CardRole;
  /** Who sent it (received), who gets it (sent), or the streamer (found). */
  otherPlayer: string;
  /** That player's game; "" when unknown. */
  otherGame: string;
  location: string;
}

export interface CardsProps extends Common {
  /** The cards on screen, oldest first; each stays for the streamer's chosen seconds. */
  cards: Card[];
}

export interface MapNode {
  slot: number;
  name: string;
  game: string;
  finished: boolean;
  own: boolean;
  /** Checks done, 0 to 100, for the streamer's own node only; Archipelago doesn't tell others' progress. */
  percent: number | null;
  /** Items sent this session. */
  sent: number;
  /** True for a moment when the streamer found their own item. */
  pulse: boolean;
}

/** An item on its way between two nodes on the map, for a few seconds. */
export interface Voyage {
  id: number;
  from: number;
  to: number;
  item: string;
  kind: ItemKind;
}

export interface MapProps extends Common {
  /** The streamer first, then others by slot; at most the streamer's chosen number. */
  nodes: MapNode[];
  /** Players left off the map ("+N more"). */
  more: number;
  /** Items travelling now, between nodes that are on the map. */
  voyages: Voyage[];
  /** The latest progression item sent in the room. */
  latest: { item: string; sender: string; receiver: string } | null;
}

export type StuckState =
  /** Not in a room: show nothing. */
  | { kind: "hidden" }
  /** The tracker can't tell what is reachable in this game: checks only, never "stuck". */
  | { kind: "unknown"; done: number; total: number }
  | { kind: "moving"; inLogic: number }
  /** `elapsed` is formatted, like "4:12"; at most two hinted items. */
  | { kind: "stuck"; elapsed: string; elapsedMs: number; waitingOn: WaitingOn[] }
  | { kind: "finished" };

export interface StuckProps extends Common {
  state: StuckState;
}

/** Each line is null when it has nothing to say; leave it out. */
export interface RecapProps extends Common {
  visible: boolean;
  checks: { start: number; now: number; total: number } | null;
  bestGift: { item: string; from: string } | null;
  /** Formatted, like "23:00". */
  longestStuck: string | null;
  topSender: { name: string; count: number } | null;
  sentOut: number | null;
}
