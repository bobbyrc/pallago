// placeholders: a game with no box art gets a generated cover, never an empty grey box.
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/svelte";
import CoverArt, { coverColour, coverHue } from "../src/lib/CoverArt.svelte";
import type { Cover } from "../src/lib/api";

afterEach(cleanup);

// WCAG contrast of white text on a `#rrggbb` field.
const contrastWithWhite = (hex: string) => {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255)
    .map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 1.05 / (0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05);
};
const names = Array.from({ length: 300 }, (_, i) => `Game number ${i}`);

describe("generated cover colour", () => {
  it("is the same every time for one name", () => {
    expect(coverColour("Pokemon Emerald")).toBe(coverColour("Pokemon Emerald"));
    expect(coverColour("Pokemon Emerald", true)).toBe(coverColour("Pokemon Emerald", true));
    expect(coverHue("Terraria")).toBe(coverHue("Terraria"));
  });

  it("differs between names", () => {
    expect(coverColour("Pokemon Emerald")).not.toBe(coverColour("Pokemon Ruby"));
    // Spread over the wheel, not bunched: 300 names land on many distinct hues.
    expect(new Set(names.map(coverHue)).size).toBeGreaterThan(150);
  });

  it("keeps white title text at 4.5:1 or better in both themes, for every hue", () => {
    for (const n of names) {
      expect(contrastWithWhite(coverColour(n))).toBeGreaterThanOrEqual(4.5);
      expect(contrastWithWhite(coverColour(n, true))).toBeGreaterThanOrEqual(4.5);
    }
  });
});

describe("CoverArt", () => {
  const none = () => Promise.resolve(null);

  it("prints the title and the console, with no source label or glyph", async () => {
    const { container } = render(CoverArt, { name: "Super Metroid", platform: "snes", load: none });
    await waitFor(() => expect(container.querySelector(".fallback .title")?.textContent).toBe("Super Metroid"));
    expect(container.querySelector(".fallback .short")?.textContent).toBe("SNES");
    expect(container.querySelector(".fallback svg")).toBeNull();
    expect(container.querySelector<HTMLElement>(".fallback")!.style.getPropertyValue("--field")).toBe(coverColour("Super Metroid"));
  });

  // The words say the lookup is over, so they never show over a game whose art is still on its way.
  it("says the artwork is not available only once the lookup found none", async () => {
    let finish!: (v: null) => void;
    const { container } = render(CoverArt, { name: "Tiny", platform: "snes", load: () => new Promise<null>((r) => { finish = r; }) });
    expect(container.querySelector(".fallback .title")?.textContent).toBe("Tiny");
    expect(container.querySelector(".missing")).toBeNull();
    finish(null);
    await waitFor(() => expect(container.querySelector(".fallback .missing")?.textContent).toBe("Artwork not available"));
    expect(container.querySelector(".fallback")?.getAttribute("aria-hidden")).toBe("true");
  });

  it("says so when the image it was given doesn't load", async () => {
    const { container } = render(CoverArt, { name: "Tiny", platform: "snes", load: async () => ({ image: "data:broken", source: "igdb" as const }) });
    await waitFor(() => expect(container.querySelector("img")).not.toBeNull());
    expect(container.querySelector(".missing")).toBeNull();
    await fireEvent.error(container.querySelector("img")!);
    await waitFor(() => expect(container.querySelector(".missing")?.textContent).toBe("Artwork not available"));
  });

  it("tags PC games and leaves games of no known console untagged", async () => {
    const pc = render(CoverArt, { name: "Stardew Valley", platform: "pc", load: none });
    await waitFor(() => expect(pc.container.querySelector(".short")?.textContent).toBe("PC"));
    cleanup();
    const other = render(CoverArt, { name: "Tiny", platform: "other", load: none });
    await waitFor(() => expect(other.container.querySelector(".title")).not.toBeNull());
    expect(other.container.querySelector(".short")).toBeNull();
  });

  it("sets a long title a step smaller, still whole for the clamp to cut", async () => {
    const long = "Super Metroid & A Link to the Past Crossover";
    const { container } = render(CoverArt, { name: "SMZ3", title: long, platform: "snes", load: none });
    await waitFor(() => expect(container.querySelector(".title")?.textContent).toBe(long));
    expect(container.querySelector(".title")!.classList.contains("long")).toBe(true);
    cleanup();
    const short = render(CoverArt, { name: "Tiny", platform: "other", load: none });
    await waitFor(() => expect(short.container.querySelector(".title")!.classList.contains("long")).toBe(false));
  });

  it("shows the generated cover while the real one loads, and again when it fails to load", async () => {
    let resolve!: (c: Cover | null) => void;
    const load = () => new Promise<Cover | null>((r) => (resolve = r));
    const { container } = render(CoverArt, { name: "Pokemon Emerald", platform: "gba", load });
    await waitFor(() => expect(container.querySelector(".fallback .title")?.textContent).toBe("Pokemon Emerald"));
    resolve({ image: "data:image/png;base64,broken", source: "libretro" });
    const img = await waitFor(() => { const el = container.querySelector("img"); expect(el).not.toBeNull(); return el!; });
    await fireEvent.error(img);
    await waitFor(() => expect(container.querySelector("img")).toBeNull());
    expect(container.querySelector(".fallback .title")?.textContent).toBe("Pokemon Emerald");
  });
});
