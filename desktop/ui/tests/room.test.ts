// polish-room: which locations a tracker snapshot just checked; the Tracker plays its moment from this.
import { describe, expect, it } from "vitest";
import type { SessionView } from "../src/lib/api";
import { checkedSince, snapshot } from "../src/lib/checked";
import { Fake } from "../src/lib/fake/fake";

const session = (fake: Fake) => (fake as unknown as { session: SessionView }).session;

describe("checkedSince", () => {
  const room = () => { const f = new Fake({ delayMs: 0, now: () => 0 }); f.connect(); return f; };

  it("treats the first snapshot as a baseline", () => {
    expect(checkedSince(null, snapshot(session(room())))).toBeNull();
  });

  it("finds a check the Available filter drops once it is done", () => {
    const f = room();
    const before = snapshot(session(f));
    f.checkLocations(2);
    const ids = checkedSince(before, snapshot(session(f)));
    expect(ids).toHaveLength(2);
    for (const id of ids!) expect(before.done.get(id)).toBe(false);
  });

  it("finds a check that stays on screen under All, marked done", () => {
    const f = room();
    f.backend.setTrackerFilter("all");
    const before = snapshot(session(f));
    f.checkLocations(1);
    const after = snapshot(session(f));
    const ids = checkedSince(before, after)!;
    expect(ids).toHaveLength(1);
    expect(after.done.get(ids[0])).toBe(true);
  });

  it("finds a check that appears under Done", () => {
    const f = room();
    f.backend.setTrackerFilter("done");
    const before = snapshot(session(f));
    f.checkLocations(1);
    const after = snapshot(session(f));
    const ids = checkedSince(before, after)!;
    expect(ids).toHaveLength(1);
    expect(before.done.has(ids[0])).toBe(false);
    expect(after.done.get(ids[0])).toBe(true);
  });

  it("finds nothing when the count did not grow", () => {
    const f = room();
    const s = snapshot(session(f));
    expect(checkedSince(s, snapshot(session(f)))).toEqual([]);
  });

  it("treats a filter change and a reconnect as baselines", () => {
    const f = room();
    const before = snapshot(session(f));
    f.backend.setTrackerFilter("all");
    expect(checkedSince(before, snapshot(session(f)))).toBeNull();
    const reconnecting = snapshot({ ...session(f), status: { kind: "reconnecting" } });
    expect(checkedSince(reconnecting, snapshot(session(f)))).toBeNull();
  });
});
