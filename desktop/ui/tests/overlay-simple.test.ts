// overlay-simple: every state of each Simple widget, rendered with fixed props.
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/svelte";
import simple from "../src/overlay/themes/simple";
import type { Card, MapNode, RecapProps, StuckState } from "../src/overlay/types";

const { Cards, Map, Stuck, Recap } = simple;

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

const node = (slot: number, extra: Partial<MapNode> = {}): MapNode =>
  ({ slot, name: `P${slot}`, game: `Game ${slot}`, finished: false, own: false, percent: null, sent: 0, pulse: false, ...extra });
const you = (extra: Partial<MapNode> = {}) => node(1, { name: "You", game: "Ocarina of Time", own: true, percent: 41, ...extra });

describe("simple cards", () => {
  it("shows the item and who, with the game and location only for screen readers", () => {
    const { container } = render(Cards, { motion: false, cards: [
      card(1, "progression", "received"),
      card(2, "useful", "sent", { otherPlayer: "Alex", otherGame: "Pokemon Emerald", location: "Deku Tree" }),
      card(3, "trap", "received", { otherPlayer: "Sam" }),
      card(4, "useful", "found", { otherPlayer: "You", otherGame: "Ocarina of Time", location: "Forest Temple" }),
      card(5, "filler", "received", { otherPlayer: "Jun" }),
    ] });
    expect(screen.getByText("from Mara")).toBeTruthy();
    expect(screen.getByText("to Alex")).toBeTruthy();
    expect(screen.getByText("found")).toBeTruthy();
    expect(screen.getByText("from Jun")).toBeTruthy();
    expect(screen.getByText("Pokemon Emerald · Deku Tree")).toBeTruthy();
    for (const name of ["Progression item", "Useful item", "Trap", "Filler item"]) expect(screen.getAllByRole("img", { name }).length).toBeGreaterThan(0);
    expect(container.querySelectorAll("li.card")).toHaveLength(5);
    expect(container.querySelector("li.filler")).toBeTruthy();
  });

  it("leaves out an unknown game", () => {
    render(Cards, { motion: false, cards: [card(1, "useful", "received", { otherGame: "" })] });
    expect(screen.getByText("Kakariko Well")).toBeTruthy();
    expect(screen.getByText("Kakariko Well").classList.contains("sr-only")).toBe(true);
  });

  it("shows only the newest nine cards when more are set than fit", () => {
    const { container } = render(Cards, { motion: false, cards: Array.from({ length: 12 }, (_, i) => card(i + 1, "useful", "received")) });
    expect(container.querySelectorAll("li.card")).toHaveLength(9);
    expect(screen.queryByText("Item 3")).toBeNull();
    expect(screen.getByText("Item 4")).toBeTruthy();
    expect(screen.getByText("Item 12")).toBeTruthy();
  });

  it("draws nothing without cards", () => {
    const { container } = render(Cards, { motion: false, cards: [] });
    expect(container.querySelectorAll("li")).toHaveLength(0);
  });
});

