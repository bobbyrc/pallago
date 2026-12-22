// Launch game: a connected run whose game is closed gets the button; one press starts the game and keeps the connection.
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import App from "../src/App.svelte";
import Starting from "../src/screens/Starting.svelte";
import { Fake } from "../src/lib/fake/fake";
import type { Backend, Shell, StartView } from "../src/lib/api";
import "./jsdom-motion";

// jsdom has no element scrolling or modal dialogs.
Element.prototype.scrollTo ??= function () {};
HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };

const fakes: Fake[] = [];
function make(scenario: string) {
  const fake = new Fake({ scenario, delayMs: 0, now: () => 0 });
  fakes.push(fake);
  return fake;
}
function app(scenario: string, screenName = "home") {
  const fake = make(scenario);
  render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: screenName });
  return fake;
}
afterEach(() => { cleanup(); fakes.splice(0).forEach((f) => f.dispose()); });

const button = (name: string | RegExp) => screen.findByRole("button", { name });
const details = async (title: string) => fireEvent.click(await button(`Details for ${title}`));
const count = (fake: Fake, method: string) => fake.calls.filter((c) => c.method === method).length;
const launchButton = () => screen.queryByRole("button", { name: "Launch game" });
const lastPlayed = () => screen.getByText("Last played", { selector: "dt" }).nextElementSibling?.textContent?.trim();
const RAN = /Stardew Valley is running/;
// The live connection as the fake keeps it, to check one press did not reconnect.
const sessionOf = (fake: Fake) => (fake as any).session as { room: string; status: { kind: string } };

// Waits for the heading, answering "Allow and continue" when PC set-up asks.
async function untilHeading(text: RegExp) {
  await waitFor(() => {
    const allow = screen.queryByRole("button", { name: "Allow and continue" });
    if (allow) fireEvent.click(allow);
    expect(screen.queryByRole("heading", { name: text })).not.toBeNull();
  });
}

describe("Launch game in a run's drawer", () => {
  it("shows Launch game under Open tracker for the connected run, which keeps its last played time", async () => {
    app("runsLive", "runs");
    await details("Sleepy Lantern");
    expect(await button("Launch game")).toBeTruthy();
    expect(lastPlayed()).toMatch(/ ago$/);
  });

  it("hides Launch game while the game plays, which reads Playing now", async () => {
    app("runsPlaying", "runs");
    await details("Sleepy Lantern");
    (await screen.findAllByRole("button", { name: "Open tracker for Sleepy Lantern" }))[0];
    expect(launchButton()).toBeNull();
    expect(screen.getByText("Playing now", { selector: "dd" })).toBeTruthy();
  });

  it("hides Launch game for a run that is not connected", async () => {
    app("runsLive", "runs");
    await details("Rainy Day Run");
    (await screen.findAllByRole("button", { name: "Continue Rainy Day Run" }))[0];
    expect(launchButton()).toBeNull();
  });

  it("the live run's row has one action button and no Launch game", async () => {
    app("runsLive", "runs");
    const row = (await screen.findByText("Sleepy Lantern", { selector: "b" })).closest("li") as HTMLElement;
    expect(row.querySelectorAll("button.act").length).toBe(1);
    expect(row.textContent).not.toContain("Launch game");
  });
});

describe("Launch game in the sidebar", () => {
  it("is shown in the tracker while connected", async () => {
    app("runsLive");
    expect(await button("Launch game")).toBeTruthy();
  });

  it("is hidden while the game plays, and when nothing saved is connected", async () => {
    app("runsPlaying");
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
    expect(launchButton()).toBeNull();
  });

  it("is hidden for an unsaved connection", async () => {
    app("runsUnsaved");
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
    expect(launchButton()).toBeNull();
  });
});

describe("the game closing", () => {
  it("Launch game comes back on the Runs drawer and in the sidebar once the player closes the game", async () => {
    const fake = app("runsPlaying", "runs");
    await details("Sleepy Lantern");
    (await screen.findAllByRole("button", { name: "Open tracker for Sleepy Lantern" }))[0];
    expect(launchButton()).toBeNull();
    fake.closeGame();
    expect(await button("Launch game")).toBeTruthy();
    expect(lastPlayed()).toMatch(/ ago$/);
  });

  it("a repeated event with the same running value reads the runs no more", async () => {
    const fake = app("runsPlaying", "runs");
    await details("Sleepy Lantern");
    const before = count(fake, "games");
    fake.closeGame();
    await waitFor(() => expect(count(fake, "games")).toBeGreaterThan(before));
    const after = count(fake, "games");
    (fake as any).setRecipe({});
    await new Promise((r) => setTimeout(r, 20));
    expect(count(fake, "games")).toBe(after);
  });
});

