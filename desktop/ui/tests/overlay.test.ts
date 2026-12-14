// overlay: the shared widget logic, each plain widget with fixed feed data, and the Overlay screen.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { flushSync } from "svelte";
import App from "../src/App.svelte";
import { Fake } from "../src/lib/fake/fake";
import { CardQueue, QUEUE_LIMIT, toCard } from "../src/overlay/cards";
import { previewItems, sampleRoom } from "../src/overlay/fakeFeed";
import { Feed } from "../src/overlay/feed.svelte";
import { mapNodes, voyageOf } from "../src/overlay/map";
import { motionAllowed } from "../src/overlay/motion";
import { optionValues, parseOptions, widgetPath } from "../src/overlay/options";
import OverlayPage from "../src/overlay/OverlayPage.svelte";
import { formatDuration, recapLines, stuckState } from "../src/overlay/stuck";
import { resolveTheme, themes } from "../src/overlay/themes";
import type { Card, FeedItem, FeedStats, Widget } from "../src/overlay/types";

const NOW = 1_800_000_000_000;
const room = sampleRoom(NOW);
const items = () => previewItems().map(([, make]) => make());
const item = (name: string) => items().find((i) => i.item === name)!;
const card = (id: number, kind: Card["kind"] = "useful"): Card =>
  ({ id, item: `Item ${id}`, kind, role: "received", otherPlayer: "Mara", otherGame: "", location: "" });

describe("options", () => {
  it("reads URL values with defaults, clamps numbers and writes back only what moved", () => {
    expect(parseOptions("cards", new URLSearchParams(""))).toEqual({ filler: false, sent: true, seconds: 6, max: 3 });
    expect(parseOptions("cards", { filler: "1", sent: "0", seconds: "999", max: "x" }))
      .toEqual({ filler: true, sent: false, seconds: 60, max: 3 });
    expect(optionValues("cards", { filler: true, sent: true, seconds: 6, max: 5 })).toEqual({ filler: "1", max: "5" });
    expect(widgetPath("map", "plain", { players: "8" })).toBe("/overlay/map?theme=plain&players=8");
    expect(widgetPath("recap", "plain", {})).toBe("/overlay/recap?theme=plain");
  });

  it("falls back to plain while the default theme isn't registered", () => {
    expect(Object.keys(themes)).toContain("plain");
    expect(resolveTheme("nonesuch")).toBe("archipelago" in themes ? "archipelago" : "plain");
    expect(resolveTheme("plain")).toBe("plain");
  });

  it("turns motion off for motion=off or the OS setting", () => {
    const media = (reduce: boolean) => () => ({ matches: reduce }) as MediaQueryList;
    expect(motionAllowed(new URLSearchParams(""), media(false))).toBe(true);
    expect(motionAllowed(new URLSearchParams("motion=off"), media(false))).toBe(false);
    expect(motionAllowed(new URLSearchParams(""), media(true))).toBe(false);
  });
});

describe("cards", () => {
  it("makes cards only for the streamer's items, as the options say", () => {
    const all = { filler: true, sent: true };
    expect(toCard(item("Hookshot"), room.players, all)).toMatchObject(
      { role: "received", otherPlayer: "Mara", otherGame: "A Link to the Past", location: "Kakariko Well", kind: "progression" });
    expect(toCard(item("Bomb Bag"), room.players, all)).toMatchObject({ role: "sent", otherPlayer: "Alex", otherGame: "Pokemon Emerald" });
    expect(toCard(item("Small Key"), room.players, all)).toMatchObject({ role: "found" });
    expect(toCard(item("Morph Ball"), room.players, all)).toBeNull();
    expect(toCard(item("Bomb Bag"), room.players, { filler: true, sent: false })).toBeNull();
    expect(toCard(item("Rupees (5)"), room.players, { filler: false, sent: true })).toBeNull();
  });

  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("shows at most `max` at once, each for `seconds`, and the next waits its turn", () => {
    const shown: number[][] = [];
    const queue = new CardQueue({ max: 2, seconds: 6 }, (v) => shown.push(v.map((c) => c.id)));
    queue.push(card(1));
    vi.advanceTimersByTime(1000);
    queue.push(card(2));
    queue.push(card(3));
    expect(queue.visible.map((c) => c.id)).toEqual([1, 2]);
    vi.advanceTimersByTime(4999);
    expect(queue.visible.map((c) => c.id)).toEqual([1, 2]);
    vi.advanceTimersByTime(1);
    expect(queue.visible.map((c) => c.id)).toEqual([2, 3]);
    vi.advanceTimersByTime(6000);
    expect(queue.visible).toEqual([]);
    expect(shown.at(-1)).toEqual([]);
    queue.dispose();
  });

  it("drops the oldest filler cards once more than ten wait", () => {
    const queue = new CardQueue({ max: 1, seconds: 6 }, () => {});
    queue.push(card(0));
    queue.push(card(1, "filler"));
    queue.push(card(2, "progression"));
    queue.push(card(3, "filler"));
    for (let id = 4; id < 4 + QUEUE_LIMIT - 1; id++) queue.push(card(id, "trap"));
    // Twelve waited: both fillers went, oldest first.
    expect(queue.waiting.map((c) => c.id).slice(0, 3)).toEqual([2, 4, 5]);
    expect(queue.waiting).toHaveLength(QUEUE_LIMIT);
    queue.dispose();
  });
});

