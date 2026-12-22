import { describe, expect, it } from "vitest";
import { afterStatusChange, backLabel, chatOnScreen, onRetroarchClosed, screenFor, type Destination, type Where } from "../src/lib/routing";
import { relativeTime } from "../src/lib/time";
import { emeraldSession } from "../src/lib/fake/sample";
import { Fake, isPatchFile, playerNameProblem } from "../src/lib/fake/fake";
import { currentOs, FIREWALL } from "../src/lib/os";
import type { Backend, ConnectionStatus, HostPhase, SavedGame, SessionView } from "../src/lib/api";
import { guardJoins, type Leave } from "../src/lib/leave";
import { actionOf, liveOf, metaOf, pillOf, withLive, type Live } from "../src/lib/runs";

const idle: ConnectionStatus = { kind: "idle" };
const connecting: ConnectionStatus = { kind: "connecting" };
const connected: ConnectionStatus = { kind: "connected" };
const reconnecting: ConnectionStatus = { kind: "reconnecting" };
const refused: ConnectionStatus = { kind: "refused", message: "no" };

const join: Destination = { kind: "join", resume: null };
const where = (destination: Destination | null, page: Where["page"] = null, away = false): Where => ({ destination, page, away });

describe("chat on screen", () => {
  it("is seen only on the tracker with the chat section open", () => {
    expect(chatOnScreen("home", "chat")).toBe(false);
    expect(chatOnScreen("destination", "chat")).toBe(false);
    expect(chatOnScreen("tracker", "items")).toBe(false);
    expect(chatOnScreen("tracker", "chat")).toBe(true);
  });
});

describe("routing rule", () => {
  it("shows an open destination first, then the tracker while in a room and not away, else Home", () => {
    expect(screenFor(join, connected, false)).toBe("destination");
    expect(screenFor(join, connected, true)).toBe("destination");
    expect(screenFor(null, connected, false)).toBe("tracker");
    expect(screenFor(null, reconnecting, false)).toBe("tracker");
    expect(screenFor(null, connected, true)).toBe("home");
    expect(screenFor(null, connecting, false)).toBe("home");
    expect(screenFor(null, refused, false)).toBe("home");
    expect(screenFor(null, idle, false)).toBe("home");
  });
  it("closes a destination that joins once connected, and comes back to the tracker", () => {
    for (const d of [join, { kind: "host" }, { kind: "play", path: "/a.apemerald" }] as Destination[]) {
      expect(afterStatusChange(where(d, "games", true), connecting, connected)).toEqual({ destination: null, page: "games", away: false });
    }
  });
  it("keeps the player file, starting and inviting screens open when joined", () => {
    for (const d of [{ kind: "playerFile" }, { kind: "starting", id: "g1", fromSolo: false }, { kind: "inviting", id: "g1" }] as Destination[]) {
      expect(afterStatusChange(where(d), connecting, connected).destination).toBe(d);
    }
  });
  it("ignores a reconnect and a connecting start", () => {
    const w = where(join);
    expect(afterStatusChange(w, reconnecting, connected)).toBe(w);
    expect(afterStatusChange(w, idle, connecting)).toBe(w);
  });
  it("lands on Runs when the tracker loses its room", () => {
    expect(afterStatusChange(where(null, "games"), connected, idle)).toEqual({ destination: null, page: "runs", away: false });
    expect(afterStatusChange(where(null, "games"), reconnecting, refused)).toEqual({ destination: null, page: "runs", away: false });
  });
  it("leaves the page alone when the tracker was not on screen", () => {
    const away = where(null, "games", true);
    const opened = where(join, "games");
    expect(afterStatusChange(away, connected, idle)).toBe(away);
    expect(afterStatusChange(opened, connected, idle)).toBe(opened);
  });
  it("clears away on a new connection, and keeps it through a reconnect", () => {
    expect(afterStatusChange(where(null, "runs", true), connecting, connected)).toEqual({ destination: null, page: "runs", away: false });
    const away = where(null, "runs", true);
    expect(afterStatusChange(away, connected, reconnecting)).toBe(away);
  });
});

