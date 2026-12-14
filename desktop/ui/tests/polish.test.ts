// polish: the shared motion layer: Home's card rows, the key-item banners and the goal card.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { setReducedMotion } from "./jsdom-motion";
import Celebration from "../src/lib/Celebration.svelte";
import { Fake } from "../src/lib/fake/fake";
import { homeColumns } from "../src/lib/routing";
import { burst, CAP, liveParticles, rain } from "../src/lib/particles";

describe("Home's cards", () => {
  it("stay one row up to five, and fall into even rows past that", () => {
    expect([1, 4, 5, 6, 7, 8].map(homeColumns)).toEqual([1, 4, 5, 3, 4, 4]);
  });
});

describe("the celebration layer", () => {
  let fake: Fake;
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    fake = new Fake({ delayMs: 0, now: () => 0 });
    render(Celebration, { backend: fake.backend });
  });
  afterEach(() => { cleanup(); vi.useRealTimers(); setReducedMotion(true); document.querySelectorAll(".particle").forEach((p) => p.remove()); });

  const key = (item: string, from: string) => fake.moment({ kind: "keyItem", item, from, itemKind: "progression" });
  const banner = () => document.querySelector(".banner")?.textContent?.replace(/\s+/g, " ").trim() ?? "";
  const next = async () => { await vi.advanceTimersByTimeAsync(2500); await vi.advanceTimersByTimeAsync(300); };

  it("shows a key item with its sender, then the next one", async () => {
    key("Surf", "Mara");
    key("Mach Bike", "Jun");
    await vi.advanceTimersByTimeAsync(0);
    expect(banner()).toBe("Surf Key item from Mara");
    await next();
    expect(banner()).toBe("Mach Bike Key item from Jun");
    await next();
    expect(banner()).toBe("");
  });

  it("gives a key item that lands between two banners its full time", async () => {
    setReducedMotion(false);   // with motion on there is a short gap between banners
    key("Surf", "Mara");
    await vi.advanceTimersByTimeAsync(2500 + 100);   // Surf has gone; still inside the gap
    key("Lamp", "Jun");
    await vi.advanceTimersByTimeAsync(200);   // the gap ends and Lamp shows
    expect(banner()).toBe("Lamp Key item from Jun");
    await vi.advanceTimersByTimeAsync(2200);   // Lamp keeps its own full time
    expect(banner()).toBe("Lamp Key item from Jun");
    await vi.advanceTimersByTimeAsync(600);
    expect(banner()).toBe("");
  });

  it("collapses more than three waiting banners into one", async () => {
    key("Surf", "Mara");
    for (const [item, from] of [["Mach Bike", "Jun"], ["Devon Scope", "Sam"], ["Hookshot", "Mara"]]) key(item, from);
    await vi.advanceTimersByTimeAsync(0);
    expect(banner()).toBe("Surf Key item from Mara");
    key("Lamp", "Jun");   // a fourth waiting: all four become one
    await next();
    expect(banner()).toBe("4 key items From Jun, Sam and Mara");
    await next();
    expect(banner()).toBe("");
  });

  it("shows the goal once, takes focus, and gives it back on Enter or Escape", async () => {
    const before = document.createElement("button");
    document.body.appendChild(before);
    before.focus();
    fake.moment({ kind: "goal", game: "Pokemon Emerald", slotName: "Bridge", checks: 194, total: 194, itemsSent: 87 });
    const dialog = await screen.findByRole("dialog", { name: "Goal complete!" });
    expect(document.activeElement).toBe(dialog);
    expect(dialog.textContent).toContain("Pokemon Emerald, as Bridge");
    expect(dialog.textContent).toContain("194");   // reduce motion: the final numbers at once
    expect(dialog.textContent).toContain("87");
    await fireEvent.keyDown(dialog, { key: "Escape" });
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(before);
    before.remove();
  });

  it("creates no particle with reduce motion on", async () => {
    key("Surf", "Mara");
    fake.moment({ kind: "goal", game: "G", slotName: "S", checks: 1, total: 1, itemsSent: 0 });
    await vi.advanceTimersByTimeAsync(1000);
    burst(10, 10);
    rain(20);
    expect(document.querySelectorAll(".particle").length).toBe(0);
  });

  it("caps particles at 150 when motion is on", () => {
    setReducedMotion(false);
    burst(10, 10, 100);
    rain(100);
    expect(document.querySelectorAll(".particle").length).toBe(CAP);
    expect(liveParticles()).toBe(CAP);
  });
});
