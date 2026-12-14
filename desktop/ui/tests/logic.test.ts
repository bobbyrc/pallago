import { describe, expect, it } from "vitest";
import { afterStatusChange, screenFor, type Destination } from "../src/lib/routing";
// twitch-screen:
import { backLabel } from "../src/lib/routing";
import { relativeTime } from "../src/lib/time";
import { emeraldSession } from "../src/lib/fake/sample";
import { isPatchFile, playerNameProblem } from "../src/lib/fake/fake";
import { currentOs, FIREWALL } from "../src/lib/os";
import type { ConnectionStatus } from "../src/lib/api";

const idle: ConnectionStatus = { kind: "idle" };
const connecting: ConnectionStatus = { kind: "connecting" };
const connected: ConnectionStatus = { kind: "connected" };
const reconnecting: ConnectionStatus = { kind: "reconnecting" };

describe("routing rule", () => {
  const join: Destination = { kind: "join", resume: null };
  it("shows an open destination first, then the tracker while in a room, else Home", () => {
    expect(screenFor(join, connected)).toBe("destination");
    expect(screenFor(null, connected)).toBe("tracker");
    expect(screenFor(null, reconnecting)).toBe("tracker");
    expect(screenFor(null, connecting)).toBe("home");
    expect(screenFor(null, { kind: "refused", message: "no" })).toBe("home");
    expect(screenFor(null, idle)).toBe("home");
  });
  it("closes a destination that joins once connected", () => {
    for (const d of [join, { kind: "host" }, { kind: "play", path: "/a.apemerald" }] as Destination[]) {
      expect(afterStatusChange(d, connecting, connected)).toBeNull();
    }
  });
  it("keeps the player file open, and ignores a reconnect", () => {
    expect(afterStatusChange({ kind: "playerFile" }, connecting, connected)).toEqual({ kind: "playerFile" });
    expect(afterStatusChange(join, reconnecting, connected)).toBe(join);
    expect(afterStatusChange(join, idle, connecting)).toBe(join);
  });
});

// twitch-screen: the stream screens open over the tracker and go back to it.
describe("stream screens from the tracker", () => {
  const stream: Destination[] = [{ kind: "overlay" }, { kind: "twitch" }];
  it("open over the tracker and go back to it", () => {
    for (const d of stream) {
      expect(screenFor(d, connected)).toBe("destination");
      expect(screenFor(d, reconnecting)).toBe("destination");
    }
    expect(screenFor(null, connected)).toBe("tracker");
  });
  it("stay open through a drop and a reconnect", () => {
    for (const d of stream) {
      expect(afterStatusChange(d, connected, reconnecting)).toBe(d);
      expect(afterStatusChange(d, reconnecting, connected)).toBe(d);
    }
  });
  it("label the back control Back in a room and Home out of one", () => {
    expect(backLabel(connected)).toBe("Back");
    expect(backLabel(reconnecting)).toBe("Back");
    expect(backLabel(idle)).toBe("Home");
    expect(backLabel(connecting)).toBe("Home");
  });
});

describe("relative time", () => {
  it("rounds down to minutes, hours and days", () => {
    expect(relativeTime(0, 59_000)).toBe("just now");
    expect(relativeTime(0, 60_000)).toBe("1 min ago");
    expect(relativeTime(0, 3_600_000)).toBe("1 hr ago");
    expect(relativeTime(0, 86_400_000 * 2)).toBe("2 d ago");
  });
});

describe("the fake's sample session", () => {
  it("matches the Swift SampleData counts", () => {
    const s = emeraldSession(0, "all");
    expect([s.doneCount, s.totalCount]).toEqual([61, 194]);
    expect(s.regions.reduce((n, r) => n + r.available, 0)).toBe(14);
    expect(s.regions.slice(0, 3).map((r) => r.name)).toEqual(["Petalburg City", "Petalburg Woods", "Route 102"]);
    expect(s.activity.map((a) => a.item)).toEqual(["Hyper Potion", "Ice Beam", "Potion", "Hookshot", "Rare Candy"]);
  });
  it("filters checks but keeps whole-region counts", () => {
    const s = emeraldSession(0, "available");
    expect(s.regions).toHaveLength(5);
    const route = s.regions.find((r) => r.name === "Route 102")!;
    expect([route.checks.length, route.done, route.total]).toEqual([3, 9, 18]);
  });
  it("ports isPatchFile and playerNameProblem", () => {
    expect(isPatchFile("/x/AP_1.apemerald")).toBe(true);
    expect(isPatchFile("/x/a.apworld")).toBe(false);
    expect(isPatchFile("/x/notes.txt")).toBe(false);
    expect(playerNameProblem("Bridge")).toBeNull();
    expect(playerNameProblem(" Bridge")).toMatch(/space/);
    expect(playerNameProblem("a".repeat(17))).toMatch(/16/);
  });
});

describe("OS sentences", () => {
  it("adds a firewall sentence on Windows and Linux only", () => {
    expect(currentOs("", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")).toBe("windows");
    expect(currentOs("", "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)")).toBe("macos");
    expect(currentOs("", "Mozilla/5.0 (X11; Linux x86_64)")).toBe("linux");
    expect(currentOs("?os=windows", "Macintosh")).toBe("windows");
    expect(FIREWALL.macos).toBe("");
    expect(FIREWALL.windows).toMatch(/allow/);
    expect(FIREWALL.linux).toMatch(/38281/);
  });
});