describe("one press launches the game and keeps the connection", () => {
  it("from the drawer: one gameStart, one gameLaunch, no disconnect, same session", async () => {
    const fake = app("runsLive", "runs");
    const { room } = sessionOf(fake);
    await details("Sleepy Lantern");
    fireEvent.click(await button("Launch game"));
    await untilHeading(RAN);
    expect(count(fake, "gameLaunch")).toBe(1);
    expect(count(fake, "gameStart")).toBe(1);
    expect(count(fake, "disconnect")).toBe(0);
    expect(sessionOf(fake).room).toBe(room);
    expect(sessionOf(fake).status.kind).toBe("connected");
  });

  it("from the sidebar: one gameLaunch, no disconnect, same session", async () => {
    const fake = app("runsLive");
    const { room } = sessionOf(fake);
    fireEvent.click(await button("Launch game"));
    await untilHeading(RAN);
    expect(count(fake, "gameLaunch")).toBe(1);
    expect(count(fake, "disconnect")).toBe(0);
    expect(sessionOf(fake).room).toBe(room);
  });

  it("the heading takes focus, since the button pressed is gone", async () => {
    app("runsLive");
    fireEvent.click(await button("Launch game"));
    await waitFor(() => expect(document.activeElement?.tagName).toBe("H1"));
  });

  it("Home after the launch focuses the Runs switch", async () => {
    app("runsLive");
    fireEvent.click(await button("Launch game"));
    await untilHeading(RAN);
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(document.activeElement?.textContent).toBe("Runs"));
  });
});

describe("no launch happens", () => {
  it("when the player answers Not now to the question", async () => {
    const fake = app("runsLive", "runs");
    await details("Sleepy Lantern");
    fireEvent.click(await button("Launch game"));
    fireEvent.click(await button("Not now"));
    await waitFor(() => expect(count(fake, "gameStart")).toBe(1));
    expect(count(fake, "gameLaunch")).toBe(0);
  });

  it("from Continue on a run (the launch flag is off): a ready start waits for the button", async () => {
    const fake = make("games");
    render(Starting, { backend: fake.backend, shell: fake.shell, id: "g1", fromSolo: false, autoLaunch: false, reconnecting: false, onDone: () => {}, onTracker: () => {} });
    await untilHeading(/Sleepy Lantern is ready|Stardew Valley is ready/);
    expect(launchButton()).toBeTruthy();
    expect(count(fake, "gameLaunch")).toBe(0);
  });
});

describe("a failed launch", () => {
  it("shows Try again, and pressing it launches once more", async () => {
    const fake = make("startLaunchFails");
    (fake as any).savedGames = await make("games").backend.games();
    render(Starting, { backend: fake.backend, shell: fake.shell, id: "g1", fromSolo: false, autoLaunch: true, reconnecting: false, onDone: () => {}, onTracker: () => {} });
    await waitFor(() => {
      const allow = screen.queryByRole("button", { name: "Allow and continue" });
      if (allow) fireEvent.click(allow);
      expect(screen.queryByRole("button", { name: "Try again" })).not.toBeNull();
    });
    expect(count(fake, "gameLaunch")).toBe(1);
    fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    await untilHeading(/is running/);
    expect(count(fake, "gameLaunch")).toBe(2);
  });

  it("a PC game still open says so, and works again after the player closes it", async () => {
    const fake = make("games");
    render(Starting, { backend: fake.backend, shell: fake.shell, id: "g1", fromSolo: false, autoLaunch: false, reconnecting: false, onDone: () => {}, onTracker: () => {} });
    await untilHeading(/is ready/);
    (fake as any).setRecipe({ running: true });
    fireEvent.click(await button("Launch game"));
    expect(await screen.findByText("The game is running. Close it first.")).toBeTruthy();
    fake.closeGame();
    fireEvent.click(await button("Try again"));
    await untilHeading(RAN);
  });
});

