// The Runs page's words for one run: who it is with, when, what its button does, and its pill.
import type { SavedGame, SessionView } from "./api";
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

/** The runs as the page shows them: the live one first, with the session's counts. */
export function withLive(runs: SavedGame[], live: Live | null): SavedGame[] {
  if (!live?.run) return runs;
  const mine = { ...live.run, ...(live.total > 0 && { done: live.done, total: live.total }) };
  return [mine, ...runs.filter((g) => g.id !== mine.id)];
}

export const metaOf = (g: SavedGame, now: number, playing = false) => [g.game, whoWith(g), playing ? "playing now" : whenOf(g, now)].filter(Boolean).join(" · ");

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
