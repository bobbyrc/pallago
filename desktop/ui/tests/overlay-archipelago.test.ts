// overlay-archipelago: each Archipelago widget with fixed props, in every state the contract allows.
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/svelte";
import archipelago from "../src/overlay/themes/archipelago";
import type { Card, MapNode, MapProps, RecapProps, StuckState } from "../src/overlay/types";

const { Cards, Map, Stuck, Recap } = archipelago;
const LONG = "Professor Oakenshield the Extraordinarily Long-Named";

afterEach(() => cleanup());
// jsdom has no Web Animations; Svelte's transitions call it even at zero duration.
beforeEach(() => {
  Element.prototype.animate ??= function () {
    const animation = { cancel() {}, finished: Promise.resolve(), onfinish: null as null | (() => void) };
    queueMicrotask(() => animation.onfinish?.());
    return animation as unknown as Animation;
  };
});

const card = (id: number, kind: Card["kind"], role: Card["role"], extra: Partial<Card> = {}): Card =>
  ({ id, item: `Item ${id}`, kind, role, otherPlayer: "Mara", otherGame: "A Link to the Past", location: "Kakariko Well", ...extra });

describe("archipelago cards", () => {
  it("draws every kind as its own parcel, with its symbol, and a postmark except on filler", () => {
    const { container } = render(Cards, {
      cards: [card(1, "progression", "received"), card(2, "useful", "received"), card(3, "filler", "received"), card(4, "trap", "received")],
      motion: false,
    });
    const parcels = [...container.querySelectorAll("li")];
    expect(parcels.map((p) => p.className.split(" ").find((c) => ["progression", "useful", "filler", "trap"].includes(c))))
      .toEqual(["progression", "useful", "filler", "trap"]);
    for (const name of ["Progression item", "Useful item", "Filler item", "Trap"]) expect(screen.getByRole("img", { name })).toBeTruthy();
    expect(screen.getAllByText("Delivered from Mara's island")).toHaveLength(2);
    expect(screen.getByText("Pirates from Mara's island")).toBeTruthy();
    expect(container.querySelectorAll(".postmark")).toHaveLength(3);
    // Filler is a one-line slip: the item and who, no location.
    expect(screen.getByText("Item 3")).toBeTruthy();
    expect(screen.getByText("from Mara")).toBeTruthy();
    expect(parcels[2].textContent).not.toContain("Kakariko Well");
    expect(screen.getAllByText("A Link to the Past · Kakariko Well")).toHaveLength(3);
  });

  it("names the role: received, sent and found, for full parcels and filler slips", () => {
    render(Cards, {
      cards: [
        card(1, "useful", "sent", { otherPlayer: "Alex" }), card(2, "useful", "found", { otherGame: "" }),
        card(3, "filler", "sent", { otherPlayer: "Alex" }), card(4, "filler", "found"), card(5, "trap", "sent", { otherPlayer: "Sam" }),
      ],
      motion: false,
    });
    expect(screen.getByText("Shipped to Alex's island")).toBeTruthy();
    expect(screen.getByText("Washed up on your shore")).toBeTruthy();
    expect(screen.getByText("to Alex")).toBeTruthy();
    expect(screen.getByText("on your shore")).toBeTruthy();
    expect(screen.getByText("Shipped to Sam's island")).toBeTruthy();
    // No game known: just the location, no stray separator.
    expect(screen.getAllByText("Kakariko Well").length).toBeGreaterThan(0);
  });

  it("keeps long names whole in the DOM for CSS to truncate, and drops an empty location line", () => {
    const { container } = render(Cards, {
      cards: [card(1, "progression", "received", { item: `${LONG} Hookshot`, otherPlayer: LONG, otherGame: "", location: "" })],
      motion: false,
    });
    expect(screen.getByText(`${LONG} Hookshot`)).toBeTruthy();
    expect(screen.getByText(`Delivered from ${LONG}'s island`)).toBeTruthy();
    expect(container.querySelector(".where")).toBeNull();
  });

  it("draws nothing for no cards", () => {
    const { container } = render(Cards, { cards: [], motion: false });
    expect(container.querySelectorAll("li")).toHaveLength(0);
  });
});

const node = (slot: number, extra: Partial<MapNode> = {}): MapNode => ({
  slot, name: `Player ${slot}`, game: `Game ${slot}`, finished: false, own: slot === 1, percent: slot === 1 ? 41 : null, sent: 0, pulse: false, ...extra,
});
const map = (extra: Partial<MapProps>) => render(Map, { nodes: [node(1)], more: 0, voyages: [], latest: null, motion: false, ...extra });