describe("the tracker's words while it reconnects", () => {
  // A ROM game's start has no in-game step, so its sentences are the ones that name the tracker.
  async function readyRomStart(reconnecting: boolean) {
    const fake = make("games");
    render(Starting, { backend: fake.backend, shell: fake.shell, id: "g1", fromSolo: false, autoLaunch: false, reconnecting, onDone: () => {}, onTracker: () => {} });
    await untilHeading(/is ready/);
    (fake as any).setStart({ inGame: null });
    return fake;
  }
  it("say the tracker is reconnecting while it is", async () => {
    await readyRomStart(true);
    expect(await screen.findByText("Launch it when you're ready. The tracker is reconnecting.")).toBeTruthy();
  });
  it("say the tracker follows the game once it is connected", async () => {
    await readyRomStart(false);
    expect(await screen.findByText("Launch it when you're ready. The tracker is already following your game.")).toBeTruthy();
  });
});

// A scripted backend for Starting: the test emits each start event itself, so the order of events is exact.
type Over = Partial<StartView>;
const view = (over: Over = {}): StartView => ({
  gameId: "g1", game: "Stardew Valley", steps: [], ask: null, running: false, done: false, details: null, inGame: null,
  invite: null, friendFiles: [], ready: false, setup: null, site: null, ...over,
});
function scripted(start: StartView | null, hooks: { gameStart?: () => Promise<void>; gameLaunch?: () => Promise<void> } = {}) {
  let listener: ((e: { kind: string; value: unknown }) => void) | null = null;
  const calls = { gameStart: 0, gameLaunch: 0, gameCancel: 0 };
  const backend = {
    onEvent(h: (e: { kind: string; value: unknown }) => void) { listener = h; return () => { listener = null; }; },
    games: async () => [],
    gameStartView: async () => start,
    gameStart: async () => { calls.gameStart++; await hooks.gameStart?.(); },
    gameLaunch: async () => { calls.gameLaunch++; await hooks.gameLaunch?.(); },
    gameCancel: async () => { calls.gameCancel++; },
    gameAnswer: async () => {},
  } as unknown as Backend;   // only the calls Starting makes are scripted
  const emit = (over: Over) => listener?.({ kind: "start", value: view(over) });
  return { backend, calls, emit };
}
// Renders Starting for g1 on the scripted backend, with the launch flag as the test asks.
function starting(s: ReturnType<typeof scripted>, autoLaunch = true, reconnecting = false) {
  return render(Starting, { backend: s.backend, shell: {} as Shell, id: "g1", fromSolo: false, autoLaunch, reconnecting, onDone: () => {}, onTracker: () => {} });
}
const failedSetUp: Over = { running: false, steps: [{ step: "setUp", title: "Set up", detail: "", state: { kind: "failed", message: "Couldn't set up." }, fix: "retry" }] };
const flush = () => new Promise((r) => setTimeout(r, 0));