// twitch-screen: the stream screens open over the tracker and go back to it.
describe("stream screens from the tracker", () => {
  const stream: Destination[] = [{ kind: "overlay" }, { kind: "twitch" }];
  it("open over the tracker and go back to it", () => {
    for (const d of stream) {
      expect(screenFor(d, connected, false)).toBe("destination");
      expect(screenFor(d, reconnecting, false)).toBe("destination");
    }
    expect(screenFor(null, connected, false)).toBe("tracker");
  });
  it("stay open through a drop and a reconnect", () => {
    for (const d of stream) {
      expect(afterStatusChange(where(d), connected, reconnecting).destination).toBe(d);
      expect(afterStatusChange(where(d), reconnecting, connected).destination).toBe(d);
    }
  });
  it("label the back control Back over a tracker and Home elsewhere", () => {
    expect(backLabel(connected, false)).toBe("Back");
    expect(backLabel(reconnecting, false)).toBe("Back");
    expect(backLabel(connected, true)).toBe("Home");
    expect(backLabel(idle, false)).toBe("Home");
    expect(backLabel(connecting, false)).toBe("Home");
  });
  it("sends RetroArch's close to the open Play screen only over an idle or tracker screen", () => {
    expect(onRetroarchClosed(null, false)).toBe("open");
    expect(onRetroarchClosed(join, false)).toBe("nothing");
    expect(onRetroarchClosed(null, true)).toBe("remember");
    expect(onRetroarchClosed(join, true)).toBe("remember");
  });
});

// The Runs page's live run, its words and its pill.
const game = (over: Partial<SavedGame> = {}): SavedGame => ({
  id: "r1", game: "Stardew Valley", start: { kind: "rom" }, name: "Robin", title: "Sleepy Lantern", createdMs: 0,
  playedMs: null, done: 0, total: 0, starting: false, joined: false, friends: null, collecting: false, website: false,
  finished: false, link: null, live: false, running: false, ...over,
});
const sessionIn = (status: ConnectionStatus, over: Partial<SessionView> = {}): SessionView => ({
  status, room: "127.0.0.1:38281", game: "Stardew Valley", slotName: "Robin", doneCount: 5, totalCount: 10,
  finished: false, availability: { kind: "ready" }, filter: "all", regions: [], activity: [], chat: [], hints: [], items: [], ...over,
} as SessionView);

describe("liveOf", () => {
  const live = game({ live: true });
  it("is null unless the session is in a room", () => {
    expect(liveOf(null, [live])).toBeNull();
    expect(liveOf(sessionIn(idle), [live])).toBeNull();
    expect(liveOf(sessionIn(refused), [live])).toBeNull();
  });
  it("names the live run and carries the session's counts", () => {
    expect(liveOf(sessionIn(connected), [game(), live])).toEqual({ run: live, name: "Sleepy Lantern", reconnecting: false, done: 5, total: 10 });
    expect(liveOf(sessionIn(reconnecting), [live])?.reconnecting).toBe(true);
  });
  it("falls back to the session's game when the run is not saved", () => {
    expect(liveOf(sessionIn(connected), [game()])).toEqual({ run: null, name: "Stardew Valley", reconnecting: false, done: 5, total: 10 });
    expect(liveOf(sessionIn(connected, { game: "" }), null)?.name).toBe("Your game");
  });
});

describe("withLive", () => {
  const a = game({ id: "a", done: 1, total: 4 });
  const b = game({ id: "b", live: true, done: 7, total: 9 });
  const live = (over: Partial<Live> = {}): Live => ({ run: b, name: "Sleepy Lantern", reconnecting: false, done: 5, total: 10, ...over });
  it("returns the same list with no live run", () => {
    const runs = [a, b];
    expect(withLive(runs, null)).toBe(runs);
    expect(withLive(runs, live({ run: null }))).toBe(runs);
  });
  it("puts the live run first with the session's counts", () => {
    expect(withLive([a, b], live())).toEqual([{ ...b, done: 5, total: 10 }, a]);
  });
  it("keeps the saved counts when the session has none yet", () => {
    expect(withLive([a, b], live({ total: 0 }))[0]).toEqual(b);
  });
});

