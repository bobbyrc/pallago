// community-library: the Library's one list of official and community games.
import { describe, expect, it } from "vitest";
import type { CommunityView, InstalledWorld, LibraryGame, ListedWorld, RecipeGame } from "../src/lib/api";
import { consoles, inSection, isInstalled, libraryEntries, matches } from "../src/lib/library";
import { Fake } from "../src/lib/fake/fake";

const game = (name: string, more: Partial<LibraryGame> = {}): LibraryGame => ({
  name, title: name, description: "", checkable: true, rom: null, playReady: false, patch: null, patchFileEndings: [],
  playSupported: true, platform: "gba", parts: [], finishedRom: null, ...more,
});
const listed = (id: string, gameName: string): ListedWorld => ({
  id, game: gameName, description: `About ${gameName}.`, authors: ["Ann"], version: "1.0.0", repo: `o/${id}`, size: 1000, installedVersion: null,
});
const installed = (gameName: string, more: Partial<InstalledWorld> = {}): InstalledWorld => ({
  path: `/w/${gameName}.apworld`, game: gameName, name: gameName, version: "1.0.0", repo: null, fromFile: null, update: null, listId: null, error: null, unchecked: false, ...more,
});
const view = (worlds: ListedWorld[], inst: InstalledWorld[] = []): CommunityView => ({
  installed: inst, list: { kind: "ready", worlds, fetchedAt: 0, stale: false }, showAfterDark: false, showNonGames: false, busy: null, checking: false, changed: null,
});
const recipe = (id: string, gameName: string, ready: boolean): RecipeGame =>
  ({ id, game: gameName, title: gameName, description: "", status: ready ? { kind: "ready" } : { kind: "notFound" } } as RecipeGame);