describe("map", () => {
  it("keeps the streamer and the most recently active others, ordered by slot, with +N more", () => {
    const { nodes, more } = mapNodes(room.players, 3, room.stats, new Set([1]));
    expect(nodes.map((n) => n.name)).toEqual(["You", "Mara", "Sam"]);
    expect(more).toBe(2);
    expect(nodes[0]).toMatchObject({ own: true, percent: 41, pulse: true });
    expect(nodes[1].percent).toBeNull();
  });

  it("sends items between players on a voyage; a found item pulses instead", () => {
    expect(voyageOf(item("Hookshot"))).toMatchObject({ from: 2, to: 1, kind: "progression" });
    expect(voyageOf(item("Small Key"))).toBeNull();
  });
});

describe("stuck and recap", () => {
  it("shows the meter only after the delay, and nothing outside a room", () => {
    const stuck = room.stuck;
    expect(stuckState(stuck, true, NOW, 1)).toEqual({ kind: "stuck", elapsedMs: 252_000, elapsed: "4:12", waitingOn: (stuck as { waitingOn: unknown }).waitingOn });
    expect(stuckState(stuck, true, NOW, 5)).toEqual({ kind: "moving", inLogic: 0 });
    expect(stuckState(stuck, false, NOW, 1)).toEqual({ kind: "hidden" });
    expect(stuckState({ kind: "unknown", done: 3, total: 9 }, true, NOW, 1)).toEqual({ kind: "unknown", done: 3, total: 9 });
    expect(formatDuration(3_723_000)).toBe("1:02:03");
  });

  it("leaves out recap lines with nothing to say, and counts a stretch still going", () => {
    const quiet: FeedStats = { checksAtStart: 5, checksNow: 5, total: 10, bestGift: null, longestStuckMs: null, topSender: null, sentOut: 0 };
    expect(recapLines(quiet, null, NOW)).toEqual({ checks: { start: 5, now: 5, total: 10 }, bestGift: null, longestStuck: null, topSender: null, sentOut: null });
    expect(recapLines({ ...quiet, longestStuckMs: 60_000 }, { kind: "stuck", sinceMs: NOW - 90_000, waitingOn: [] }, NOW).longestStuck).toBe("1:30");
    expect(recapLines(null, null, NOW).checks).toBeNull();
  });

  it("ignores payloads of another feed version", () => {
    const feed = new Feed();
    feed.apply("recap", { v: 2, visible: true });
    expect(feed.recap).toBe(false);
    feed.apply("recap", { v: 1, visible: true });
    expect(feed.recap).toBe(true);
  });
});