describe("live words", () => {
  const b = game({ id: "b", live: true });
  it("metaOf says playing now while the game runs, and the usual words while it does not", () => {
    expect(metaOf(game({ live: true, running: true }), 0, true)).toBe("Stardew Valley · By myself · playing now");
    expect(metaOf(b, 0, true)).toBe(metaOf(b, 0));
    expect(metaOf(game({ live: true, playedMs: 0 }), 3 * 86_400_000, true)).toBe("Stardew Valley · By myself · 3 d ago");
    expect(metaOf(game({ createdMs: 0 }), 3 * 86_400_000)).toBe("Stardew Valley · By myself · made 3 d ago");
  });
  it("actionOf offers Open tracker while playing, and Open still wins for a starting run", () => {
    expect(actionOf(b, true)).toEqual({ text: "Open tracker", name: "Open tracker for Sleepy Lantern" });
    expect(actionOf(game({ starting: true }), true)).toEqual({ text: "Open", name: "Open Sleepy Lantern" });
    expect(actionOf(b)).toEqual({ text: "Start", name: "Start Sleepy Lantern" });
  });
  it("pillOf shows Connected or Reconnecting on the live run only", () => {
    const l = (reconnecting: boolean): Live => ({ run: b, name: "x", reconnecting, done: 0, total: 0 });
    expect(pillOf(b, l(false))).toEqual({ text: "Connected", dot: "var(--accent)" });
    expect(pillOf(b, l(true))).toEqual({ text: "Reconnecting…", dot: "var(--amber)", style: "muted" });
    expect(pillOf(game({ id: "other" }), l(false))).toBeNull();
    expect(pillOf(game({ starting: true, id: "b" }), l(false))).toEqual({ text: "Starting…" });
  });
});

// The guard asks before a join or a start leaves the live connection, and only then.
async function guarded(answer: boolean, scenario = "", hostPhase?: HostPhase) {
  const fake = new Fake({ scenario, delayMs: 0, now: () => 0 });
  const asked: Leave[] = [];
  let view: SessionView | null = null;
  const sync = async () => { view = await fake.backend.session(); };
  const base: Backend = hostPhase
    ? Object.assign(Object.create(fake.backend), { host: async () => ({ players: [], problems: [], busy: false, phase: hostPhase }) })
    : fake.backend;
  const backend = guardJoins(base, () => view, () => "Sleepy Lantern", async (q) => { asked.push(q); return answer; });
  return { fake, backend, asked, sync, names: () => fake.calls.map((c) => c.method) };
}

