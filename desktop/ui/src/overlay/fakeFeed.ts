// A stand-in for Pallago's feed (`feed=fake`), for the screens in a browser, the component and
// Playwright tests, and the Overlay screen's previews outside the app. It mirrors Preview's script
// in `overlay.rs`, and plays it again when the fake backend's Preview button says so.
import type { Feed } from "./feed.svelte";
import type { FeedItem, FeedSnapshot, ItemKind } from "./types";

/** The channel the fake backend's Preview and Show recap talk to fake widget pages on. */
export const FAKE_OVERLAY_CHANNEL = "pallago-overlay-fake";

const NAMES = ["You", "Mara", "Alex", "Sam", "Jun"];
const GAMES = ["Ocarina of Time", "A Link to the Past", "Pokemon Emerald", "Super Metroid", "Hollow Knight"];

export function sampleRoom(now: number): FeedSnapshot {
  return {
    connected: true, ownSlot: 1, recap: true, preview: false,
    players: NAMES.map((name, i) => ({
      slot: i + 1, name, game: GAMES[i], finished: i === 4, own: i === 0, sent: [12, 9, 15, 4, 20][i], active: [6, 6, 2, 5, 5][i],
    })),
    stuck: {
      kind: "stuck", sinceMs: now - 252_000,
      waitingOn: [
        { item: "Hookshot", holder: "Mara", location: "Kakariko Well" },
        { item: "Bow", holder: "Alex", location: "Route 104" },
      ],
    },
    stats: {
      checksAtStart: 48, checksNow: 112, total: 273, bestGift: { item: "Hookshot", from: "Mara" },
      longestStuckMs: 1_380_000, topSender: { name: "Mara", count: 14 }, sentOut: 12,
    },
  };
}

let nextId = 1;
function item(sender: number, receiver: number, name: string, kind: ItemKind, location: string): FeedItem {
  const role = sender === 1 && receiver === 1 ? "both" : sender === 1 ? "sender" : receiver === 1 ? "receiver" : "neither";
  return {
    id: nextId++, sender, receiver, senderName: NAMES[sender - 1], receiverName: NAMES[receiver - 1],
    item: name, kind, location, role, preview: true,
  };
}

/** Preview's items, each after the wait before it, in ms. */
export const previewItems = (): [number, () => FeedItem][] => [
  [800, () => item(2, 1, "Hookshot", "progression", "Kakariko Well")],
  [1500, () => item(1, 3, "Bomb Bag", "useful", "Deku Tree - Slingshot Chest")],
  [1500, () => item(4, 1, "Rupees (5)", "filler", "Brinstar - Missile")],
  [1500, () => item(3, 1, "Ice Trap", "trap", "Petalburg Woods - Item")],
  [1500, () => item(5, 4, "Morph Ball", "progression", "King's Pass")],
  [1500, () => item(1, 1, "Small Key", "useful", "Forest Temple - Map Chest")],
];

const send = (feed: Feed, name: string, data: object) => feed.apply(name, { v: 1, ...data });

/** The sample room at once, a few items straight after it (so cards and voyages are on screen), and Preview on request. */
export function connectFakeFeed(feed: Feed, now = Date.now) {
  const timers = new Set<ReturnType<typeof setTimeout>>();
  const later = (ms: number, f: () => void) => {
    const t = setTimeout(() => { timers.delete(t); f(); }, ms);
    timers.add(t);
  };
  send(feed, "snapshot", sampleRoom(now()));
  for (const [, make] of previewItems().slice(0, 4)) send(feed, "item", make());
  send(feed, "item", previewItems()[4][1]());

  const play = () => {
    let at = 0;
    for (const [wait, make] of previewItems()) {
      at += wait;
      later(at, () => send(feed, "item", make()));
    }
  };
  const channel = typeof BroadcastChannel === "undefined" ? null : new BroadcastChannel(FAKE_OVERLAY_CHANNEL);
  if (channel) {
    channel.onmessage = (e: MessageEvent<{ kind: string; visible?: boolean }>) => {
      if (e.data.kind === "preview") play();
      if (e.data.kind === "recap") send(feed, "recap", { visible: e.data.visible });
    };
  }
  return () => {
    channel?.close();
    for (const t of timers) clearTimeout(t);
  };
}
