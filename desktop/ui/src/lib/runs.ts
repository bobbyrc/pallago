// The Runs page's words for one run: who it is with, when, what its button does, and its pill.
import type { SavedGame } from "./api";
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

export const metaOf = (g: SavedGame, now: number) => [g.game, whoWith(g), whenOf(g, now)].filter(Boolean).join(" · ");

/** The row's button: Open for a run that is starting, then Invite, Start, Continue. */
export function actionOf(g: SavedGame): { text: string; name: string } {
  if (g.starting) return { text: "Open", name: `Open ${g.title}` };
  if (g.collecting) return { text: "Invite friends", name: `Invite friends to ${g.title}` };
  if (g.playedMs === null) return { text: "Start", name: `Start ${g.title}` };
  return { text: "Continue", name: `Continue ${g.title}` };
}

export function pillOf(g: SavedGame): { text: string; icon?: string } | null {
  if (g.starting) return { text: "Starting…" };
  if (g.collecting) return { text: "Inviting friends" };
  if (g.finished) return { text: "Finished", icon: "check" };
  return null;
}

/** Where the run runs. A joined run is set up by a friend, so the details show that instead. */
export const runsOn = (g: SavedGame) => (g.website ? "archipelago.gg" : g.collecting ? "Not chosen yet" : "This computer");
