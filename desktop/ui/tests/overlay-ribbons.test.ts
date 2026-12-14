// overlay-ribbons: every state of each Ribbons widget, rendered with fixed props.
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/svelte";
import ribbons from "../src/overlay/themes/ribbons";
import type { Card, MapNode, RecapProps, StuckState } from "../src/overlay/types";

const { Cards, Map, Stuck, Recap } = ribbons;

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

describe("ribbons cards", () => {
  it("names every kind and every role, with the other player's game and the location", () => {
    const { container } = render(Cards, { motion: false, cards: [
      card(1, "progression", "received"),
      card(2, "useful", "sent", { otherPlayer: "Alex", otherGame: "Pokemon Emerald", location: "Deku Tree" }),
      card(3, "trap", "received", { otherPlayer: "Sam" }),
      card(4, "useful", "found", { otherPlayer: "You", otherGame: "Ocarina of Time", location: "Forest Temple" }),
      card(5, "filler", "received", { otherPlayer: "Jun" }),
    ] });
    expect(screen.getByText("Key item · from Mara")).toBeTruthy();
    expect(screen.getAllByText("A Link to the Past · Kakariko Well")).toHaveLength(2);
    expect(screen.getByText("Useful · to Alex")).toBeTruthy();
    expect(screen.getByText("Deku Tree · for Pokemon Emerald")).toBeTruthy();
    expect(screen.getByText("Trap · from Sam")).toBeTruthy();
    expect(screen.getByText("Useful · in your world")).toBeTruthy();
    expect(screen.getByText("Forest Temple")).toBeTruthy();
    expect(screen.getByText("Item 5")).toBeTruthy();
    expect(screen.getByText("from Jun")).toBeTruthy();
    for (const name of ["Progression item", "Useful item", "Trap", "Filler item"]) expect(screen.getAllByRole("img", { name }).length).toBeGreaterThan(0);
    expect(container.querySelectorAll("li.filler")).toHaveLength(1);
    expect(container.querySelector(".ribbons-still")).toBeTruthy();
  });

  it("leaves out an unknown game, and tightens the stack past four cards", () => {
    const { container } = render(Cards, { motion: true, cards: [1, 2, 3, 4, 5].map((i) => card(i, "useful", "received", { otherGame: "" })) });
    expect(screen.getAllByText("Kakariko Well")).toHaveLength(5);
    expect(container.querySelector(".cards.dense")).toBeTruthy();
    expect(container.querySelector(".ribbons-still")).toBeNull();
  });

  it("draws nothing without cards", () => {
    const { container } = render(Cards, { motion: false, cards: [] });
    expect(container.querySelectorAll("li")).toHaveLength(0);
  });
});

describe("ribbons map", () => {
  it("shows only the streamer's percentage; others show name, game, finished and items sent", () => {
    const { container } = render(Map, { motion: false, more: 0, voyages: [], latest: null, nodes: [
      you({ sent: 12 }), node(2, { name: "Mara", sent: 9 }), node(3, { name: "Jun", game: "Hollow Knight", finished: true, sent: 20 }),
    ] });
    expect(screen.getByText("You")).toBeTruthy();
    expect(screen.getByText("41%")).toBeTruthy();
    expect(screen.getByText("Mara")).toBeTruthy();
    expect(screen.getByText("↗9")).toBeTruthy();
    expect(screen.getByText("Hollow Knight · done")).toBeTruthy();
    expect(screen.getByText("✓")).toBeTruthy();
    expect([...container.querySelectorAll("text")].filter((t) => /%/.test(t.textContent ?? ""))).toHaveLength(1);
    expect(container.querySelector(".comet, .trail")).toBeNull();
    expect(screen.queryByText(/more/)).toBeNull();
  });

  it("draws the streamer alone, and nothing at all before the room", () => {
    const one = render(Map, { motion: true, more: 0, voyages: [], latest: null, nodes: [you({ percent: null })] });
    expect(screen.getByText("You")).toBeTruthy();
    expect(screen.queryByText(/%/)).toBeNull();
    one.unmount();
    const none = render(Map, { motion: true, more: 0, voyages: [], latest: null, nodes: [] });
    expect(none.container.querySelector("svg")).toBeNull();
  });

  it("draws twelve players, cuts long names and notes +N more", () => {
    const nodes = [you(), ...Array.from({ length: 11 }, (_, i) => node(i + 2, { name: `Player with a very long name ${i}`, game: "An Extraordinarily Long Game Title" }))];
    const { container } = render(Map, { motion: false, more: 7, voyages: [], latest: null, nodes });
    expect(container.querySelectorAll("g.planet")).toHaveLength(11);
    expect(screen.getAllByText("Player with a…")).toHaveLength(11);
    expect(screen.getAllByText("An Extraordinarily…")).toHaveLength(11);
    expect(screen.getByText("+7 more")).toBeTruthy();
  });

  it("names the latest progression item and draws voyages, still when motion is off and as comets when on", () => {
    const props = {
      more: 0, nodes: [you(), node(2, { name: "Mara" })], latest: { item: "Hookshot", sender: "Mara", receiver: "You" },
      voyages: [{ id: 1, from: 2, to: 1, item: "Hookshot", kind: "progression" as const }],
    };
    const still = render(Map, { ...props, motion: false });
    expect(screen.getByText("Mara → You · Hookshot ✦")).toBeTruthy();
    expect(screen.getByRole("img", { name: "Progression item" })).toBeTruthy();
    expect(still.container.querySelector("path.trail")).toBeTruthy();
    expect(still.container.querySelector("animateMotion")).toBeNull();
    still.unmount();
    const moving = render(Map, { ...props, motion: true });
    expect(moving.container.querySelectorAll("g.comet animateMotion")).toHaveLength(3);
  });

  it("pulses the streamer's node when they find their own item", () => {
    const { container } = render(Map, { motion: true, more: 0, voyages: [], latest: null, nodes: [you({ pulse: true })] });
    expect(container.querySelector("g.hub.pulse .burst")).toBeTruthy();
  });
});

