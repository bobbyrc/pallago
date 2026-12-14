// The multiworld map, theme-independent: which players are on it, and the voyages and pulses
// item events start.
import type { FeedItem, FeedPlayer, FeedStats, MapNode, Voyage } from "./types";

/** How long an item travels between two nodes, and how long a node pulses. */
export const VOYAGE_MS = 3000;
export const PULSE_MS = 1500;

/** The streamer, then the most recently active others, up to `max` in all; shown by slot. */
export function mapNodes(players: FeedPlayer[], max: number, stats: FeedStats | null, pulsing: Set<number>) {
  const own = players.filter((p) => p.own);
  const others = players
    .filter((p) => !p.own)
    .sort((a, b) => b.active - a.active || a.slot - b.slot)
    .slice(0, Math.max(0, max - own.length))
    .sort((a, b) => a.slot - b.slot);
  const percent = stats && stats.total > 0 ? Math.round((stats.checksNow / stats.total) * 100) : null;
  const nodes: MapNode[] = [...own, ...others].map((p) => ({
    slot: p.slot, name: p.name, game: p.game, finished: p.finished, own: p.own, sent: p.sent,
    percent: p.own ? percent : null,
    pulse: pulsing.has(p.slot),
  }));
  return { nodes, more: players.length - nodes.length };
}

/** An item between two players travels; one the streamer found in their own world pulses their node. */
export function voyageOf(item: FeedItem): Voyage | null {
  if (item.sender === item.receiver) return null;
  return { id: item.id, from: item.sender, to: item.receiver, item: item.item, kind: item.kind };
}

/** Only voyages whose both ends are on the map. */
export const onMap = (voyages: Voyage[], nodes: MapNode[]) =>
  voyages.filter((v) => nodes.some((n) => n.slot === v.from) && nodes.some((n) => n.slot === v.to));
