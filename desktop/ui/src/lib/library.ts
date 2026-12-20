// community-library: the Library's one list of official and community games, and its filters.
import type { CommunityView, LibraryGame, Platform, RecipeGame, RecipeStatus } from "./api";
import { type Entry, PLATFORMS, type Status } from "./platforms";

/** The sidebar's sections. */
export type Section = "installed" | "all" | "official" | "community";
export const SECTIONS: { id: Section; label: string }[] = [
  { id: "installed", label: "Installed" },
  { id: "all", label: "All games" },
  { id: "official", label: "Official games" },
  { id: "community", label: "Community games" },
];

const romStatus = (g: LibraryGame): Status =>
  g.playReady ? { kind: "ready", text: "Ready" }
  // finished-rom: the player still makes the ROM on its website; the drawer says where.
  : g.finishedRom && g.playSupported ? { kind: "needs", text: "Needs ROM" }
  : !g.playSupported ? { kind: "off", text: "Not supported" }
  : !g.checkable ? { kind: "off", text: "ROM can't be checked" }
  : { kind: "needs", text: "Needs ROM" };
/** pc-installed: a game with no ROM to find (no console), which only Steam can say is installed. */
const noRom = (g: LibraryGame) => g.platform === "other" || g.platform === "pc";
const pcStatus = (s: RecipeStatus): Status => {
  switch (s.kind) {
    case "ready": return { kind: "ready", text: "Ready" };
    case "notFound": return { kind: "needs", text: "Install in Steam" };
    case "found": case "setUpAgain": return { kind: "needs", text: "Set up" };
    case "mismatch": return { kind: "off", text: "Recipe doesn't match" };
    case "unsupported": return { kind: "off", text: "Not on this computer" };
  }
};

/** Every game once. A game Archipelago loaded from the player's worlds folder is a community game, never an
 *  official one, even when it has an official game's name; a listed game that isn't installed comes from the list alone. */
export function libraryEntries(games: LibraryGame[], recipes: RecipeGame[], community: CommunityView, steam: Record<string, string> = {}): Entry[] {
  const listed = community.list.kind === "ready" ? community.list.worlds : [];
  const installedNames = new Set(community.installed.map((w) => w.name ?? w.game));
  const installedIds = new Set(community.installed.flatMap((w) => (w.listId ? [w.listId] : [])));
  const entries: Entry[] = [
    ...games.filter((g) => !installedNames.has(g.name))
      .map((g): Entry => ({ key: "rom:" + g.name, name: g.name, title: g.title, description: g.description, platform: g.platform,
        // pc-installed: a PC game Steam installed shows as installed; a ROM game keeps its own status.
        status: steam[g.name] && noRom(g) ? { kind: "quiet", text: "Installed" } : romStatus(g), rom: g })),
    ...recipes.filter((r) => !installedNames.has(r.game))
      .map((r): Entry => ({ key: "pc:" + r.id, name: r.game, title: r.title, description: r.description, platform: "pc", status: pcStatus(r.status), recipe: r })),
    ...community.installed.map((w): Entry => {
      const l = listed.find((x) => x.id === w.listId) ?? null;
      return { key: "community:" + (w.listId ?? w.path), name: w.name ?? w.game, title: w.game, description: l?.description ?? "",
        platform: "other", status: { kind: "quiet", text: "Installed" }, community: { listed: l, installed: w } };
    }),
    ...listed.filter((l) => !installedIds.has(l.id) && !installedNames.has(l.game))
      .map((l): Entry => ({ key: "community:" + l.id, name: l.game, title: l.game, description: l.description,
        platform: "other", status: { kind: "quiet", text: "Community" }, community: { listed: l, installed: null } })),
  ];
  for (const e of entries) if (steam[e.name]) e.steam = steam[e.name];
  return entries;
}

/** Installed: an official ROM game whose ROM pallago found, an official game Steam installed, a PC game with a recipe
 *  once it is set up, every installed community game. */
export const isInstalled = (e: Entry) =>
  e.community ? e.community.installed !== null : e.rom ? e.rom.rom !== null || (!!e.steam && noRom(e.rom)) : e.status.kind === "ready";

export const inSection = (e: Entry, s: Section) =>
  s === "all" || (s === "installed" ? isInstalled(e) : s === "community" ? !!e.community : !e.community);

export const norm = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
/** The search box: the title or Archipelago's name for the game, accents and case ignored. */
export const matches = (e: Entry, query: string) => {
  const q = norm(query.trim());
  return norm(e.title).includes(q) || norm(e.name).includes(q);
};

/** The console menu: each console in `entries` with its count, in shelf order. Community games are under "Other games". */
export const consoles = (entries: Entry[]) =>
  PLATFORMS.map((p) => ({ id: p.id as Platform, label: p.label, count: entries.filter((e) => e.platform === p.id).length }))
    .filter((c) => c.count > 0);
