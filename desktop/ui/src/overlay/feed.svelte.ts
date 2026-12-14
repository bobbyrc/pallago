// The live feed, theme-independent: the state the latest events describe, and each item event.
import type { FeedItem, FeedPlayer, FeedSnapshot, FeedStats, FeedStuck } from "./types";

export const FEED_VERSION = 1;
const EVENTS = ["snapshot", "item", "players", "stuck", "stats", "recap"] as const;

export class Feed {
  /** A snapshot has arrived. */
  live = $state(false);
  connected = $state(false);
  ownSlot = $state(0);
  players = $state<FeedPlayer[]>([]);
  stuck = $state<FeedStuck | null>(null);
  stats = $state<FeedStats | null>(null);
  recap = $state(false);
  preview = $state(false);
  private itemHandlers = new Set<(item: FeedItem) => void>();
  private snapshotHandlers = new Set<() => void>();

  /** Called for each item event; returns an unsubscribe function. */
  onItem(handler: (item: FeedItem) => void) {
    this.itemHandlers.add(handler);
    return () => this.itemHandlers.delete(handler);
  }

  /** Called after each snapshot, which replaces the room: pages drop what earlier items left on screen. */
  onSnapshot(handler: () => void) {
    this.snapshotHandlers.add(handler);
    return () => this.snapshotHandlers.delete(handler);
  }

  /** Applies one event as the server named it. Payloads of another version are ignored. */
  apply(name: string, data: { v?: number } & Record<string, unknown>) {
    if (data.v !== FEED_VERSION) return;
    switch (name) {
      case "snapshot": {
        const s = data as unknown as FeedSnapshot;
        Object.assign(this, {
          live: true, connected: s.connected, ownSlot: s.ownSlot, players: s.players,
          stuck: s.stuck, stats: s.stats, recap: s.recap, preview: s.preview,
        });
        for (const h of this.snapshotHandlers) h();
        break;
      }
      case "item":
        for (const h of this.itemHandlers) h(data as unknown as FeedItem);
        break;
      case "players":
        this.players = data.players as FeedPlayer[];
        break;
      case "stuck":
        this.stuck = data as unknown as FeedStuck;
        break;
      case "stats":
        this.stats = data as unknown as FeedStats;
        break;
      case "recap":
        this.recap = data.visible as boolean;
        break;
    }
  }
}

/** Reads Pallago's `/feed`; the browser reopens it on its own. Returns a function that closes it. */
export function connectFeed(feed: Feed, url = "/feed") {
  const source = new EventSource(url);
  for (const name of EVENTS) {
    source.addEventListener(name, (e) => feed.apply(name, JSON.parse((e as MessageEvent).data)));
  }
  return () => source.close();
}