describe("plain widgets", () => {
  afterEach(() => cleanup());
  // jsdom has no Web Animations; Svelte's transitions call it even at zero duration.
  beforeEach(() => {
    Element.prototype.animate ??= function () {
      const animation = { cancel() {}, finished: Promise.resolve(), onfinish: null as null | (() => void) };
      queueMicrotask(() => animation.onfinish?.());
      return animation as unknown as Animation;
    };
  });

  function page(widget: Widget, query = "") {
    const feed = new Feed();
    render(OverlayPage, { widget, params: new URLSearchParams(`theme=plain&motion=off&${query}`), feed, now: () => NOW });
    flushSync();
    feed.apply("snapshot", { v: 1, ...room });
    const send = (i: FeedItem) => { feed.apply("item", { v: 1, ...i }); flushSync(); };
    return { feed, send };
  }

  it("cards show the item, the other player, their game and the location", async () => {
    const { send } = page("cards");
    send(item("Hookshot"));
    send(item("Morph Ball"));
    expect(await screen.findByText("Hookshot")).toBeTruthy();
    expect(screen.getByText("From Mara · A Link to the Past")).toBeTruthy();
    expect(screen.getByText("Kakariko Well")).toBeTruthy();
    expect(screen.getByRole("img", { name: "Progression item" })).toBeTruthy();
    expect(screen.queryByText("Morph Ball")).toBeNull();
  });

  it("the map shows every node, the streamer's percentage, finished players, +N more and the latest progression item", async () => {
    const { send } = page("map", "players=4");
    send(item("Morph Ball"));
    expect(await screen.findByText("You · 41%")).toBeTruthy();
    expect(screen.getByText(/Hollow Knight · done/)).toBeTruthy();
    expect(screen.getByText("+1 more")).toBeTruthy();
    expect(screen.getByText("★ Jun → Sam · Morph Ball")).toBeTruthy();
  });

  it("a new snapshot clears the cards and the map's latest item, so Preview's items don't outlive it", async () => {
    const cards = page("cards");
    cards.send(item("Hookshot"));
    expect(await screen.findByText("Hookshot")).toBeTruthy();
    cards.feed.apply("snapshot", { v: 1, ...room });
    await waitFor(() => expect(screen.queryByText("Hookshot")).toBeNull());
    cleanup();
    const map = page("map");
    map.send(item("Morph Ball"));
    expect(await screen.findByText("★ Jun → Sam · Morph Ball")).toBeTruthy();
    map.feed.apply("snapshot", { v: 1, ...room });
    await waitFor(() => expect(screen.queryByText(/Morph Ball/)).toBeNull());
  });

  it("the stuck meter shows the time and what the streamer waits for", async () => {
    page("stuck");
    expect(await screen.findByText("Stuck for 4:12")).toBeTruthy();
    expect(screen.getByText("Hookshot")).toBeTruthy();
    expect(screen.getByText(/Mara's Kakariko Well/)).toBeTruthy();
  });

  it("the stuck meter lists two hints for the same item from the same player", async () => {
    const { feed } = page("stuck");
    const wait = (location: string) => ({ item: "Progressive Sword", holder: "Mara", location });
    feed.apply("stuck", { v: 1, kind: "stuck", sinceMs: NOW - 252_000, waitingOn: [wait("Kakariko Well"), wait("Hyrule Castle")] });
    await waitFor(() => expect(screen.getAllByText("Progressive Sword")).toHaveLength(2));
  });

  it("the recap shows its lines while visible and hides with the feed", async () => {
    const { feed } = page("recap");
    expect(await screen.findByText("Session recap")).toBeTruthy();
    expect(screen.getByText("48 → 112 of 273")).toBeTruthy();
    expect(screen.getByText("Hookshot from Mara")).toBeTruthy();
    feed.apply("recap", { v: 1, visible: false });
    await waitFor(() => expect(screen.queryByText("Session recap")).toBeNull());
  });
});

describe("Overlay screen", () => {
  const fakes: Fake[] = [];
  function start(scenario = "") {
    const fake = new Fake({ scenario, delayMs: 0, now: () => 0 });
    fakes.push(fake);
    render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: "home" });
    return fake;
  }
  afterEach(() => { cleanup(); fakes.splice(0).forEach((f) => f.dispose()); });
  // flows: the overlay opens from the Advanced menu in the title bar.
  const advanced = async (item: string) => {
    await fireEvent.click(await screen.findByRole("button", { name: "Advanced" }));
    await fireEvent.click(await screen.findByRole("menuitem", { name: item }));
  };

  it("opens from Home, turns on, and builds each widget's URL from its options", async () => {
    const fake = start();
    const theme = resolveTheme(null);
    await advanced("Stream overlay");
    await fireEvent.click(await screen.findByRole("switch", { name: "Show the overlay to OBS" }));
    expect(await screen.findByText(`http://127.0.0.1:38291/overlay/cards?theme=${theme}`)).toBeTruthy();
    expect(screen.getByText("Suggested size: 440 × 420")).toBeTruthy();
    expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual(Array(4).fill(Object.values(themes).map((t) => t.name)).flat());
    await fireEvent.click(screen.getByRole("checkbox", { name: "Show filler items" }));
    expect(await screen.findByText(`http://127.0.0.1:38291/overlay/cards?theme=${theme}&filler=1`)).toBeTruthy();
    expect(fake.calls.find((c) => c.method === "overlaySetWidget")?.args).toEqual(["cards", { theme, options: { filler: "1" } }]);
    await fireEvent.click(screen.getByRole("button", { name: "Copy the Multiworld map URL" }));
    expect(fake.calls.find((c) => c.method === "copyText")?.args).toEqual([`http://127.0.0.1:38291/overlay/map?theme=${theme}`]);
    await fireEvent.click(screen.getByRole("button", { name: "Preview" }));
    await fireEvent.click(screen.getByRole("button", { name: "Show recap" }));
    expect(await screen.findByRole("button", { name: "Hide recap" })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Reset session" }));
    expect(fake.calls.map((c) => c.method)).toEqual(expect.arrayContaining(["overlayPreview", "overlayShowRecap", "overlayResetSession"]));
  });

  it("says when the port is taken, and moves to another", async () => {
    const fake = start("overlayPortInUse");
    await advanced("Stream overlay");
    expect((await screen.findByRole("alert")).textContent).toContain("Port 38291 is already in use");
    expect(screen.queryByRole("button", { name: "Preview" })).toBeNull();
    await fireEvent.change(screen.getByLabelText("Port"), { target: { value: "38292" } });
    expect(await screen.findByRole("button", { name: "Preview" })).toBeTruthy();
    expect(fake.calls.find((c) => c.method === "overlaySet")?.args).toEqual([true, 38292]);
  });
});