describe("the start's events decide the launch (scripted)", () => {
  it("a stale ready view launches nothing until this start runs and then is ready, once", async () => {
    const s = scripted(view({ ready: true, running: false }), { gameStart: () => new Promise(() => {}) });
    starting(s);
    await flush();
    expect(s.calls.gameLaunch).toBe(0);
    s.emit({ ready: true, running: false });
    expect(s.calls.gameLaunch).toBe(0);
    s.emit({ running: true, ready: false });
    s.emit({ ready: true, running: false });
    expect(s.calls.gameLaunch).toBe(1);
    s.emit({ ready: true, running: false });
    expect(s.calls.gameLaunch).toBe(1);
  });

  it("gameStart rejects while a stale ready view is held: the error shows and nothing launches", async () => {
    const s = scripted(view({ ready: true, running: false }), { gameStart: async () => { throw new Error("Busy with another game."); } });
    starting(s);
    expect(await screen.findByText("Busy with another game.")).toBeTruthy();
    s.emit({ ready: true, running: false });
    expect(s.calls.gameLaunch).toBe(0);
  });

  it("a failed step, Try again, then running and ready launches nothing; the button launches once", async () => {
    const s = scripted(null);
    starting(s);
    await flush();
    s.emit({ running: true, ready: false });
    s.emit(failedSetUp);
    fireEvent.click(await button("Try again"));
    await waitFor(() => expect(s.calls.gameStart).toBe(2));
    s.emit({ running: true, ready: false });
    s.emit({ ready: true, running: false });
    expect(s.calls.gameLaunch).toBe(0);
    fireEvent.click(await button("Launch game"));
    expect(s.calls.gameLaunch).toBe(1);
  });

  it("Stop, then a stopped view, then another start running and ready launches nothing", async () => {
    const s = scripted(null);
    starting(s);
    await flush();
    s.emit({ running: true, ready: false });
    fireEvent.click(await button("Stop"));
    expect(s.calls.gameCancel).toBe(1);
    s.emit({ running: false, ready: false });
    s.emit({ running: true, ready: false });
    s.emit({ ready: true, running: false });
    expect(s.calls.gameLaunch).toBe(0);
  });

  it("ready arriving after Stop was pressed launches nothing, and the Launch game button shows", async () => {
    const s = scripted(null);
    starting(s);
    await flush();
    s.emit({ running: true, ready: false });
    fireEvent.click(await button("Stop"));
    expect(s.calls.gameCancel).toBe(1);
    s.emit({ ready: true, running: false });
    expect(await button("Launch game")).toBeTruthy();
    expect(s.calls.gameLaunch).toBe(0);
  });

  it("a start already running when Starting opens is not started again and launches nothing", async () => {
    const s = scripted(view({ running: true }));
    starting(s);
    await flush();
    expect(s.calls.gameStart).toBe(0);
    s.emit({ ready: true, running: false });
    expect(s.calls.gameLaunch).toBe(0);
  });

  it("Starting closed while running launches nothing when ready comes", async () => {
    const s = scripted(null);
    const { unmount } = starting(s);
    await flush();
    s.emit({ running: true, ready: false });
    unmount();
    s.emit({ ready: true, running: false });
    expect(s.calls.gameLaunch).toBe(0);
  });

  it("another run's start going running and ready launches nothing", async () => {
    const s = scripted(null);
    starting(s);
    await flush();
    s.emit({ gameId: "other", running: true, ready: false });
    s.emit({ gameId: "other", ready: true, running: false });
    expect(s.calls.gameLaunch).toBe(0);
  });

  it("Launch pressed twice before gameLaunch resolves calls it once", async () => {
    const s = scripted(view({ ready: true }), { gameLaunch: () => new Promise(() => {}) });
    starting(s, false);
    await flush();
    const launch = await button("Launch game");
    fireEvent.click(launch);
    fireEvent.click(launch);
    expect(s.calls.gameLaunch).toBe(1);
  });

  it("ready with the game's details launches at once and shows the Server and Name", async () => {
    const s = scripted(null);
    starting(s);
    await flush();
    s.emit({ running: true, ready: false });
    s.emit({ ready: true, running: false, inGame: { server: "127.0.0.1:38281", name: "Robin", password: "", note: "" } });
    expect(s.calls.gameLaunch).toBe(1);
    expect(await screen.findByText("Server")).toBeTruthy();
    expect(await screen.findByText("Name")).toBeTruthy();
  });

  it("running and ready emitted inside gameStart launch exactly once", async () => {
    const s = scripted(null, { gameStart: async () => { s.emit({ running: true, ready: false }); s.emit({ ready: true, running: false }); } });
    starting(s);
    await waitFor(() => expect(s.calls.gameLaunch).toBe(1));
    await flush();
    expect(s.calls.gameLaunch).toBe(1);
  });

  it("reconnecting says the tracker is reconnecting when done too", async () => {
    const s = scripted(null);
    starting(s, false, true);
    await flush();
    s.emit({ done: true, running: false, ready: false, inGame: null });
    expect(await screen.findByText("The tracker is reconnecting.")).toBeTruthy();
  });
});