describe("archipelago map", () => {
  it("shows a lone streamer with their percentage and nothing else", () => {
    const { container } = map({});
    expect(screen.getByText("Player 1")).toBeTruthy();
    expect(screen.getByText("· 41%")).toBeTruthy();
    expect(screen.queryByText(/more/)).toBeNull();
    expect(container.querySelector(".latest")).toBeNull();
    expect(container.querySelectorAll(".boat")).toHaveLength(0);
  });

  it("shows others with name, game, finished and items sent, and no percentage", () => {
    const { container } = map({ nodes: [node(1), node(2, { finished: true, sent: 9 }), node(3)] });
    expect(screen.getByText("Game 2")).toBeTruthy();
    expect(screen.getByText("✓ done")).toBeTruthy();
    expect(screen.getByText("⛵ 9")).toBeTruthy();
    expect(screen.getAllByText(/%/)).toHaveLength(1);
    // A lit lighthouse on the finished island only.
    expect(container.querySelectorAll(".lamp")).toHaveLength(1);
  });

  it("leaves the streamer's ring empty when there is no percentage", () => {
    const { container } = map({ nodes: [node(1, { percent: null })] });
    expect(screen.queryByText(/%/)).toBeNull();
    expect(container.querySelector("circle[pathLength]")).toBeNull();
  });

  // Boxes in canvas pixels, from what the map drew: each island with what stands on it (ring, lighthouse, palm),
  // each label at its full max-width (the widest a long name can make it), the banner and the "+N more" note.
  type Box = { x0: number; y0: number; x1: number; y1: number; what: string };
  const hit = (a: Box, b: Box) => a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1;
  function boxes(container: HTMLElement) {
    const islands: Box[] = [...container.querySelectorAll<SVGGElement>("g.island")].map((g, i) => {
      const [x, y, s] = ["x", "y", "scale"].map((k) => Number(g.dataset[k]));
      const own = g.dataset.own === "true";
      return { x0: x - (own ? 61 : 52) * s, x1: x + (own ? 61 : 52) * s, y0: y - (own ? 61 : 52) * s, y1: y + (own ? 61 : 30) * s, what: `island ${i}` };
    });
    const many = container.querySelector(".many") !== null;
    const labels: Box[] = [...container.querySelectorAll<HTMLElement>(".label")].map((l, i) => {
      const x = parseFloat(l.style.left), y = parseFloat(l.style.top), w = parseFloat(l.style.maxWidth);
      return { x0: x - w / 2, x1: x + w / 2, y0: y, y1: y + (many ? 30 : 38), what: `label ${i}` };
    });
    const chrome: Box[] = [{ x0: 100, x1: 540, y0: 10, y1: 36, what: "banner" }, { x0: 548, x1: 628, y0: 10, y1: 34, what: "+N more" }];
    return { islands, labels, chrome };
  }

  it("keeps every label clear of other islands, other labels, the banner and +N more, from 2 to 12 islands", () => {
    for (let count = 2; count <= 12; count++) {
      const { container } = map({
        nodes: Array.from({ length: count }, (_, i) => node(i + 1, { name: LONG, game: LONG, finished: i % 3 === 2, sent: 99 })),
        more: 88, latest: { item: LONG, sender: LONG, receiver: LONG },
      });
      const { islands, labels, chrome } = boxes(container);
      expect(labels).toHaveLength(count);
      const clashes: string[] = [];
      labels.forEach((l, i) => {
        if (l.x0 < 0 || l.x1 > 640 || l.y1 > 400) clashes.push(`${l.what} off the canvas`);
        for (const other of [...islands.filter((_, j) => j !== i), ...labels.filter((_, j) => j !== i), ...chrome]) {
          if (hit(l, other)) clashes.push(`${l.what} on ${other.what}`);
        }
      });
      islands.forEach((a, i) => islands.slice(i + 1).concat(chrome).forEach((b) => hit(a, b) && clashes.push(`${a.what} on ${b.what}`)));
      expect(clashes, `${count} islands`).toEqual([]);
      cleanup();
    }
    map({ nodes: Array.from({ length: 12 }, (_, i) => node(i + 1)), more: 8 });
    expect(screen.getByText("+8 more")).toBeTruthy();
  });

  it("without motion, shows every voyage's boat docked and names it for screen readers", () => {
    const { container } = map({
      nodes: [node(1), node(2)],
      voyages: [{ id: 1, from: 2, to: 1, item: "Hookshot", kind: "progression" }, { id: 2, from: 1, to: 2, item: "Ice Trap", kind: "trap" }],
      latest: { item: "Hookshot", sender: "Player 2", receiver: "Player 1" },
    });
    expect(container.querySelectorAll(".boat")).toHaveLength(2);
    expect(container.querySelectorAll(".boat.progression")).toHaveLength(1);
    expect(container.querySelectorAll(".boat.trap")).toHaveLength(1);
    expect(container.querySelectorAll(".wake")).toHaveLength(2);
    expect(screen.getAllByText(/Hookshot/).length).toBeGreaterThanOrEqual(2);
    expect(screen.getByText("Player 2 → Player 1")).toBeTruthy();
    expect(screen.getByRole("img", { name: "Trap" })).toBeTruthy();
  });

  it("rings a pulsing island, and says so when no one is on the map", () => {
    const { container } = map({ nodes: [node(1, { pulse: true })] });
    expect(container.querySelectorAll(".ripple").length).toBeGreaterThan(0);
    cleanup();
    map({ nodes: [] });
    expect(screen.getByText("No islands charted yet")).toBeTruthy();
  });
});

