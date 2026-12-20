// library-frontend: the consoles the Library groups games by, and the helpers its cards and drawer share.
import type { InstalledWorld, LibraryFile, LibraryGame, ListedWorld, Platform, RecipeGame } from "./api";

export const PLATFORMS: { id: Platform; label: string; short: string; icon: string; from: string; to: string }[] = [
  { id: "pc", label: "PC", short: "PC", icon: "monitor", from: "#17805e", to: "#0c5a42" },
  { id: "nes", label: "NES", short: "NES", icon: "gamepad", from: "#b03a2e", to: "#7a1f17" },
  { id: "snes", label: "Super Nintendo", short: "SNES", icon: "gamepad", from: "#6a4fc4", to: "#43308f" },
  { id: "n64", label: "Nintendo 64", short: "N64", icon: "gamepad", from: "#c0571a", to: "#8a3a0c" },
  { id: "gb", label: "Game Boy", short: "GB", icon: "gamepad", from: "#5f6b2a", to: "#3c4517" },
  { id: "gbc", label: "Game Boy Color", short: "GBC", icon: "gamepad", from: "#a0397a", to: "#6e2253" },
  { id: "gba", label: "Game Boy Advance", short: "GBA", icon: "gamepad", from: "#2f63b8", to: "#1d4185" },
  { id: "sms", label: "Master System", short: "SMS", icon: "gamepad", from: "#1f7a8c", to: "#13505c" },
  { id: "other", label: "Other games", short: "Other", icon: "gamepad", from: "#6b6355", to: "#48423a" },
];
export const platformInfo = (id: Platform) => PLATFORMS.find((p) => p.id === id) ?? PLATFORMS[PLATFORMS.length - 1];

/** A card's or the drawer's status pill: `ready` is the accent colour, `needs` a call to action, `off` dimmed,
 *  `quiet` a community game's plain pill. */
export type Status = { kind: "ready" | "needs" | "off" | "quiet"; text: string };
/** A community game: on the community list, installed, or both. */
export type CommunityGame = { listed: ListedWorld | null; installed: InstalledWorld | null };
/** One card: a ROM game (`rom`), a PC game (`recipe`) or a community game (`community`). */
export type Entry = { key: string; name: string; title: string; description: string; platform: Platform; status: Status; rom?: LibraryGame; recipe?: RecipeGame; community?: CommunityGame;
  /** pc-installed: the folder Steam installed the game in, when it is found there. */
  steam?: string };

export const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;
/** The ROM's own name, then what to add: "in SNES.zip · header removed". */
export const nameOf = (file: LibraryFile) => file.entry ?? fileName(file.path);
export const suffixOf = (file: LibraryFile) =>
  [file.entry ? `in ${fileName(file.path)}` : "", file.note ?? ""].filter(Boolean).join(" · ");
export const where = (file: LibraryFile) => (file.entry ? `${file.path} › ${file.entry}` : file.path);