describe("the app around the launch (fake)", () => {
  const rowOfRun = (id: string) => document.querySelector(`[data-run='${id}']`) as HTMLElement;

  it("a ROM run launches once from its drawer; Runs says Playing now, and closing the game brings Launch game back", async () => {
    const fake = app("runsLiveLong", "runs");
    await waitFor(() => expect(rowOfRun("l1")).not.toBeNull());
    fireEvent.click(within(rowOfRun("l1")).getByRole("button", { name: /^Details for/ }));
    fireEvent.click(await button("Launch game"));
    await untilHeading(/is running/);
    expect(count(fake, "gameLaunch")).toBe(1);
    fireEvent.keyDown(window, { key: "Escape" });
    await screen.findByRole("heading", { name: "Your runs" });
    fireEvent.click(within(rowOfRun("l1")).getByRole("button", { name: /^Details for/ }));
    expect(await screen.findByText("Playing now", { selector: "dd" })).toBeTruthy();
    expect(launchButton()).toBeNull();
    fake.closeGame();
    expect(await button("Launch game")).toBeTruthy();
  });

  it("a ROM run launches once from the sidebar; after RetroArch closes and Play goes back, Launch game is back", async () => {
    const fake = app("runsLiveLong");
    fireEvent.click(await button("Launch game"));
    await untilHeading(/is running/);
    expect(count(fake, "gameLaunch")).toBe(1);
    fireEvent.click(await button("Open the tracker"));
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
    expect(launchButton()).toBeNull();
    fake.closeGame();
    await waitFor(() => expect(document.querySelector(".play .back")).not.toBeNull());
    fireEvent.click(document.querySelector(".play .back") as HTMLElement);
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
    expect(await button("Launch game")).toBeTruthy();
  });

  it("a live run that is starting has no Launch game in its drawer or the sidebar", async () => {
    const fake = app("runsAll");
    (fake as any).trackRun("r1", "Stardew Valley", "Robin", "127.0.0.1:38281");
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
    expect(launchButton()).toBeNull();
    fireEvent.click(await button("Runs and games"));
    await screen.findByRole("heading", { name: "Your runs" });
    fireEvent.click(await button("Details for Sleepy Lantern"));
    expect((await screen.findAllByRole("button", { name: "Open Sleepy Lantern" })).length).toBeGreaterThan(0);
    expect(launchButton()).toBeNull();
  });

  it("a list read during the launch step is read again when the launch fails, so the sidebar's Launch game is back", async () => {
    const fake = app("runsLive");
    expect(await button("Launch game")).toBeTruthy();
    const f = fake as any;
    f.startView = view({ gameId: "r1", ready: true });
    f.setStart({ running: true });
    await waitFor(() => expect(launchButton()).toBeNull());
    const before = count(fake, "games");
    f.setStart({ running: true });
    await flush();
    expect(count(fake, "games")).toBe(before);   // the same value is not read again
    f.setStart({ running: false });
    expect(await button("Launch game")).toBeTruthy();
    expect(count(fake, "games")).toBe(before + 1);
  });

  it("a search that hides the live row leaves its drawer working, and the row is right when it is back", async () => {
    const fake = app("runsPlaying", "runs");
    await details("Sleepy Lantern");
    const box = screen.getByRole("searchbox", { name: "Search runs", hidden: true });
    await fireEvent.input(box, { target: { value: "Rainy" } });
    await waitFor(() => expect(rowOfRun("r1")).toBeNull());
    expect(lastPlayed()).toBe("Playing now");
    fake.closeGame();
    expect(await button("Launch game")).toBeTruthy();
    await fireEvent.input(box, { target: { value: "" } });
    await waitFor(() => expect(rowOfRun("r1")?.textContent).toMatch(/By myself · .* ago/));
    await fireEvent.input(box, { target: { value: "Rainy" } });
    await waitFor(() => expect(rowOfRun("r1")).toBeNull());
    fireEvent.click(await button("Launch game"));
    await untilHeading(RAN);
    expect(count(fake, "gameLaunch")).toBe(1);
  });

  it("the launch keeps the session: activity and chat unchanged, and no join", async () => {
    const fake = app("runsLive");
    const snapshot = () => JSON.stringify([(fake as any).session.activity, (fake as any).session.chat]);
    const before = snapshot();
    fireEvent.click(await button("Launch game"));
    await untilHeading(RAN);
    expect(snapshot()).toBe(before);
    expect(count(fake, "join")).toBe(0);
  });

  it("Continue on a real row, with the launch flag off, is ready and launches nothing", async () => {
    const fake = app("games", "runs");
    fireEvent.click(await button("Continue Sleepy Lantern"));
    await untilHeading(/is ready/);
    expect(count(fake, "gameLaunch")).toBe(0);
    expect(launchButton()).toBeTruthy();
  });

  it("through App, a reconnecting tracker's state reaches Starting", async () => {
    const fake = app("runsReconnecting");
    fireEvent.click(await button("Launch game"));
    await untilHeading(RAN);
    (fake as any).setStart({ inGame: null });
    expect(await screen.findByText("The tracker is reconnecting.")).toBeTruthy();
  });
});