describe("ribbons stuck meter", () => {
  const meter = (state: StuckState) => render(Stuck, { state, motion: false });

  it("shows the time and each hinted item when stuck, or the time alone", () => {
    const wait = (item: string, holder: string) => ({ item, holder, location: "Kakariko Well" });
    meter({ kind: "stuck", elapsed: "4:12", elapsedMs: 252_000, waitingOn: [wait("Hookshot", "Mara"), wait("Bow", "Alex")] });
    expect(screen.getByText("Stuck for 4:12")).toBeTruthy();
    expect(screen.getByText("4m")).toBeTruthy();
    expect(screen.getByText("Hookshot")).toBeTruthy();
    expect(screen.getByText(/Alex's Kakariko Well/)).toBeTruthy();
    cleanup();
    meter({ kind: "stuck", elapsed: "1:02:03", elapsedMs: 3_723_000, waitingOn: [wait("Hookshot", "Mara")] });
    expect(screen.getByText("1h")).toBeTruthy();
    expect(screen.getAllByText(/^Needs/)).toHaveLength(1);
    cleanup();
    meter({ kind: "stuck", elapsed: "0:30", elapsedMs: 30_000, waitingOn: [] });
    expect(screen.getByText("Stuck for 0:30")).toBeTruthy();
    expect(screen.queryByText(/^Needs/)).toBeNull();
  });

  it("counts checks in logic, checks done, and the goal", () => {
    meter({ kind: "moving", inLogic: 1 });
    expect(screen.getByText("1 check in logic")).toBeTruthy();
    cleanup();
    meter({ kind: "moving", inLogic: 0 });
    expect(screen.getByText("0 checks in logic")).toBeTruthy();
    cleanup();
    meter({ kind: "unknown", done: 112, total: 273 });
    expect(screen.getByText("112 of 273")).toBeTruthy();
    expect(screen.getByText("41%")).toBeTruthy();
    expect(screen.queryByText(/Stuck/)).toBeNull();
    cleanup();
    meter({ kind: "unknown", done: 0, total: 0 });
    expect(screen.getByText("0%")).toBeTruthy();
    cleanup();
    meter({ kind: "finished" });
    expect(screen.getByText("Goal reached")).toBeTruthy();
  });

  it("shows nothing when hidden", () => {
    const { container } = meter({ kind: "hidden" });
    expect(container.querySelector(".gauge")).toBeNull();
  });
});

describe("ribbons recap", () => {
  const full: Omit<RecapProps, "motion"> = {
    visible: true, checks: { start: 48, now: 112, total: 273 }, bestGift: { item: "Hookshot", from: "Mara" },
    longestStuck: "23:00", topSender: { name: "Mara", count: 14 }, sentOut: 12,
  };

  it("shows a tile per line while visible", () => {
    render(Recap, { ...full, motion: false });
    expect(screen.getByText("Session recap")).toBeTruthy();
    expect(screen.getByText("+64")).toBeTruthy();
    expect(screen.getByText("checks · 48 → 112 of 273")).toBeTruthy();
    expect(screen.getByText("23:00")).toBeTruthy();
    expect(screen.getByText("Best gift")).toBeTruthy();
    expect(screen.getByText("from Mara")).toBeTruthy();
    expect(screen.getByText("items from Mara, your MVP")).toBeTruthy();
    expect(screen.getByText("items you sent out")).toBeTruthy();
    expect(screen.queryByText("Nothing to report yet.")).toBeNull();
  });

  it.each(["checks", "bestGift", "longestStuck", "topSender", "sentOut"] as const)("leaves out %s when it is null", (line) => {
    const { container } = render(Recap, { ...full, [line]: null, motion: false });
    expect(container.querySelectorAll(".tile")).toHaveLength(4);
  });

  it("says so when every line is null, and hides when not visible", () => {
    const empty = { checks: null, bestGift: null, longestStuck: null, topSender: null, sentOut: null, motion: false };
    render(Recap, { visible: true, ...empty });
    expect(screen.getByText("Nothing to report yet.")).toBeTruthy();
    cleanup();
    const { container } = render(Recap, { ...full, visible: false, motion: false });
    expect(container.querySelector("section")).toBeNull();
  });
});
