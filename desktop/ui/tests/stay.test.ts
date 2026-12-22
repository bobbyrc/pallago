// The live connection and the first screen: leaving the tracker for a page while connected, and the questions it asks.
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import App from "../src/App.svelte";
import { Fake } from "../src/lib/fake/fake";
import "./jsdom-motion";

// jsdom has no element scrolling (the chat) or modal dialogs (the leave question, drawers).
Element.prototype.scrollTo ??= function () {};
HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) { this.open = false; };

const fakes: Fake[] = [];
function app(scenario: string, screenName = "home") {
  const fake = new Fake({ scenario, delayMs: 0, now: () => 0 });
  fakes.push(fake);
  render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: screenName });
  return fake;
}
afterEach(() => { cleanup(); fakes.splice(0).forEach((f) => f.dispose()); });

const button = (name: string | RegExp) => screen.findByRole("button", { name });
const RUNS = "Your runs";
const GAMES = "Your games";
// The raw status as the fake's private setter sends it.
const setStatus = (fake: Fake, status: object) => (fake as any).setStatus(status);
// Waits until the start on screen is ready, allowing a PC game's set-up when it asks.
async function finishStart(fake: Fake) {
  await waitFor(async () => {
    const v = await fake.backend.gameStartView();
    if (v?.ask?.kind === "allow") fireEvent.click(screen.getByRole("button", { name: "Allow and continue" }));
    expect([v?.ready, v?.running]).toEqual([true, false]);
  });
}
// Opens the tracker from Starting and checks it is the run with this title.
async function openNewTracker(title: string) {
  await waitFor(() => expect((screen.getByRole("button", { name: "Open the tracker" }) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(screen.getByRole("button", { name: "Open the tracker" }));
  await waitFor(() => expect(document.querySelector(".sidebar .name")?.textContent).toBe(title));
}
// Opens Runs from the tracker: the sidebar's way back to the first screen, which stays connected.
async function toRuns() {
  fireEvent.click(await button("Runs and games"));
  await screen.findByRole("heading", { name: RUNS });
}

describe("leaving the tracker while connected", () => {
  it("Runs and games from the tracker shows Runs, with its switch focused", async () => {
    app("runsLive");
    await toRuns();
    await waitFor(() => expect(document.activeElement?.textContent).toBe("Runs"));
  });

  it("from Games, Open tracker and back shows Games, the page last used", async () => {
    app("runsLive", "games");
    fireEvent.click(await button("Sleepy Lantern Open tracker"));
    await screen.findByRole("button", { name: "Runs and games" });
    fireEvent.click(await button("Runs and games"));
    expect(await screen.findByRole("heading", { name: GAMES })).toBeTruthy();
  });

  it("Open tracker from the Runs row goes back to the tracker", async () => {
    app("runsLive");
    await toRuns();
    fireEvent.click(await button("Open tracker for Sleepy Lantern"));
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
  });

  it("a new connection clears away and shows the tracker", async () => {
    const fake = app("runsLive");
    await toRuns();
    await fake.backend.join("archipelago.gg:38281", "Bridge", null);
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
  });

  it("a reconnect leaves the page as it was", async () => {
    const fake = app("runsLive");
    await toRuns();
    setStatus(fake, { kind: "reconnecting" });
    setStatus(fake, { kind: "connected" });
    expect(await screen.findByRole("heading", { name: RUNS })).toBeTruthy();
  });

  it("losing the connection on the tracker lands on Runs", async () => {
    const fake = app("runsLive");
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
    await waitFor(() => expect(fake.calls).toBeDefined());
    setStatus(fake, { kind: "refused", message: "The room closed." });
    expect(await screen.findByRole("heading", { name: RUNS })).toBeTruthy();
  });

  it("RetroArch closing while away keeps the page, and opening the tracker brings Play back", async () => {
    const fake = app("runsLive");
    await toRuns();
    await fake.backend.playOpen("/x/AP_1_P1_Bridge.apemerald");
    setStatus(fake, { kind: "connected" });
    (fake as any).setPlay({ retroarchClosed: true, running: false });
    expect(await screen.findByRole("heading", { name: RUNS })).toBeTruthy();
    fireEvent.click(await button("Open tracker for Sleepy Lantern"));
    await waitFor(() => expect(screen.queryByRole("heading", { name: RUNS })).toBeNull());
    expect(document.querySelector(".sidebar")).toBeNull();
    await waitFor(() => expect(document.activeElement).toBe(document.querySelector(".play .back")));
  });

  it("opening the tracker reads the runs again, so the sidebar has the run's current title", async () => {
    const fake = app("runsLive");
    await toRuns();
    // Changed with no session or start event, as joining a remembered game by hand does.
    (fake as any).savedGames = (fake as any).savedGames.map((g: { id: string }) => (g.id === "r1" ? { ...g, title: "Renamed Run" } : g));
    fireEvent.click(await button("Open tracker for Sleepy Lantern"));
    await waitFor(() => expect(document.querySelector(".sidebar .name")?.textContent).toBe("Renamed Run"));
  });

  it("the first page is Runs even when a newer read of the runs overtakes the first", async () => {
    const fake = new Fake({ scenario: "runsLive", delayMs: 0, now: () => 0 });
    fakes.push(fake);
    const games = fake.backend.games.bind(fake.backend);
    let calls = 0;
    // The connected session asks for the runs a second time; that answer comes late.
    fake.backend.games = async () => { if (++calls > 1) await new Promise((r) => setTimeout(r, 30)); return games(); };
    render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: "home" });
    await waitFor(() => expect(calls).toBeGreaterThan(1));
    await new Promise((r) => setTimeout(r, 60));
    await toRuns();
  });

  it("RetroArch running again before the return leaves the tracker to open, not Play", async () => {
    const fake = app("runsLive");
    await toRuns();
    await fake.backend.playOpen("/x/AP_1_P1_Bridge.apemerald");
    (fake as any).setPlay({ retroarchClosed: true, running: false });
    (fake as any).setPlay({ retroarchClosed: false, running: true });
    fireEvent.click(await button("Open tracker for Sleepy Lantern"));
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
  });

  it("the stream overlay's back control says Back over the tracker", async () => {
    app("runsLive");
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
    fireEvent.click(await button("Stream overlay"));
    expect(await button("Back")).toBeTruthy();
  });

  it("the window title is pallago while away", async () => {
    const fake = app("runsLive");
    await toRuns();
    const titles = fake.calls.filter((c) => c.method === "setWindowTitle").map((c) => c.args[0]);
    expect(titles.at(-1)).toBe("pallago");
  });

  it("the header button names the live run on Games", async () => {
    app("runsLive", "games");
    const header = await button("Sleepy Lantern Open tracker");
    expect(header.querySelector(".live-name")?.textContent).toBe("Sleepy Lantern");
  });

  it("a live run's row is marked live and its button opens the tracker, not Continue", async () => {
    app("runsLive");
    await toRuns();
    const row = document.querySelector("[data-run='r1']") as HTMLElement;
    expect(row.classList.contains("is-live")).toBe(true);
    expect(row.querySelector("button.act")?.getAttribute("aria-label")).toBe("Open tracker for Sleepy Lantern");
  });

  it("after the room is left, the row loses its live mark and reads Continue", async () => {
    const fake = app("runsLive");
    await toRuns();
    setStatus(fake, { kind: "refused", message: "The room closed." });
    await screen.findByRole("heading", { name: RUNS });
    await waitFor(() => {
      const row = document.querySelector("[data-run='r1']") as HTMLElement;
      expect(row.classList.contains("is-live")).toBe(false);
      expect(row.querySelector("button.act")?.getAttribute("aria-label")).toBe("Continue Sleepy Lantern");
    });
  });
});

describe("opening the tracker from the pages", () => {
  it("from the Runs drawer's Open tracker button", async () => {
    app("runsLive");
    await toRuns();
    fireEvent.click(await button("Details for Sleepy Lantern"));
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: "Open tracker for Sleepy Lantern" }));
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
  });

  it("from the header button on Games", async () => {
    app("runsLive", "games");
    fireEvent.click(await button("Sleepy Lantern Open tracker"));
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
  });
});

