// Item cards, theme-independent: which item events become cards, and the queue that shows at
// most `max` at once, each for `seconds`.
import type { Card, FeedItem, FeedPlayer } from "./types";

/** More waiting than this, and the oldest filler cards are dropped. */
export const QUEUE_LIMIT = 10;

export interface CardChoices {
  /** Show filler items. */
  filler: boolean;
  /** Show items the streamer sends. */
  sent: boolean;
}

/** The card for an item event, or null when it isn't the streamer's or the options hide it. */
export function toCard(item: FeedItem, players: FeedPlayer[], choices: CardChoices): Card | null {
  if (item.role === "neither") return null;
  if (item.role === "sender" && !choices.sent) return null;
  if (item.kind === "filler" && !choices.filler) return null;
  const role = item.role === "receiver" ? "received" : item.role === "sender" ? "sent" : "found";
  const other = role === "sent" ? item.receiver : item.sender;
  return {
    id: item.id,
    item: item.item,
    kind: item.kind,
    role,
    otherPlayer: role === "sent" ? item.receiverName : item.senderName,
    otherGame: players.find((p) => p.slot === other)?.game ?? "",
    location: item.location,
  };
}

type Timers = { set: (f: () => void, ms: number) => unknown; clear: (t: unknown) => void };
const realTimers: Timers = {
  set: (f, ms) => setTimeout(f, ms),
  clear: (t) => clearTimeout(t as ReturnType<typeof setTimeout>),
};

export class CardQueue {
  /** On screen, oldest first. */
  visible: Card[] = [];
  /** Waiting for room, oldest first. */
  waiting: Card[] = [];
  private timers = new Set<unknown>();

  constructor(
    private limits: { max: number; seconds: number },
    private onChange: (visible: Card[]) => void,
    private clock: Timers = realTimers,
  ) {}

  push(card: Card) {
    if (this.visible.length < this.limits.max) {
      this.show(card);
      return;
    }
    this.waiting.push(card);
    while (this.waiting.length > QUEUE_LIMIT) {
      const filler = this.waiting.findIndex((c) => c.kind === "filler");
      if (filler < 0) break;
      this.waiting.splice(filler, 1);
    }
  }

  dispose() {
    for (const t of this.timers) this.clock.clear(t);
    this.timers.clear();
  }

  /** Takes every card off screen and out of the queue. */
  clear() {
    this.dispose();
    this.waiting = [];
    this.visible = [];
    this.onChange(this.visible);
  }

  private show(card: Card) {
    this.visible = [...this.visible, card];
    const t = this.clock.set(() => {
      this.timers.delete(t);
      this.visible = this.visible.filter((c) => c.id !== card.id);
      const next = this.waiting.shift();
      if (next) this.show(next);
      else this.onChange(this.visible);
    }, this.limits.seconds * 1000);
    this.timers.add(t);
    this.onChange(this.visible);
  }
}