describe("Library origins", () => {
  // The helper lists every world it loaded, so an installed community game is also in the official list.
  const games = [game("Pokemon Emerald", { rom: { path: "/r/e.gba", entry: null, note: null } }), game("Tiny", { platform: "other", playSupported: false }), game("Super Metroid", { platform: "snes" })];
  const community = view(
    [listed("tiny", "Tiny"), listed("hat", "A Hat in Time")],
    [installed("Tiny", { listId: "tiny", repo: "o/tiny" }), installed("Loose World", { fromFile: "loose.apworld" })],
  );
  const entries = libraryEntries(games, [recipe("sdv", "Stardew Valley", true), recipe("ror", "Risk of Rain 2", false)], community);
  const byName = (n: string) => entries.filter((e) => e.name === n);

  it("keeps official games official", () => {
    expect(byName("Pokemon Emerald")).toHaveLength(1);
    expect(byName("Pokemon Emerald")[0].community).toBeUndefined();
  });
  it("shows a listed game that isn't installed from the list alone", () => {
    const [hat] = byName("A Hat in Time");
    expect(hat.community).toEqual({ listed: community.list.kind === "ready" ? community.list.worlds[1] : null, installed: null });
    expect(hat.status).toEqual({ kind: "quiet", text: "Community" });
    expect(hat.platform).toBe("other");
  });
  it("shows an installed community game once, as community, never as official", () => {
    expect(byName("Tiny")).toHaveLength(1);
    expect(byName("Tiny")[0].community?.installed?.listId).toBe("tiny");
    expect(byName("Tiny")[0].community?.listed?.id).toBe("tiny");
    expect(byName("Tiny")[0].status.text).toBe("Installed");
  });
  it("shows an installed game that is on no list and shadows no official game", () => {
    expect(byName("Loose World")).toHaveLength(1);
    expect(byName("Loose World")[0].community?.listed).toBeNull();
  });
  it("lets a community game with an official game's name replace it, as Archipelago does", () => {
    const shadowing = libraryEntries(games, [], view([], [installed("Super Metroid", { fromFile: "sm.apworld" })]));
    expect(shadowing.filter((e) => e.name === "Super Metroid").map((e) => !!e.community)).toEqual([true]);
  });
  it("puts each kind in Installed by what it has", () => {
    const names = entries.filter(isInstalled).map((e) => e.name).sort();
    expect(names).toEqual(["Loose World", "Pokemon Emerald", "Stardew Valley", "Tiny"]);
  });
  // pc-installed: an official game Steam installed counts; a recipe game only once set up; a community game only with its apworld.
  it("counts a game Steam installed, and says so on every kind", () => {
    const steam = { "Hollow Knight": "/s/HK", "Risk of Rain 2": "/s/RoR2", "A Hat in Time": "/s/Hat" };
    const withSteam = libraryEntries([...games, game("Hollow Knight", { platform: "other", playSupported: false, checkable: false })],
      [recipe("ror", "Risk of Rain 2", false)], community, steam);
    const one = (n: string) => withSteam.find((e) => e.name === n)!;
    expect(one("Hollow Knight").status).toEqual({ kind: "quiet", text: "Installed" });
    expect([one("Hollow Knight"), one("Risk of Rain 2"), one("A Hat in Time")].map((e) => [e.steam, isInstalled(e)]))
      .toEqual([["/s/HK", true], ["/s/RoR2", false], ["/s/Hat", false]]);
    expect(one("Super Metroid").steam).toBeUndefined();
  });
  it("keeps a ROM game's own status even if Steam has a game of that name", () => {
    const rom = libraryEntries(games, [], view([]), { "Super Metroid": "/s/SM" }).find((e) => e.name === "Super Metroid")!;
    expect(rom.status).toEqual({ kind: "needs", text: "Needs ROM" });
    expect(isInstalled(rom)).toBe(false);
  });
  it("splits the sections by origin", () => {
    const count = (s: "installed" | "all" | "official" | "community") => entries.filter((e) => inSection(e, s)).length;
    expect([count("installed"), count("all"), count("official"), count("community")]).toEqual([4, 7, 4, 3]);
  });
  it("searches titles and Archipelago's names of both origins together", () => {
    const hits = (q: string) => entries.filter((e) => matches(e, q)).map((e) => e.name);
    expect(hits("hat in")).toEqual(["A Hat in Time"]);
    expect(hits("POKÉMON")).toEqual(["Pokemon Emerald"]);
    const titled = libraryEntries([game("Pokemon Emerald", { title: "Pokémon Emerald Version" })], [], view([listed("x", "Emerald Odyssey")]));
    expect(titled.filter((e) => matches(e, "emerald")).length).toBe(2);
    expect(titled.filter((e) => matches(e, "version")).map((e) => e.name)).toEqual(["Pokemon Emerald"]);
  });
  it("counts consoles in shelf order, with community games under Other games", () => {
    expect(consoles(entries)).toEqual([
      { id: "pc", label: "PC", count: 2 },
      { id: "snes", label: "Super Nintendo", count: 1 },
      { id: "gba", label: "Game Boy Advance", count: 1 },
      { id: "other", label: "Other games", count: 3 },
    ]);
    expect(consoles(entries.filter((e) => inSection(e, "community")))).toEqual([{ id: "other", label: "Other games", count: 3 }]);
  });
});

describe("Library community tools", () => {
  it("keeps an installed tool whatever the toggle says", async () => {
    const fake = new Fake({ scenario: "community", delayMs: 0, now: () => 0 });
    const backend = fake.backend;
    const tools = async () => {
      let v = await backend.community();
      for (let i = 0; v.list.kind !== "ready" && i < 50; i++) { await new Promise((r) => setTimeout(r, 0)); v = await backend.community(); }
      return libraryEntries([], [], v).filter((e) => e.key === "community:tracker").map(isInstalled);
    };
    expect(await tools()).toEqual([]);
    await backend.communityShowNonGames(true);
    expect(await tools()).toEqual([false]);
    await backend.communityInstall("tracker");
    await backend.communityShowNonGames(false);
    expect(await tools()).toEqual([true]);
  });
});

describe("Library community counts", () => {
  it("counts 18+ games only when they are shown", async () => {
    const fake = new Fake({ scenario: "libraryCommunity", delayMs: 0, now: () => 0 });
    const backend = fake.backend;
    const count = async () => {
      let v = await backend.community();
      for (let i = 0; v.list.kind !== "ready" && i < 50; i++) { await new Promise((r) => setTimeout(r, 0)); v = await backend.community(); }
      return libraryEntries([], [], v).filter((e) => inSection(e, "community")).length;
    };
    const hidden = await count();
    await backend.communityShowAfterDark(true);
    expect(await count()).toBeGreaterThan(hidden);
  });
});