const stuck = (state: StuckState) => render(Stuck, { state, motion: false });
const wait = (item: string, holder = "Mara", location = "Kakariko Well") => ({ item, holder, location });

describe("archipelago stuck meter", () => {
  it("draws nothing while hidden", () => {
    const { container } = stuck({ kind: "hidden" });
    expect(container.querySelector(".meter")).toBeNull();
  });

  it("counts checks without claiming stuck when the tracker can't tell", () => {
    stuck({ kind: "unknown", done: 112, total: 273 });
    expect(screen.getByText("Charting")).toBeTruthy();
    expect(screen.getByText("112 of 273 checks done")).toBeTruthy();
    expect(screen.queryByText(/Stuck|Becalmed/)).toBeNull();
  });

  it("shows checks in logic while moving, singular and plural", () => {
    stuck({ kind: "moving", inLogic: 1 });
    expect(screen.getByText("1 check in logic")).toBeTruthy();
    cleanup();
    stuck({ kind: "moving", inLogic: 0 });
    expect(screen.getByText("0 checks in logic")).toBeTruthy();
  });

  it("is becalmed with zero, one or two hinted items", () => {
    stuck({ kind: "stuck", elapsed: "4:12", elapsedMs: 252_000, waitingOn: [] });
    expect(screen.getByText("Becalmed")).toBeTruthy();
    expect(screen.getByText("Stuck for 4:12")).toBeTruthy();
    expect(screen.getByText("No checks in reach.")).toBeTruthy();
    cleanup();
    stuck({ kind: "stuck", elapsed: "1:02:03", elapsedMs: 3_723_000, waitingOn: [wait("Hookshot")] });
    expect(screen.getByText("Stuck for 1:02:03")).toBeTruthy();
    expect(screen.getByText("Hookshot")).toBeTruthy();
    expect(screen.getByText("· Mara's Kakariko Well")).toBeTruthy();
    expect(screen.queryByText("No checks in reach.")).toBeNull();
    cleanup();
    stuck({ kind: "stuck", elapsed: "4:12", elapsedMs: 252_000, waitingOn: [wait("Bow", LONG, "Route 104"), wait("Bow", LONG, "Route 105")] });
    expect(screen.getAllByText("Bow")).toHaveLength(2);
    expect(screen.getByText(`· ${LONG}'s Route 105`)).toBeTruthy();
    cleanup();
    stuck({ kind: "stuck", elapsed: "4:12", elapsedMs: 252_000, waitingOn: [wait("Bow"), wait("Bow")] });
    expect(screen.getAllByText("Bow")).toHaveLength(2);
  });

  it("makes landfall at the goal", () => {
    stuck({ kind: "finished" });
    expect(screen.getByText("Landfall")).toBeTruthy();
    expect(screen.getByText("Goal reached")).toBeTruthy();
  });
});

const NO_LINES = { checks: null, bestGift: null, longestStuck: null, topSender: null, sentOut: null };
const recap = (extra: Partial<RecapProps>) => render(Recap, { visible: true, ...NO_LINES, motion: false, ...extra });

describe("archipelago recap", () => {
  it("is a captain's log with every line and a seal for the checks gained", () => {
    const { container } = recap({
      checks: { start: 48, now: 112, total: 273 }, bestGift: { item: "Hookshot", from: "Mara" }, longestStuck: "23:00",
      topSender: { name: "Mara", count: 14 }, sentOut: 12,
    });
    expect(screen.getByRole("heading", { name: "Captain's log" })).toBeTruthy();
    expect(screen.getByText("48 → 112 of 273")).toBeTruthy();
    expect(screen.getByText("Best gift")).toBeTruthy();
    expect(screen.getByText("from Mara")).toBeTruthy();
    expect(screen.getByText("23:00")).toBeTruthy();
    expect(screen.getByText("14 parcels")).toBeTruthy();
    expect(screen.getByText("12 items")).toBeTruthy();
    expect(container.querySelector(".seal")?.textContent).toBe("+64");
  });

  it("leaves out each line that is null", () => {
    const { container } = recap({ bestGift: { item: "Hookshot", from: "Mara" }, topSender: { name: "Alex", count: 1 }, sentOut: 1 });
    expect(container.querySelectorAll(".line")).toHaveLength(3);
    expect(screen.queryByText("Checks")).toBeNull();
    expect(screen.queryByText("Longest becalmed")).toBeNull();
    expect(container.querySelector(".seal")).toBeNull();
    expect(screen.getByText("1 parcel")).toBeTruthy();
    expect(screen.getByText("1 item")).toBeTruthy();
  });

  it("says the log is empty when every line is null, and draws nothing while hidden", () => {
    recap({});
    expect(screen.getByText("Calm seas so far. Nothing logged yet.")).toBeTruthy();
    cleanup();
    const { container } = recap({ visible: false, sentOut: 3 });
    expect(container.querySelector(".log")).toBeNull();
  });
});