// Home from a screen opened over a connected tracker.
describe("Home while connected", () => {
  // Starting shows Home only once its start is not running, and its Stay answer goes back to the page (onDone).
  it("Starting's way back while connected shows Runs, still connected", async () => {
    const fake = app("runsLive");
    await toRuns();
    fireEvent.click(await button("Continue Rainy Day Run"));
    await screen.findByRole("group", { name: /You're playing Sleepy Lantern/ });
    fireEvent.click(await button("Stay"));
    expect(await screen.findByRole("heading", { name: RUNS })).toBeTruthy();
    expect((await fake.backend.session()).status.kind).toBe("connected");
  });

  it("Join's Home with no join sent does not disconnect", async () => {
    const fake = app("runsLive");
    await toRuns();
    fireEvent.click(await button("Advanced"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Join by address" }));
    fireEvent.click(await button("Home"));
    await screen.findByRole("heading", { name: RUNS });
    expect(fake.calls.map((c) => c.method)).not.toContain("disconnect");
    expect((await fake.backend.session()).status.kind).toBe("connected");
  });

  it("Join's Home with a join in flight disconnects", async () => {
    const fake = app("runsLive");
    await toRuns();
    fireEvent.click(await button("Advanced"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Join by address" }));
    fireEvent.input(await screen.findByPlaceholderText("https://archipelago.gg/room/…"), { target: { value: "archipelago.gg:38281" } });
    fireEvent.click(await button("Continue"));
    fireEvent.input(await screen.findByPlaceholderText("The name in your player file"), { target: { value: "Mara" } });
    fireEvent.click(await button("Join"));
    fireEvent.click(await button("Leave and join"));
    await waitFor(() => expect(fake.calls.map((c) => c.method)).toContain("join"));
    fireEvent.click(await button("Home"));
    await waitFor(() => expect(fake.calls.map((c) => c.method)).toContain("disconnect"));
  });
});

// The stream overlay's back control depends on where it was opened from.
describe("Stream overlay's back control", () => {
  it("opened from Advanced while away says Home and returns to the page", async () => {
    app("runsLive");
    await toRuns();
    fireEvent.click(await button("Advanced"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Stream overlay" }));
    fireEvent.click(await button("Home"));
    expect(await screen.findByRole("heading", { name: RUNS })).toBeTruthy();
  });

  it("opened from the tracker says Back and returns to the tracker", async () => {
    app("runsLive");
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
    fireEvent.click(await button("Stream overlay"));
    fireEvent.click(await button("Back"));
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
  });
});

// Losing the connection keeps the page, its search and its open drawer.
describe("losing the connection off the tracker", () => {
  it("on Games with a search typed keeps the page and the search, after a loss and a refused reconnect", async () => {
    const fake = app("runsLive", "games");
    const search = (await screen.findByLabelText("Search games")) as HTMLInputElement;
    fireEvent.input(search, { target: { value: "zzz" } });
    setStatus(fake, { kind: "refused", message: "The room closed." });
    expect(await screen.findByRole("heading", { name: GAMES })).toBeTruthy();
    expect((screen.getByLabelText("Search games") as HTMLInputElement).value).toBe("zzz");
    setStatus(fake, { kind: "reconnecting" });
    setStatus(fake, { kind: "refused", message: "No." });
    expect(await screen.findByRole("heading", { name: GAMES })).toBeTruthy();
    expect((screen.getByLabelText("Search games") as HTMLInputElement).value).toBe("zzz");
  });

  it("on Runs with a drawer open keeps the drawer open", async () => {
    const fake = app("runsLive");
    await toRuns();
    fireEvent.click(await button("Details for Rainy Day Run"));
    await screen.findByRole("dialog");
    setStatus(fake, { kind: "refused", message: "The room closed." });
    expect(await screen.findByRole("dialog")).toBeTruthy();
    expect(screen.getByRole("heading", { name: RUNS })).toBeTruthy();
  });
});

// A chat line that arrives while the player is away is there when they come back to the chat.
describe("chat while away", () => {
  it("a line arriving while away is shown on return to the open chat", async () => {
    const fake = app("runsLive");
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
    fireEvent.click(await button(/^Chat/));
    fireEvent.click(await button("Runs and games"));
    await screen.findByRole("heading", { name: RUNS });
    const session = await fake.backend.session();
    const line = { id: 10_000, kind: "Chat", parts: [{ text: "hello there", kind: "text" as const }], atMs: 0 };
    (fake as any).session = { ...session, chat: [...session.chat, line] };
    (fake as any).emit({ kind: "session", value: (fake as any).session });
    fireEvent.click(await button("Open tracker for Sleepy Lantern"));
    expect(await screen.findByText("hello there")).toBeTruthy();
  });
});

// A delete or rename that answers after its drawer closed, with another run's drawer open by then.
describe("answers that arrive after the drawer closed", () => {
  const refusal = "Couldn't forget the game: the disk is full.";
  const row = (id: string) => document.querySelector(`[data-run='${id}']`);
  // Holds one backend call until the test answers it.
  function held<A extends unknown[], R>(fake: Fake, method: "gameForget" | "gameRename") {
    const original = (fake.backend[method] as unknown as (...a: A) => Promise<R>).bind(fake.backend);
    let answer!: { reject: (message: string) => void; succeed: () => void };
    (fake.backend as any)[method] = (...args: A) => new Promise<R>((resolve, reject) => {
      answer = { reject: (m) => reject(new Error(m)), succeed: () => void original(...args).then(resolve, reject) };
    });
    return () => answer;
  }
  async function deleteThenOpenAnother(fake: Fake) {
    await screen.findByRole("heading", { name: RUNS });
    fireEvent.click(await button("Details for Misty Pebble"));
    fireEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Delete run…" }));
    fireEvent.click(await button("Delete run"));
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    fireEvent.click(await button("Details for Friday Crew"));
    return screen.findByRole("dialog");
  }

  it("a refused delete shows on the page after its drawer closed", async () => {
    app("runsDeleteFails");
    await screen.findByRole("heading", { name: RUNS });
    fireEvent.click(await button("Details for Misty Pebble"));
    fireEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Delete run…" }));
    fireEvent.click(await button("Delete run"));
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(await screen.findByText(refusal)).toBeTruthy();
  });

  it("a delete refused late shows on the page, not inside the other run's drawer", async () => {
    const fake = app("runsDeleteFails");
    const answer = held(fake, "gameForget");
    const dialog = await deleteThenOpenAnother(fake);
    answer().reject(refusal);
    expect(await screen.findByText(refusal)).toBeTruthy();
    expect(within(dialog).queryByText(refusal)).toBeNull();
    expect(dialog.textContent).toContain("Friday Crew");
  });

  it("a rename refused late shows on the page, not inside the other run's drawer", async () => {
    const fake = app("runsDeleteFails");
    const answer = held(fake, "gameRename");
    await screen.findByRole("heading", { name: RUNS });
    fireEvent.click(await button("Details for Misty Pebble"));
    fireEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Rename" }));
    const field = await screen.findByLabelText("Name for Misty Pebble");
    fireEvent.input(field, { target: { value: "Other name" } });
    fireEvent.keyDown(field, { key: "Enter" });
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    fireEvent.click(await button("Details for Friday Crew"));
    const dialog = await screen.findByRole("dialog");
    answer().reject("That name is taken.");
    expect(await screen.findByText("That name is taken.")).toBeTruthy();
    expect(within(dialog).queryByText("That name is taken.")).toBeNull();
    expect(dialog.textContent).toContain("Friday Crew");
  });

  it("a delete that succeeds late removes its row and leaves the other drawer open, focus inside", async () => {
    const fake = app("runsAll");
    const answer = held(fake, "gameForget");
    const dialog = await deleteThenOpenAnother(fake);
    await waitFor(() => expect(dialog.contains(document.activeElement)).toBe(true));
    answer().succeed();
    await waitFor(() => expect(row("r5")).toBeNull());
    await new Promise((r) => setTimeout(r, 0));
    expect(screen.getByRole("dialog").textContent).toContain("Friday Crew");
    expect(screen.getByRole("dialog").contains(document.activeElement)).toBe(true);
  });
});

// The live run cannot be deleted; Disconnect works and focus lands on the primary button.
describe("the live run's details", () => {
  it("say to disconnect first, with no delete, and Disconnect leaves focus on the primary button", async () => {
    const fake = app("runsLive");
    await toRuns();
    fireEvent.click(await button("Details for Sleepy Lantern"));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Disconnect before you delete it.")).toBeTruthy();
    expect(within(dialog).queryByRole("button", { name: /Delete run/ })).toBeNull();
    const primary = dialog.querySelector(".accent-button.wide") as HTMLElement;
    fireEvent.click(within(dialog).getByRole("button", { name: "Disconnect" }));
    await waitFor(() => expect(fake.calls.map((c) => c.method)).toContain("disconnect"));
    expect(document.activeElement).toBe(primary);
  });
});

// The live run's own start asks nothing.
describe("starting the live run again", () => {
  it("starting the live run itself asks nothing and stays connected", async () => {
    const fake = app("runsLive");
    const asks = leaveAsks(fake);
    await toRuns();
    await fake.backend.gameStart("r1");
    await waitFor(async () => {
      const v = await fake.backend.gameStartView();
      if (v?.ask?.kind === "allow") await fake.backend.gameAnswer(true);
      expect([v?.ready, v?.running]).toEqual([true, false]);
    });
    expect(asks).toEqual([]);
    expect(await sessionOf(fake)).toEqual(["connected", "127.0.0.1:38281", "Robin"]);
  });

  it("Open tracker on the live run's row asks nothing", async () => {
    const fake = app("runsLive");
    await toRuns();
    const asks: unknown[] = [];
    fake.backend.onEvent((e) => { if (e.kind === "start" && e.value.ask?.kind === "leave") asks.push(e.value.ask); });
    fireEvent.click(await button("Open tracker for Sleepy Lantern"));
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
    expect(asks).toEqual([]);
  });
});

// Each way of starting while connected asks exactly once, and Stay changes nothing.
function leaveAsks(fake: Fake) {
  const asks: { kind: string; message?: string }[] = [];
  fake.backend.onEvent((e) => { if (e.kind === "start" && e.value.ask?.kind === "leave") asks.push(e.value.ask); });
  return asks;
}
const sessionOf = async (fake: Fake) => { const v = await fake.backend.session(); return [v.status.kind, v.room, v.slotName]; };

describe("starting while connected", () => {
  it("details Continue asks once; Stay changes nothing, Leave ends in the new run's tracker", async () => {
    const fake = app("runsLive");
    const asks = leaveAsks(fake);
    await toRuns();
    const before = await sessionOf(fake);
    fireEvent.click(await button("Details for Rainy Day Run"));
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: "Continue Rainy Day Run" }));
    await screen.findByRole("group", { name: /You're playing Sleepy Lantern/ });
    expect(asks.length).toBe(1);
    fireEvent.click(await button("Stay"));
    expect(await sessionOf(fake)).toEqual(before);
    expect(fake.calls.map((c) => c.method)).not.toContain("disconnect");

    fireEvent.click(await button("Details for Rainy Day Run"));
    fireEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Continue Rainy Day Run" }));
    fireEvent.click(await button("Leave and start"));
    await waitFor(async () => expect(await sessionOf(fake)).toEqual(["connected", "archipelago.gg:38281", "Robin"]));
  });

  it("Advanced Join by address asks once; Stay makes no join, Leave joins", async () => {
    const fake = app("runsLive");
    await toRuns();
    const before = await sessionOf(fake);
    fireEvent.click(await button("Advanced"));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Join by address" }));
    fireEvent.input(await screen.findByPlaceholderText("https://archipelago.gg/room/…"), { target: { value: "archipelago.gg:38281" } });
    fireEvent.click(await button("Continue"));
    fireEvent.input(await screen.findByPlaceholderText("The name in your player file"), { target: { value: "Mara" } });
    fireEvent.click(await button("Join"));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("heading").textContent).toBe("You're playing Sleepy Lantern. Leave it and join this game?");
    fireEvent.click(within(dialog).getByRole("button", { name: "Stay" }));
    expect(fake.calls.map((c) => c.method)).not.toContain("join");
    expect(await sessionOf(fake)).toEqual(before);

    fireEvent.click(await button("Join"));
    fireEvent.click(await button("Leave and join"));
    await waitFor(async () => expect(await sessionOf(fake)).toEqual(["connected", "archipelago.gg:38281", "Mara"]));
  });

  it("Play with a patch asks once; Stay starts nothing, Leave starts the patch's game", async () => {
    const fake = new Fake({ scenario: "ready", delayMs: 0, now: () => 0 });
    fakes.push(fake);
    fake.connect("Stardew Valley", "Robin", "127.0.0.1:38281");
    render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: "home" });
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
    const asks = leaveAsks(fake);
    fake.openFiles(["/home/player/Downloads/AP_12345_P1_Bridge.apemerald"]);
    fireEvent.click(await button("Play"));
    await screen.findByRole("dialog");
    expect(asks.length).toBe(0);
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Stay" }));
    expect(fake.calls.map((c) => c.method)).not.toContain("playStart");
    expect(await sessionOf(fake)).toEqual(["connected", "127.0.0.1:38281", "Robin"]);

    fireEvent.click(await button("Play"));
    fireEvent.click(await button("Leave and start"));
    await waitFor(async () => expect(await sessionOf(fake)).toEqual(["connected", "archipelago.gg:38281", "Bridge"]));
  });

  it("Play of the live game, the patch's own game and player, asks nothing", async () => {
    const fake = new Fake({ scenario: "ready", delayMs: 0, now: () => 0 });
    fakes.push(fake);
    fake.connect("Pokemon Emerald", "Bridge", "archipelago.gg:38281");
    render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: "home" });
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
    const asks = leaveAsks(fake);
    fake.openFiles(["/home/player/Downloads/AP_12345_P1_Bridge.apemerald"]);
    fireEvent.click(await button("Play"));
    await waitFor(() => expect(fake.calls.map((c) => c.method)).toContain("playStart"));
    expect(asks.length).toBe(0);
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});

describe("starting while connected, from the pages", () => {
  it("Play by myself asks once; Stay changes nothing", async () => {
    const fake = app("runsLive");
    await toRuns();
    fireEvent.click(await button("Games"));
    fireEvent.click(await screen.findByRole("button", { name: /Stardew Valley/ }));
    fireEvent.click(await button("Play by myself"));
    const asks = leaveAsks(fake);
    fireEvent.click(await button("Start playing"));
    await screen.findByRole("group", { name: /You're playing Sleepy Lantern/ });
    expect(asks.length).toBe(1);
    fireEvent.click(await button("Stay"));
    expect(await sessionOf(fake)).toEqual(["connected", "127.0.0.1:38281", "Robin"]);
  });

  it("Play by myself, Leave ends in the new run's tracker", async () => {
    const fake = app("runsLive");
    await toRuns();
    fireEvent.click(await button("Games"));
    fireEvent.click(await screen.findByRole("button", { name: /Stardew Valley/ }));
    fireEvent.click(await button("Play by myself"));
    fireEvent.input(await screen.findByLabelText("Your name in the game"), { target: { value: "Ash" } });
    const asks = leaveAsks(fake);
    fireEvent.click(await button("Start playing"));
    fireEvent.click(await button("Leave and start"));
    await finishStart(fake);
    expect(asks.length).toBe(1);
    const title = (await fake.backend.games()).find((g) => g.name === "Ash")!.title;
    await openNewTracker(title);
    expect((await sessionOf(fake))[2]).toBe("Ash");
  });

  it("I was invited asks once; Stay changes nothing", async () => {
    const fake = app("runsLive");
    await toRuns();
    fireEvent.click(await button("I was invited"));
    fireEvent.input(await screen.findByPlaceholderText("https://archipelago.gg/…"), { target: { value: "https://archipelago.gg/room/aBcD123" } });
    fireEvent.click(await button("Continue"));
    const asks = leaveAsks(fake);
    fireEvent.click(await screen.findByRole("radio", { name: /Bridge/ }));
    fireEvent.click(await button("Join"));
    await screen.findByRole("group", { name: /You're playing Sleepy Lantern/ });
    expect(asks.length).toBe(1);
    fireEvent.click(await button("Stay"));
    expect(await sessionOf(fake)).toEqual(["connected", "127.0.0.1:38281", "Robin"]);
  });

  it("I was invited, Leave ends in the invited game's tracker", async () => {
    const fake = app("runsLive");
    await toRuns();
    fireEvent.click(await button("I was invited"));
    fireEvent.input(await screen.findByPlaceholderText("https://archipelago.gg/…"), { target: { value: "https://archipelago.gg/room/aBcD123" } });
    fireEvent.click(await button("Continue"));
    fireEvent.click(await screen.findByRole("radio", { name: /Bridge/ }));
    fireEvent.click(await button("Join"));
    await screen.findByRole("group", { name: /You're playing Sleepy Lantern/ });
    fireEvent.click(await button("Leave and start"));
    await waitFor(async () => expect(await sessionOf(fake)).toEqual(["connected", "archipelago.gg:38281", "Bridge"]));
  });
});

describe("Starting reached by continuing another run", () => {
  async function continueFriday() {
    const fake = app("runsLive");
    await toRuns();
    fireEvent.click(await button("Continue Friday Crew"));
    fireEvent.click(await button("Leave and start"));
    await finishStart(fake);
    return fake;
  }

  it("Open the tracker shows the new run's tracker", async () => {
    await continueFriday();
    await openNewTracker("Friday Crew");
  });

  it("Home shows Runs, still connected", async () => {
    const fake = await continueFriday();
    fireEvent.click(await button("Home"));
    expect(await screen.findByRole("heading", { name: RUNS })).toBeTruthy();
    expect((await fake.backend.session()).status.kind).toBe("connected");
    expect(fake.calls.map((c) => c.method)).not.toContain("disconnect");
  });
});

// Connected to a game elsewhere before the screen under test is opened.
function connected(scenario: string, screenName = "home") {
  const fake = new Fake({ scenario, delayMs: 0, now: () => 0 });
  fakes.push(fake);
  fake.connect("Pokemon Emerald", "Bridge", "archipelago.gg:12345");
  render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: screenName });
  return fake;
}
const ELSEWHERE = ["connected", "archipelago.gg:12345", "Bridge"];
const methods = (fake: Fake) => fake.calls.map((c) => c.method);
async function leaveTracker() {
  fireEvent.click(await button("Runs and games"));
  await waitFor(() => expect(document.querySelector(".sidebar")).toBeNull());
}

describe("Play with friends while connected", () => {
  async function startFriends() {
    const fake = connected("friendsCollecting");
    const asks = leaveAsks(fake);
    await leaveTracker();
    await screen.findByRole("heading", { name: RUNS });
    await waitFor(() => expect(document.querySelector("[data-run='g1'] button.act")).not.toBeNull());
    fireEvent.click(document.querySelector("[data-run='g1'] button.act")!);
    fireEvent.click(await button("Start the game"));
    await screen.findByRole("group", { name: /You're playing/ });
    return { fake, asks };
  }

  it("Stay stops the start and changes nothing", async () => {
    const { fake, asks } = await startFriends();
    fireEvent.click(await button("Stay"));
    await waitFor(async () => expect((await fake.backend.gameStartView())?.running).toBe(false));
    expect(await sessionOf(fake)).toEqual(ELSEWHERE);
    expect(methods(fake)).not.toContain("disconnect");
    expect(asks.length).toBe(1);
  });

  it("Leave ends in the new run's tracker", async () => {
    const { fake, asks } = await startFriends();
    fireEvent.click(await button("Leave and start"));
    await finishStart(fake);
    await openNewTracker("Friday Crew");
    expect((await sessionOf(fake))[2]).toBe("Ash");
    expect(asks.length).toBe(1);
  });
});

describe("Host while connected", () => {
  async function openHost() {
    fireEvent.click(await button("Advanced"));
    fireEvent.click(await screen.findByRole("menuitem", { name: /Host/ }));
  }
  async function hosted() {
    const fake = connected("ready");
    await leaveTracker();
    await openHost();
    fireEvent.click(await button("Choose files…"));
    fireEvent.click(await screen.findByRole("radio", { name: /On this computer/ }));
    await waitFor(async () => expect((await button("Create game") as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(await button("Create game"));
    fireEvent.click(await button(/^Join as /));
    await screen.findByRole("dialog");
    return fake;
  }
  async function joinHosted() {
    const fake = await hosted();
    fireEvent.click(await button("Leave and join"));
    await waitFor(() => expect(document.querySelector(".sidebar")).not.toBeNull());
    await waitFor(async () => expect((await sessionOf(fake)).slice(0, 2)).toEqual(["connected", "127.0.0.1:38281"]));
    expect(screen.queryByRole("dialog")).toBeNull();
    return fake;
  }

  it("Stay makes no join and changes nothing", async () => {
    const fake = await hosted();
    fireEvent.click(await button("Stay"));
    expect(methods(fake)).not.toContain("join");
    expect(await sessionOf(fake)).toEqual(ELSEWHERE);
  });

  it("Leave ends in the hosted game's tracker", async () => {
    const fake = await joinHosted();
    expect(methods(fake).filter((m) => m === "join")).toHaveLength(1);
  });

  for (const [name, method] of [["Stop game", "hostStop"], ["Host another game", "hostReset"]]) {
    it(`${name} disconnects the tracker from the hosted game first`, async () => {
      const fake = await joinHosted();
      await leaveTracker();
      await openHost();
      const from = fake.calls.length;
      fireEvent.click(await button(name));
      await waitFor(() => expect(methods(fake).slice(from)).toContain(method));
      const after = methods(fake).slice(from);
      expect(after.indexOf("disconnect")).toBeGreaterThanOrEqual(0);
      expect(after.indexOf("disconnect")).toBeLessThan(after.indexOf(method));
    });
  }
});

describe("Recipe's Play while connected", () => {
  async function pressPlay() {
    const fake = connected("recipeJoined", "recipe");
    fireEvent.input(await screen.findByLabelText("Address"), { target: { value: "archipelago.gg:38281" } });
    fireEvent.input(screen.getByLabelText("Your name"), { target: { value: "Farmer" } });
    // The question needs the session, which arrives just after the screen.
    await new Promise((r) => setTimeout(r, 0));
    fireEvent.click(await button("Play"));
    await screen.findByRole("dialog");
    return fake;
  }

  it("Stay does not call recipePlay", async () => {
    const fake = await pressPlay();
    fireEvent.click(await button("Stay"));
    await new Promise((r) => setTimeout(r, 0));
    expect(methods(fake)).not.toContain("recipePlay");
    expect(await sessionOf(fake)).toEqual(ELSEWHERE);
  });

  it("Leave calls recipePlay once", async () => {
    const fake = await pressPlay();
    fireEvent.click(await button("Leave and start"));
    await waitFor(() => expect(methods(fake).filter((m) => m === "recipePlay")).toHaveLength(1));
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
