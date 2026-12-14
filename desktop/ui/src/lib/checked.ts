// polish-room: which locations a tracker snapshot just checked, found by comparing it with the one before.
// The first snapshot, one after a reconnect and one after the filter changes are baselines: nothing is new.
import type { SessionView } from "./api";

export interface Snapshot {
  /** The filter and the connection; a snapshot is only compared with one that has the same key. */
  key: string;
  connected: boolean;
  doneCount: number;
  /** Every check the snapshot shows: id -> done. */
  done: Map<number, boolean>;
  /** Check id -> its region's name. */
  region: Map<number, string>;
}

export function snapshot(s: SessionView): Snapshot {
  const done = new Map<number, boolean>(), region = new Map<number, string>();
  for (const r of s.regions) for (const c of r.checks) { done.set(c.id, c.done); region.set(c.id, r.name); }
  return { key: `${s.filter}|${s.status.kind}`, connected: s.status.kind === "connected", doneCount: s.doneCount, done, region };
}

/** The ids `next` checked since `prev`, or null when `next` is a baseline. A check the new snapshot no
 * longer shows counts as checked only as far as the done count grew (the "available" and "left" filters
 * drop a check once it is done); under "done" a checked location is one that newly appears, done. */
export function checkedSince(prev: Snapshot | null, next: Snapshot): number[] | null {
  if (!prev || !next.connected || prev.key !== next.key) return null;
  const gained = next.doneCount - prev.doneCount;
  if (gained <= 0) return [];
  const sure: number[] = [], dropped: number[] = [];
  for (const [id, was] of prev.done) {
    if (was) continue;
    const now = next.done.get(id);
    if (now === true) sure.push(id);
    else if (now === undefined) dropped.push(id);
  }
  for (const [id, now] of next.done) if (now && !prev.done.has(id)) sure.push(id);
  return [...sure, ...dropped].slice(0, Math.max(gained, sure.length));
}
