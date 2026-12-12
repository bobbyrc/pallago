// The sample Emerald session, ported from app/Sources/PallagoCore/SampleData.swift, plus the region
// grouping, sorting and filtering the core does (Regions.swift), so the fake sends what the core would.
import type { ActivityView, CheckView, RegionView, SessionView, TrackerFilter } from "../api";

const compare = (a: string, b: string) => a.localeCompare(b, "en", { numeric: true, sensitivity: "base" });

export interface SampleOptions {
  /** Ids of every check marked done, or all of them for a finished game. */
  finished?: boolean;
}

/** Every region with all its checks, in the core's order. */
export function emeraldRegions({ finished = false }: SampleOptions = {}): RegionView[] {
  // name, total checks, checks done, label for the first check (the rest are "Item n")
  const regions: [string, number, number, string][] = [
    ["Littleroot Town", 6, 6, "Starter Bag"],
    ["Route 101", 6, 6, "Item"],
    ["Oldale Town", 5, 5, "Poke Mart"],
    ["Route 102", 18, 9, "Item"],
    ["Petalburg City", 20, 6, "Gym Leader"],
    ["Rustboro City", 20, 8, "Devon Scientist"],
    ["Petalburg Woods", 16, 4, "Item"],
    ["Route 104", 17, 5, "Item"],
    ["Route 116", 16, 3, "Item"],
    ["Dewford Town", 15, 4, "Item"],
    ["Granite Cave", 22, 3, "Item"],
    ["Mt. Chimney", 33, 2, "Item"],
  ];
  // how many of each region's not-done checks are reachable in the demo
  const reachable: Record<string, number> = {
    "Route 102": 3, "Petalburg City": 3, "Rustboro City": 3, "Petalburg Woods": 3, "Route 104": 2,
  };
  let id = 1;
  const built = regions.map(([name, total, done, first]) => {
    const checks: CheckView[] = [];
    for (let i = 1; i <= total; i++) {
      const isDone = finished || i <= done;
      const available = !isDone && i - done <= (reachable[name] ?? 0);
      checks.push({ id: id++, name: i === 1 ? first : `Item ${i}`, done: isDone, available });
    }
    checks.sort((a, b) =>
      a.done !== b.done ? (a.done ? 1 : -1)
        : a.available !== b.available ? (a.available ? -1 : 1)
          : compare(a.name, b.name) || a.id - b.id);
    return {
      name,
      done: checks.filter((c) => c.done).length,
      available: checks.filter((c) => c.available).length,
      total,
      checks,
    };
  });
  const isFinished = (r: RegionView) => r.total > 0 && r.done === r.total;
  return built.sort((a, b) =>
    (a.available > 0) !== (b.available > 0) ? (a.available > 0 ? -1 : 1)
      : isFinished(a) !== isFinished(b) ? (isFinished(a) ? 1 : -1)
        : compare(a.name, b.name));
}

/** Keeps the checks matching the filter and drops regions left empty. Region counts stay whole. */
export function filterRegions(regions: RegionView[], filter: TrackerFilter): RegionView[] {
  if (filter === "all") return regions;
  const keep = (c: CheckView) => (filter === "available" ? c.available : filter === "left" ? !c.done : c.done);
  return regions
    .map((r) => ({ ...r, checks: r.checks.filter(keep) }))
    .filter((r) => r.checks.length > 0);
}

/** Newest first, one minute apart, the newest a minute ago. */
export function emeraldActivity(now: number): ActivityView[] {
  const entries: [ActivityView["kind"], string, string][] = [
    ["received", "Hyper Potion", "Bridge"],
    ["sent", "Ice Beam", "Mara"],
    ["received", "Potion", "Server"],
    ["sent", "Hookshot", "Mara"],
    ["received", "Rare Candy", "Mara"],
  ];
  return entries.map(([kind, item, otherPlayer], i) => ({
    id: entries.length - i, kind, item, otherPlayer, atMs: now - (i + 1) * 60_000,
  }));
}

export function emeraldSession(now: number, filter: TrackerFilter = "available", options: SampleOptions = {}): SessionView {
  const all = emeraldRegions(options);
  const doneCount = all.reduce((n, r) => n + r.done, 0);
  const totalCount = all.reduce((n, r) => n + r.total, 0);
  return {
    status: { kind: "connected" },
    room: "archipelago.gg:38281",
    game: "Pokemon Emerald",
    slotName: "Bridge",
    doneCount,
    totalCount,
    finished: totalCount > 0 && doneCount === totalCount,
    availability: { kind: "ready" },
    filter,
    regions: filterRegions(all, filter),
    activity: emeraldActivity(now),
  };
}