describe("simple map", () => {
  it("names each player with game, the streamer's percentage, done and items sent", () => {
    const { container } = render(Map, { motion: false, more: 0, voyages: [], latest: null, nodes: [
      you({ sent: 12 }), node(2, { name: "Mara", sent: 9 }), node(3, { name: "Jun", game: "Hollow Knight", finished: true, sent: 20 }),
    ] });
    expect(screen.getByText("You")).toBeTruthy();
    expect(screen.getByText("Ocarina of Time · 41% · sent 12")).toBeTruthy();
    expect(screen.getByText("Game 2 · sent 9")).toBeTruthy();
    expect(screen.getByText("Hollow Knight · done · sent 20")).toBeTruthy();
    expect(screen.getByText("✓")).toBeTruthy();
    expect(screen.queryByText(/more/)).toBeNull();
    const labels = [...container.querySelectorAll<HTMLElement>(".label")];
    expect(labels).toHaveLength(3);
    for (const label of labels) expect(label.style.width).toBe("200px");
  });

  it("shows the latest progression item, voyages without travelling dots, and +N more", () => {
    const { container } = render(Map, {
      more: 3, nodes: [you(), node(2, { name: "Mara" }), node(3)], latest: { item: "Morph Ball", sender: "Jun", receiver: "Sam" },
      voyages: [
        { id: 1, from: 2, to: 1, item: "Hookshot", kind: "progression" as const },
        { id: 2, from: 1, to: 3, item: "Bomb Bag", kind: "useful" as const },
      ], motion: true,
    });
    expect(screen.getByText("★ Jun → Sam · Morph Ball")).toBeTruthy();
    expect(screen.getByText("+3 more")).toBeTruthy();
    expect(container.querySelectorAll("g.voyage")).toHaveLength(2);
    expect(container.querySelector("g.voyage.progression")).toBeTruthy();
    expect(container.querySelector("animateMotion")).toBeNull();
    expect(container.querySelector(".comet")).toBeNull();
  });

  it("uses narrow labels for many players", () => {
    const nodes = [you(), ...Array.from({ length: 11 }, (_, i) => node(i + 2, { name: `Player ${i}` }))];
    const { container } = render(Map, { motion: false, more: 0, voyages: [], latest: null, nodes });
    const labels = [...container.querySelectorAll<HTMLElement>(".label")];
    expect(labels).toHaveLength(12);
    for (const label of labels) expect(label.style.width).toBe("96px");
  });

  it("names everyone on one narrow line past twelve players, and only the streamer past twenty", () => {
    const many = (count: number) => [you(), ...Array.from({ length: count - 1 }, (_, i) => node(i + 2, { name: `Player ${i}` }))];
    const fifteen = render(Map, { motion: false, more: 0, voyages: [], latest: null, nodes: many(15) });
    const labels = [...fifteen.container.querySelectorAll<HTMLElement>(".label")];
    expect(labels).toHaveLength(15);
    expect(labels.filter((l) => l.style.width === "56px")).toHaveLength(14);
    expect(fifteen.container.querySelectorAll(".game")).toHaveLength(1);
    expect(screen.getByText("Ocarina of Time · 41%")).toBeTruthy();
    fifteen.unmount();
    const thirty = render(Map, { motion: false, more: 0, voyages: [], latest: null, nodes: many(30) });
    expect(thirty.container.querySelectorAll(".label")).toHaveLength(1);
    expect(screen.getByText("You")).toBeTruthy();
    expect(thirty.container.querySelectorAll("g.node")).toHaveLength(30);
  });

  it("never overlaps two labels, from 2 to 50 players", () => {
    for (let count = 2; count <= 50; count++) {
      const nodes = [you(), ...Array.from({ length: count - 1 }, (_, i) => node(i + 2, { name: `Player ${i}` }))];
      const { container, unmount } = render(Map, { motion: false, more: 0, voyages: [], latest: null, nodes });
      // Boxes in canvas pixels: each label is centred on its left, 16 px a line.
      const boxes = [...container.querySelectorAll<HTMLElement>(".label")].map((l) => {
        const x = parseFloat(l.style.left), y = parseFloat(l.style.top), w = parseFloat(l.style.width);
        const h = 16 * l.children.length;
        return { x0: x - w / 2, x1: x + w / 2, y0: y, y1: y + h };
      });
      for (const [i, a] of boxes.entries()) {
        expect(a.x0, `${count} players`).toBeGreaterThanOrEqual(0);
        expect(a.x1, `${count} players`).toBeLessThanOrEqual(640);
        expect(a.y1, `${count} players`).toBeLessThanOrEqual(400);
        for (const b of boxes.slice(i + 1)) {
          const hit = a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1;
          expect(hit, `${count} players: labels overlap`).toBe(false);
        }
      }
      unmount();
    }
  });

  it("marks the streamer's node while it pulses", () => {
    const { container } = render(Map, { motion: false, more: 0, voyages: [], latest: null, nodes: [you({ pulse: true }), node(2)] });
    expect(container.querySelector("g.node.pulse")).toBeTruthy();
  });

  it("draws nothing before the room", () => {
    const { container } = render(Map, { motion: false, more: 0, voyages: [], latest: null, nodes: [] });
    expect(container.querySelector("svg")).toBeNull();
  });
});

