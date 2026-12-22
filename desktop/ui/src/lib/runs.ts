// The Runs page's words for one run: who it is with, when, what its button does, and its pill.
import type { RunsSort, SavedGame, SessionView } from "./api";
import { norm } from "./library";
import { relativeTime } from "./time";

export function whoWith(g: SavedGame): string {
  if (g.joined) return "Joined a friend's game";
  if (g.friends === null) return "By myself";
  const names = g.friends.map((f) => f.name);
  if (names.length === 0) return "With friends";
  if (names.length <= 2) return `With ${names.join(" and ")}`;
  return `With ${names[0]}, ${names[1]} and ${names.length - 2} more`;
}

export function whenOf(g: SavedGame, now: number): string {
  return g.playedMs !== null ? relativeTime(g.playedMs, now) : `made ${relativeTime(g.createdMs, now)}`;
}

/** The live connection as the first screen shows it: its saved run, if it is one, its name and the session's counts. */
export interface Live { run: SavedGame | null; name: string; reconnecting: boolean; done: number; total: number }

export function liveOf(session: SessionView | null, runs: SavedGame[] | null): Live | null {
  if (!session || !(session.status.kind === "connected" || session.status.kind === "reconnecting")) return null;
  const run = runs?.find((g) => g.live) ?? null;
  return { run, name: run?.title || session.game || "Your game", reconnecting: session.status.kind === "reconnecting", done: session.doneCount, total: session.totalCount };
}

/** The orders the Sort menu offers, in its order. */
export const SORTS: { id: RunsSort; label: string }[] = [
  { id: "recent", label: "Most recent" },
  { id: "progress", label: "Progress" },
  { id: "name", label: "Name" },
  { id: "game", label: "Game" },
];

// "en" on every computer: some languages count an accented letter as a letter of its own.
const { compare } = new Intl.Collator("en", { numeric: true, sensitivity: "base" });
const share = (g: SavedGame) => (g.total > 0 ? g.done / g.total : -1);
const ORDER: Record<RunsSort, (a: SavedGame, b: SavedGame) => number> = {
  recent: () => 0,
  progress: (a, b) => share(b) - share(a),
  name: (a, b) => compare(a.title, b.title),
  game: (a, b) => Number(!a.game) - Number(!b.game) || compare(a.game, b.game),
};
/** The runs in the chosen order; ties are most recent first. */
export function sortRuns(runs: SavedGame[], sort: RunsSort): SavedGame[] {
  const last = (g: SavedGame) => g.playedMs ?? g.createdMs;
  return [...runs].sort((a, b) => ORDER[sort](a, b) || last(b) - last(a));
}

/** The search box: the run's title or its game's, accents and case ignored, as on the Games page. */
export function foundBy(g: SavedGame, query: string): boolean {
  const q = norm(query.trim());
  return norm(g.title).includes(q) || norm(g.game).includes(q);
}

/** The runs as the page shows them: the live one first, with the session's counts. */
export function withLive(runs: SavedGame[], live: Live | null): SavedGame[] {
  if (!live?.run) return runs;
  const mine = { ...live.run, ...(live.total > 0 && { done: live.done, total: live.total }) };
  return [mine, ...runs.filter((g) => g.id !== mine.id)];
}

export const metaOf = (g: SavedGame, now: number, playing = false) => [g.game, whoWith(g), playing ? (g.running ? "playing now" : "connected") : whenOf(g, now)].filter(Boolean).join(" · ");

/** The row's button: Open for a run that is starting, then Open tracker while playing, then Invite, Start, Continue. */
export function actionOf(g: SavedGame, playing = false): { text: string; name: string } {
  if (g.starting) return { text: "Open", name: `Open ${g.title}` };
  if (playing) return { text: "Open tracker", name: `Open tracker for ${g.title}` };
  if (g.collecting) return { text: "Invite friends", name: `Invite friends to ${g.title}` };
  if (g.playedMs === null) return { text: "Start", name: `Start ${g.title}` };
  return { text: "Continue", name: `Continue ${g.title}` };
}

export function pillOf(g: SavedGame, live: Live | null = null): { text: string; icon?: string; style?: "accent" | "muted"; dot?: string } | null {
  if (g.starting) return { text: "Starting…" };
  if (live?.run?.id === g.id) return live.reconnecting ? { text: "Reconnecting…", dot: "var(--amber)", style: "muted" } : { text: "Connected", dot: "var(--accent)" };
  if (g.collecting) return { text: "Inviting friends" };
  if (g.finished) return { text: "Finished", icon: "check" };
  return null;
}

/** Where the run runs. A joined run is set up by a friend, so the details show that instead. */
export const runsOn = (g: SavedGame) => (g.website ? "archipelago.gg" : g.collecting ? "Not chosen yet" : "This computer");
