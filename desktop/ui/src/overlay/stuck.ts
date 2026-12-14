// The stuck meter and the recap, theme-independent: what each shows, from the feed and the clock.
import type { FeedStats, FeedStuck, RecapProps, StuckState } from "./types";

/** "4:12", or "1:02:03" past an hour. */
export function formatDuration(ms: number) {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = String(total % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
}

/** The meter appears only after `minutes` stuck; before that it counts checks in logic (none). */
export function stuckState(stuck: FeedStuck | null, connected: boolean, now: number, minutes: number): StuckState {
  if (!connected || !stuck) return { kind: "hidden" };
  if (stuck.kind !== "stuck") return stuck;
  const elapsedMs = Math.max(0, now - stuck.sinceMs);
  if (elapsedMs < minutes * 60_000) return { kind: "moving", inLogic: 0 };
  return { kind: "stuck", elapsedMs, elapsed: formatDuration(elapsedMs), waitingOn: stuck.waitingOn.slice(0, 2) };
}

/** The recap's lines; a line with nothing to say is null. The current stuck stretch counts toward the longest. */
export function recapLines(stats: FeedStats | null, stuck: FeedStuck | null, now: number): Omit<RecapProps, "visible" | "motion"> {
  if (!stats) return { checks: null, bestGift: null, longestStuck: null, topSender: null, sentOut: null };
  const ongoing = stuck?.kind === "stuck" ? Math.max(0, now - stuck.sinceMs) : 0;
  const longest = stats.longestStuckMs === null ? 0 : Math.max(stats.longestStuckMs, ongoing);
  return {
    checks: stats.checksAtStart === null || stats.total === 0 ? null
      : { start: stats.checksAtStart, now: stats.checksNow, total: stats.total },
    bestGift: stats.bestGift,
    longestStuck: longest >= 1000 ? formatDuration(longest) : null,
    topSender: stats.topSender,
    sentOut: stats.sentOut > 0 ? stats.sentOut : null,
  };
}