describe("simple stuck meter", () => {
  const meter = (state: StuckState) => render(Stuck, { state, motion: false });

  it("lists what the run is waiting on, without the locations", () => {
    const wait = (item: string, holder: string) => ({ item, holder, location: "Kakariko Well" });
    const { container } = meter({ kind: "stuck", elapsed: "4:12", elapsedMs: 252_000, waitingOn: [wait("Hookshot", "Mara"), wait("Bow", "Alex")] });
    expect(screen.getByText("Stuck for 4:12")).toBeTruthy();
    expect(container.querySelector(".small")?.textContent).toBe("Waiting on Hookshot (Mara) · Bow (Alex)");
    expect(screen.queryByText(/Kakariko/)).toBeNull();
  });

  it("shows the time alone when nothing is being waited on", () => {
    const { container } = meter({ kind: "stuck", elapsed: "4:12", elapsedMs: 252_000, waitingOn: [] });
    expect(screen.getByText("Stuck for 4:12")).toBeTruthy();
    expect(container.querySelector(".small")).toBeNull();
  });

  it("counts checks in logic, checks done, and the goal", () => {
    meter({ kind: "moving", inLogic: 12 });
    expect(screen.getByText("12 checks in logic")).toBeTruthy();
    cleanup();
    meter({ kind: "moving", inLogic: 1 });
    expect(screen.getByText("1 check in logic")).toBeTruthy();
    cleanup();
    meter({ kind: "unknown", done: 112, total: 273 });
    expect(screen.getByText("112 of 273 checks done")).toBeTruthy();
    cleanup();
    meter({ kind: "finished" });
    expect(screen.getByText("Goal reached")).toBeTruthy();
  });

  it("shows nothing when hidden", () => {
    const { container } = meter({ kind: "hidden" });
    expect(container.querySelector(".meter")).toBeNull();
  });
});

describe("simple recap", () => {
  const full: Omit<RecapProps, "motion"> = {
    visible: true, checks: { start: 48, now: 112, total: 273 }, bestGift: { item: "Hookshot", from: "Mara" },
    longestStuck: "23:00", topSender: { name: "Mara", count: 14 }, sentOut: 12,
  };
  const recap = (extra: Partial<RecapProps>) => render(Recap, {
    visible: true, checks: null, bestGift: null, longestStuck: null, topSender: null, sentOut: null, motion: false, ...extra,
  });

  it("shows every line while visible", () => {
    recap(full);
    expect(screen.getByText("Session recap")).toBeTruthy();
    expect(screen.getByText("48 → 112 of 273")).toBeTruthy();
    expect(screen.getByText("Hookshot from Mara")).toBeTruthy();
    expect(screen.getByText("23:00")).toBeTruthy();
    expect(screen.getByText("Mara (14)")).toBeTruthy();
    expect(screen.getByText("12")).toBeTruthy();
    for (const label of ["Checks", "Best gift", "Longest stuck", "Most items from", "Items sent out"]) expect(screen.getByText(label)).toBeTruthy();
    expect(screen.queryByText("Nothing to report yet.")).toBeNull();
  });

  it("leaves out the lines that are null", () => {
    recap({ checks: full.checks, sentOut: full.sentOut });
    expect(screen.getByText("Checks")).toBeTruthy();
    expect(screen.getByText("Items sent out")).toBeTruthy();
    expect(screen.queryByText("Best gift")).toBeNull();
    expect(screen.queryByText("Longest stuck")).toBeNull();
    expect(screen.queryByText("Most items from")).toBeNull();
    expect(screen.queryByText("Nothing to report yet.")).toBeNull();
  });

  it("says so when every line is null, and draws nothing when not visible", () => {
    recap({});
    expect(screen.getByText("Nothing to report yet.")).toBeTruthy();
    cleanup();
    const { container } = recap({ ...full, visible: false });
    expect(container.querySelector("section")).toBeNull();
  });
});