describe("guardJoins", () => {
  it("asks once for a join while connected elsewhere, and joins when told to", async () => {
    const g = await guarded(true);
    g.fake.connect("Pokemon Emerald", "Bridge", "archipelago.gg:38281");
    await g.sync();
    await g.backend.join("archipelago.gg:38281", "Mara", null);
    expect(g.asked).toEqual([{ message: "You're playing Sleepy Lantern. Leave it and join this game?", yes: "Leave and join" }]);
    expect(g.names()).toContain("join");
  });
  it("does not ask when idle", async () => {
    const g = await guarded(true);
    await g.sync();
    await g.backend.join("archipelago.gg:38281", "Mara", null);
    expect(g.asked).toEqual([]);
    expect(g.names()).toContain("join");
  });
  it("does not ask for the same game and player, by address or by link", async () => {
    const g = await guarded(true);
    g.fake.connect("Pokemon Emerald", "Bridge", "archipelago.gg:38281");
    await g.sync();
    await g.backend.join("archipelago.gg:38281", "Bridge", null);
    await g.backend.join("https://archipelago.gg/room/aBcD123", "Bridge", null);
    await g.backend.recipePlay("stardew-valley", "archipelago.gg:38281", "Bridge", "");
    expect(g.asked).toEqual([]);
  });
  it("throws an empty error and calls nothing when told to stay", async () => {
    const g = await guarded(false);
    g.fake.connect("Pokemon Emerald", "Bridge", "archipelago.gg:38281");
    await g.sync();
    await expect(g.backend.join("archipelago.gg:38281", "Mara", null)).rejects.toThrow(/^$/);
    expect(g.names()).not.toContain("join");
    expect(g.names()).not.toContain("disconnect");
  });
  it("shows a dead link's own message and never asks", async () => {
    const g = await guarded(true);
    g.fake.connect("Pokemon Emerald", "Bridge", "archipelago.gg:38281");
    await g.sync();
    await expect(g.backend.join("https://archipelago.gg/room/missing", "Mara", null)).rejects.toThrow("doesn't exist");
    expect(g.asked).toEqual([]);
    expect(g.names()).not.toContain("join");
  });
  it("asks before a patch start from another game, and names the Leave button", async () => {
    const g = await guarded(true);
    g.fake.connect("Stardew Valley", "Robin", "127.0.0.1:38281");
    await g.sync();
    await g.backend.playOpen("/x/AP_1_P1_Bridge.apemerald"); // the patch's server is archipelago.gg:38281
    await g.backend.playStart();
    expect(g.asked.map((q) => q.yes)).toEqual(["Leave and start"]);
    expect(g.names()).toContain("playStart");
  });
  it("uses the address typed for a patch that names no server", async () => {
    const g = await guarded(true, "noServer");
    g.fake.connect("Pokemon Emerald", "Bridge", "archipelago.gg:38281");
    await g.sync();
    await g.backend.playOpen("/x/AP_1_P1_Bridge.apemerald");
    await g.backend.playSetRoomAddress("archipelago.gg:38281");
    await g.backend.playStart();
    expect(g.asked).toEqual([]);
  });
  it("forgets the typed address when a different patch is opened", async () => {
    const g = await guarded(true, "noServer");
    g.fake.connect("Pokemon Emerald", "Bridge", "other.gg:1");
    await g.sync();
    await g.backend.playOpen("/x/AP_1_P1_Bridge.apemerald");
    await g.backend.playSetRoomAddress("other.gg:1");
    await g.backend.playOpen("/x/AP_2_P1_Bridge.apemerald");
    await g.backend.playStart(); // no address now: same game and player, so no question
    expect(g.asked).toEqual([]);
  });
  it("asks before a recipe play that joins another slot", async () => {
    const g = await guarded(true);
    g.fake.connect("Pokemon Emerald", "Bridge", "archipelago.gg:38281");
    await g.sync();
    await g.backend.recipePlay("stardew-valley", "archipelago.gg:38281", "Mara", "");
    expect(g.asked.map((q) => q.yes)).toEqual(["Leave and start"]);
  });
  it("does not ask before a recipe play by the link of the connected game", async () => {
    const g = await guarded(false);
    g.fake.connect("Pokemon Emerald", "Bridge", "archipelago.gg:38281");
    await g.sync();
    await g.backend.recipePlay("stardew-valley", "https://archipelago.gg/room/aBcD123", "Bridge", "");
    expect(g.asked).toEqual([]);
    expect(g.names()).toContain("recipePlay");
  });
  it("rejects a recipe play by a dead link before it asks", async () => {
    const g = await guarded(true);
    g.fake.connect("Pokemon Emerald", "Bridge", "archipelago.gg:38281");
    await g.sync();
    await expect(g.backend.recipePlay("stardew-valley", "https://archipelago.gg/room/missing", "Bridge", "")).rejects.toThrow("doesn't exist");
    expect(g.asked).toEqual([]);
    expect(g.names()).not.toContain("recipePlay");
  });
  it("hostStop disconnects first when the live game is hosted here, and not for another game", async () => {
    const hosted = { kind: "hosted" as const, game: { link: "", address: "127.0.0.1:38281", joinAddress: "127.0.0.1:38281", password: null, onThisComputer: true } };
    const g = await guarded(true, "", hosted);
    g.fake.connect("Pokemon Emerald", "Bridge", "127.0.0.1:38281");
    await g.sync();
    await g.backend.hostStop();
    expect(g.names().slice(-2)).toEqual(["disconnect", "hostStop"]);
  });
  it("hostStop leaves a connection to another game alone", async () => {
    const hosted = { kind: "hosted" as const, game: { link: "", address: "127.0.0.1:38281", joinAddress: "127.0.0.1:38281", password: null, onThisComputer: true } };
    const g = await guarded(true, "", hosted);
    g.fake.connect("Pokemon Emerald", "Bridge", "archipelago.gg:38281");
    await g.sync();
    await g.backend.hostStop();
    expect(g.names()).not.toContain("disconnect");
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
