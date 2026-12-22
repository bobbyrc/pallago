import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import App from "../src/App.svelte";
import { Fake } from "../src/lib/fake/fake";
import type { SavedGame } from "../src/lib/api";
import { actionOf, foundBy, metaOf, pillOf, runsOn, sortRuns, whoWith, withLive } from "../src/lib/runs";
import "./jsdom-motion";

const fakes: Fake[] = [];
// Opens the Runs page with a fake backend; `hold` stops one call (hold=games keeps the list loading).
function runs(scenario = "", hold = "") {
  const fake = new Fake({ scenario, hold, delayMs: 0, now: () => 0 });
  fakes.push(fake);
  render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: "runs" });
  return fake;
}
afterEach(() => { cleanup(); fakes.splice(0).forEach((f) => f.dispose()); });

const button = (name: string | RegExp) => screen.findByRole("button", { name });
const details = async (title: string) => fireEvent.click(await button(`Details for ${title}`));
const rowOf = (title: string) => screen.getByText(title, { selector: "b" }).closest("li") as HTMLElement;

// A run with the fields the Runs page reads; tests override what they check.
const run = (over: Partial<SavedGame> = {}): SavedGame => ({
  id: "g", game: "Stardew Valley", start: { kind: "recipe", id: "stardew" } as SavedGame["start"], name: "Robin",
  title: "Sleepy Lantern", createdMs: 0, playedMs: null, done: 0, total: 0, starting: false, joined: false,
  friends: null, collecting: false, website: false, finished: false, link: null, live: false, running: false, ...over,
});
const friend = (name: string) => ({ name, game: "A Link to the Past", missing: false, needsRom: false, romAddable: false });

describe("whoWith", () => {
  it("names the kind of run", () => {
    expect(whoWith(run({ joined: true }))).toBe("Joined a friend's game");
    expect(whoWith(run())).toBe("By myself");
    expect(whoWith(run({ friends: [] }))).toBe("With friends");
    expect(whoWith(run({ friends: [friend("Mara")] }))).toBe("With Mara");
    expect(whoWith(run({ friends: [friend("Mara"), friend("Jo")] }))).toBe("With Mara and Jo");
    expect(whoWith(run({ friends: [friend("Mara"), friend("Jo"), friend("Sam"), friend("Kit")] })))
      .toBe("With Mara, Jo and 2 more");
  });
});

describe("metaOf, actionOf, pillOf, runsOn", () => {
  it("builds the meta line from the game, the company and the time", () => {
    const now = 3 * 86_400_000;
    expect(metaOf(run({ playedMs: 0, friends: [friend("Mara")] }), now)).toBe("Stardew Valley · With Mara · 3 d ago");
    expect(metaOf(run({ createdMs: 0 }), now)).toBe("Stardew Valley · By myself · made 3 d ago");
  });

  it("names the action after the run, starting first", () => {
    expect(actionOf(run({ starting: true, collecting: true }))).toEqual({ text: "Open", name: "Open Sleepy Lantern" });
    expect(actionOf(run({ collecting: true }))).toEqual({ text: "Invite friends", name: "Invite friends to Sleepy Lantern" });
    expect(actionOf(run())).toEqual({ text: "Start", name: "Start Sleepy Lantern" });
    expect(actionOf(run({ playedMs: 1 }))).toEqual({ text: "Continue", name: "Continue Sleepy Lantern" });
  });

  it("gives the pill in the same order, and Finished with a check", () => {
    expect(pillOf(run({ starting: true, finished: true }))).toEqual({ text: "Starting…" });
    expect(pillOf(run({ collecting: true }))).toEqual({ text: "Inviting friends" });
    expect(pillOf(run({ finished: true }))).toEqual({ text: "Finished", icon: "check" });
    expect(pillOf(run())).toBeNull();
  });

  it("says where the run runs", () => {
    expect(runsOn(run({ website: true }))).toBe("archipelago.gg");
    expect(runsOn(run({ collecting: true }))).toBe("Not chosen yet");
    expect(runsOn(run())).toBe("This computer");
  });
});

describe("the Runs page", () => {
  it("shows each row's pill, meta and action", async () => {
    runs("runsAll");
    expect(await button("Open Sleepy Lantern")).toBeTruthy();
    expect(within(rowOf("Sleepy Lantern")).getByText("Starting…")).toBeTruthy();
    expect(await button("Continue Rainy Day Run")).toBeTruthy();
    expect(rowOf("Rainy Day Run").textContent).toContain("With Mara and Jo");
    expect(await button("Invite friends to Lucky Kettle")).toBeTruthy();
    expect(within(rowOf("Lucky Kettle")).getByText("Inviting friends")).toBeTruthy();
    expect(await button("Start Misty Pebble")).toBeTruthy();
    expect(rowOf("Calm River").textContent).toContain("Joined a friend's game");
    expect(rowOf("Friday Crew").textContent).toContain("With Mara, Jo and 2 more");
  });

  it("shows Active and Finished only when something is finished", async () => {
    runs("runsAll");
    expect(await screen.findByRole("radiogroup", { name: "Show" })).toBeTruthy();
    await fireEvent.click(await screen.findByRole("radio", { name: "Finished 1" }));
    expect(await button("Continue Quiet Harbor")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Continue Rainy Day Run" })).toBeNull();
  });

  it("says every run is finished when only finished runs exist", async () => {
    runs("runsFinished");
    expect(await screen.findByText("Every run here is finished.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Continue Quiet Harbor" })).toBeNull();
  });

  it("hides the tabs when nothing is finished", async () => {
    runs("runsMany");
    await button("New run");
    expect(screen.queryByRole("radiogroup", { name: "Show" })).toBeNull();
  });

  it("shows the empty state with Pick a game", async () => {
    const fake = runs("");
    expect(await screen.findByRole("heading", { name: "No runs yet" })).toBeTruthy();
    await fireEvent.click(await button("Pick a game"));
    expect(await screen.findByRole("heading", { name: "Your games" })).toBeTruthy();
    expect(fake.calls.some((c) => c.method === "games")).toBe(true);
  });

  it("shows a loading line until the list arrives", async () => {
    runs("", "games");
    expect(await screen.findByText("Getting your runs…")).toBeTruthy();
  });

  it("offers Try again after a failed read, then shows the runs", async () => {
    runs("runsFail");
    expect(await screen.findByText("pallago couldn't read your runs.")).toBeTruthy();
    await fireEvent.click(await button("Try again"));
    expect(await button("Continue Rainy Day Run")).toBeTruthy();
  });

  it("keeps the list when a refresh fails", async () => {
    const fake = runs("runsAll");
    await button("Continue Rainy Day Run");
    fake.backend.games = () => Promise.reject(new Error("offline"));
    await fireEvent.click(await button("Details for Calm River"));
    await fireEvent.click(await button("Delete run…"));
    await fireEvent.click(await button("Delete run"));
    expect(await screen.findByText("pallago couldn't refresh your runs, so this list may be out of date.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Continue Calm River" })).toBeNull();
    expect(await button("Continue Rainy Day Run")).toBeTruthy();
  });

  it("renames a run in the drawer: Escape cancels and leaves the drawer open, Enter saves", async () => {
    const fake = runs("runsAll");
    await details("Sleepy Lantern");
    await fireEvent.click(await button("Rename"));
    const field = await screen.findByRole("textbox", { name: "Name for Sleepy Lantern" });
    await fireEvent.input(field, { target: { value: "Nope" } });
    await fireEvent.keyDown(field, { key: "Escape" });
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.getByRole("dialog", { name: "Sleepy Lantern" })).toBeTruthy();
    expect(fake.calls.some((c) => c.method === "gameRename")).toBe(false);
    await fireEvent.click(await button("Rename"));
    const again = await screen.findByRole("textbox", { name: "Name for Sleepy Lantern" });
    await fireEvent.input(again, { target: { value: "  Friday run " } });
    await fireEvent.keyDown(again, { key: "Enter" });
    expect(await screen.findByText("Friday run", { selector: "b" })).toBeTruthy();
    expect(fake.calls.find((c) => c.method === "gameRename")?.args[1]).toBe("Friday run");
  });

  it("keeps a new title when an older read answers after the rename", async () => {
    const fake = runs("runsAll");
    await button("Continue Rainy Day Run");
    const stale = await fake.backend.games();   // the list before the rename, with the old title
    const original = fake.backend.games.bind(fake.backend);
    let answerOld!: (list: SavedGame[]) => void;
    let reads = 0;
    fake.backend.games = () => (++reads === 1 ? new Promise<SavedGame[]>((r) => (answerOld = r)) : original());
    // Deleting a run starts a read, which is held until the test answers it.
    await details("Calm River");
    await fireEvent.click(await button("Delete run…"));
    await fireEvent.click(await button("Delete run"));
    await details("Rainy Day Run");
    await fireEvent.click(await button("Rename"));
    const field = await screen.findByRole("textbox", { name: "Name for Rainy Day Run" });
    await fireEvent.input(field, { target: { value: "Renamed" } });
    await fireEvent.keyDown(field, { key: "Enter" });
    expect(await screen.findByText("Renamed", { selector: "b" })).toBeTruthy();
    answerOld(stale);
    await new Promise((r) => setTimeout(r, 0));
    expect(screen.queryByText("Rainy Day Run", { selector: "b" })).toBeNull();
    expect(screen.getByText("Renamed", { selector: "b" })).toBeTruthy();
  });

  it("keeps Rename in place while renaming, so nothing below moves", async () => {
    runs("runsAll");
    await details("Rainy Day Run");
    const rename = await button("Rename");
    await fireEvent.click(rename);
    await screen.findByRole("textbox", { name: "Name for Rainy Day Run" });
    expect(rename.isConnected).toBe(true);
    expect(rename.style.visibility).toBe("hidden");
    await fireEvent.keyDown(screen.getByRole("textbox"), { key: "Escape" });
    await waitFor(() => expect(document.activeElement).toBe(rename));
    expect(rename.style.visibility).toBe("visible");
  });

  it("after a refused delete, Keep it has focus and Escape closes only the box", async () => {
    const fake = runs("runsAll");
    await details("Rainy Day Run");
    await fireEvent.click(await button("Delete run…"));
    let refuse!: (e: Error) => void;
    fake.backend.gameForget = () => new Promise<void>((_, reject) => (refuse = reject));
    const del = await button("Delete run");
    del.focus();
    await fireEvent.click(del);
    refuse(new Error("Couldn't forget the game: the disk is full."));
    expect(await screen.findByText("Couldn't forget the game: the disk is full.")).toBeTruthy();
    await waitFor(() => expect(document.activeElement?.textContent).toBe("Keep it"));
    await fireEvent.keyDown(document.activeElement as Element, { key: "Escape" });
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(screen.getByRole("dialog", { name: "Rainy Day Run" })).toBeTruthy();
  });

  it("a rename that fails after the drawer closed shows its error on the page", async () => {
    const fake = runs("runsAll");
    await button("Continue Rainy Day Run");
    fake.backend.gameRename = () => Promise.reject(new Error("pallago couldn't save that name."));
    await details("Rainy Day Run");
    await fireEvent.click(await button("Rename"));
    const field = await screen.findByRole("textbox", { name: "Name for Rainy Day Run" });
    await fireEvent.input(field, { target: { value: "Other" } });
    await fireEvent.click(document.querySelector(".backdrop") as Element);
    expect(screen.queryByRole("dialog")).toBeNull();
    await fireEvent.blur(field);
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toBe("pallago couldn't save that name.");
  });

  it("shows a friends run's players, and a joined run as set up by a friend", async () => {
    runs("runsAll");
    await details("Rainy Day Run");
    const drawer = screen.getByRole("dialog", { name: "Rainy Day Run" });
    expect(within(drawer).getByText("Robin, Mara, Jo")).toBeTruthy();
    expect(within(drawer).getByText("Runs on")).toBeTruthy();
    await details("Calm River");
    const joined = screen.getByRole("dialog", { name: "Calm River" });
    expect(within(joined).getByText("A friend")).toBeTruthy();
    expect(within(joined).queryByRole("button", { name: "Save settings file…" })).toBeNull();
  });

  it("copies the invite link, and only the website run has the button", async () => {
    const fake = runs("runsAll");
    await details("Rainy Day Run");
    await fireEvent.click(await button("Copy invite link"));
    expect(await screen.findByText("Copied")).toBeTruthy();
    expect(fake.calls.find((c) => c.method === "copyText")?.args).toEqual(["https://archipelago.gg/room/aBcD123"]);
    await details("Lucky Kettle");
    expect(screen.queryByRole("button", { name: "Copy invite link" })).toBeNull();
  });

  it("asks before deleting a website run, keeps it on Keep it, and deletes it", async () => {
    const fake = runs("runsAll");
    await details("Rainy Day Run");
    await fireEvent.click(await button("Delete run…"));
    const ask = screen.getByRole("alertdialog", { name: "Delete Rainy Day Run?" });
    expect(ask.textContent).toContain("The game on archipelago.gg stays there.");
    expect(document.activeElement?.textContent).toBe("Keep it");
    await fireEvent.keyDown(ask, { key: "Escape" });
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(screen.getByRole("dialog", { name: "Rainy Day Run" })).toBeTruthy();
    await waitFor(() => expect(document.activeElement?.textContent).toBe("Delete run…"));
    await fireEvent.click(await button("Delete run…"));
    await fireEvent.click(await button("Delete run"));
    await waitFor(() => expect(screen.queryByRole("button", { name: "Continue Rainy Day Run" })).toBeNull());
    expect(fake.calls.find((c) => c.method === "gameForget")?.args).toEqual(["r2"]);
  });

  it("shows a refused delete in the box, which stays open", async () => {
    runs("runsDeleteFails");
    await details("Rainy Day Run");
    await fireEvent.click(await button("Delete run…"));
    await fireEvent.click(await button("Delete run"));
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.getByRole("alertdialog")).toBeTruthy();
  });

  it("a starting run cannot be deleted", async () => {
    runs("runsAll");
    await details("Sleepy Lantern");
    expect(screen.getByText("This run is starting. Stop it before you delete it.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Delete run…" })).toBeNull();
  });

  it("deleting the last run focuses Pick a game", async () => {
    runs("runsFinished");
    await fireEvent.click(await screen.findByRole("radio", { name: "Finished 1" }));
    await details("Quiet Harbor");
    await fireEvent.click(await button("Delete run…"));
    await fireEvent.click(await button("Delete run"));
    await waitFor(() => expect(document.activeElement?.textContent).toBe("Pick a game"));
  });

  it("never nests a button inside a button", async () => {
    runs("runsAll");
    await details("Rainy Day Run");
    expect(document.querySelectorAll("button button").length).toBe(0);
  });
});

describe("sortRuns and foundBy", () => {
  const ids = (list: SavedGame[]) => list.map((g) => g.id).join(" ");

  it("Most recent: last played, else made, newest first; ties keep their order", () => {
    const list = [run({ id: "a", playedMs: 5 }), run({ id: "b", createdMs: 9 }), run({ id: "c", createdMs: 99, playedMs: 1 }), run({ id: "d", playedMs: 5 })];
    expect(ids(sortRuns(list, "recent"))).toBe("b a d c");
    expect(ids(list)).toBe("a b c d");   // the list it was given is left alone
  });

  it("Progress: the largest share first, then the most recent; no counts yet comes last, after 0 done", () => {
    const list = [
      run({ id: "none", playedMs: 99 }), run({ id: "zero", total: 10, playedMs: 1 }), run({ id: "half-old", done: 1, total: 2, playedMs: 1 }),
      run({ id: "all", done: 3, total: 3 }), run({ id: "half-new", done: 50, total: 100, playedMs: 2 }), run({ id: "none-newer", playedMs: 100 }),
    ];
    expect(ids(sortRuns(list, "progress"))).toBe("all half-new half-old zero none-newer none");
  });

  it("Name: ignores case and accents, and puts numbers in number order", () => {
    const titled = (...titles: string[]) => titles.map((title, i) => run({ id: title, title, playedMs: i }));
    expect(sortRuns(titled("Run 10", "zebra", "\u00c9clair", "run 2", "Eagle", "apple"), "name").map((g) => g.title))
      .toEqual(["apple", "Eagle", "\u00c9clair", "run 2", "Run 10", "zebra"]);
    // The same name but for case and accents is a tie, so the most recent is first.
    expect(sortRuns(titled("Cafe", "CAF\u00c9", "cafe\u0301"), "name").map((g) => g.playedMs)).toEqual([2, 1, 0]);
  });

  it("Game: by the game's title, then the most recent; a game not known yet comes last", () => {
    const list = [run({ id: "?", game: "", playedMs: 99 }), run({ id: "z", game: "Zillion" }), run({ id: "p-old", game: "Pok\u00e9mon", playedMs: 1 }), run({ id: "p-new", game: "pokemon", playedMs: 2 })];
    expect(ids(sortRuns(list, "game"))).toBe("p-new p-old z ?");
  });

  it("keeps the live run first in every order", () => {
    const list = [run({ id: "a", title: "A", game: "A", done: 9, total: 10, playedMs: 9 }), run({ id: "live", title: "Z", game: "" })];
    const live = { run: list[1], name: "Z", reconnecting: false, done: 0, total: 0 };
    for (const sort of ["recent", "progress", "name", "game"] as const) expect(ids(withLive(sortRuns(list, sort), live))).toBe("live a");
  });

  it("finds a run by its title or its game, ignoring case, accents and surrounding spaces", () => {
    const g = run({ title: "Caf\u00e9 Crew", game: "Pok\u00e9mon Emerald" });
    for (const q of ["", "  ", "cafe", " CR\u00c9W ", "pokemon", "emerald"]) expect(foundBy(g, q), q).toBe(true);
    expect(foundBy(g, "zelda")).toBe(false);
  });
});

describe("sorting and searching the Runs page", () => {
  const titles = () => [...document.querySelectorAll(".run b.title")].map((el) => el.textContent);
  const search = () => screen.findByRole("searchbox", { name: "Search runs" });
  const type = async (value: string) => fireEvent.input(await search(), { target: { value } });
  const sortBy = async (value: string) => fireEvent.change(await screen.findByRole("combobox", { name: "Sort" }), { target: { value } });
  const focused = () => document.activeElement?.getAttribute("aria-label") ?? document.activeElement?.textContent;

  it("offers four orders, starts at Most recent, and shares the choice between the tabs", async () => {
    const fake = runs("runsAll");
    const menu = await screen.findByRole("combobox", { name: "Sort" }) as HTMLSelectElement;
    expect([...menu.options].map((o) => o.text)).toEqual(["Most recent", "Progress", "Name", "Game"]);
    expect(menu.value).toBe("recent");
    expect(titles()).toEqual(["Sleepy Lantern", "Rainy Day Run", "Lucky Kettle", "Calm River", "Misty Pebble", "Friday Crew"]);
    await sortBy("name");
    expect(titles()).toEqual(["Calm River", "Friday Crew", "Lucky Kettle", "Misty Pebble", "Rainy Day Run", "Sleepy Lantern"]);
    await fireEvent.click(screen.getByRole("radio", { name: "Finished 1" }));
    expect((screen.getByRole("combobox", { name: "Sort" }) as HTMLSelectElement).value).toBe("name");
    await waitFor(() => expect(fake.calls.filter((c) => c.method === "setRunsSort").map((c) => c.args)).toEqual([["name"]]));
  });

  it("opens in the stored order after a restart, with no other order shown first", async () => {
    const fake = runs("runsAll");
    await sortBy("progress");
    await waitFor(async () => expect(await fake.backend.runsSort()).toBe("progress"));
    cleanup();
    // The stored order answers after the list does; the rows must wait for it.
    fake.backend.runsSort = () => new Promise((r) => setTimeout(() => r("progress"), 30));
    const seen = new Set<string>();
    const watch = new MutationObserver(() => { if (titles().length) seen.add(titles().join()); });
    watch.observe(document.body, { childList: true, subtree: true });
    render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: "runs" });
    await button("Continue Rainy Day Run");
    watch.disconnect();
    expect([...seen]).toEqual(["Rainy Day Run,Sleepy Lantern,Calm River,Friday Crew,Lucky Kettle,Misty Pebble"]);
  });

  it("a failed read means Most recent, and a failed save keeps the order for the session and says nothing", async () => {
    const fake = new Fake({ scenario: "runsAll", delayMs: 0, now: () => 0 });
    fakes.push(fake);
    fake.backend.runsSort = () => Promise.reject(new Error("no"));
    fake.backend.setRunsSort = () => Promise.reject(new Error("disk full"));
    render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: "runs" });
    expect((await screen.findByRole("combobox", { name: "Sort" }) as HTMLSelectElement).value).toBe("recent");
    await sortBy("name");
    await fireEvent.click(await button("Games"));
    await fireEvent.click(await button("Runs"));
    expect((await screen.findByRole("combobox", { name: "Sort" }) as HTMLSelectElement).value).toBe("name");
    expect(titles()[0]).toBe("Calm River");
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("filters as you type, counts the matches in both tabs, keeps the tabs at 0, and stays while switching", async () => {
    runs("runsAll");
    await type("  SUPER ");
    expect(titles()).toEqual(["Misty Pebble"]);
    expect(screen.getByRole("radio", { name: "Active 1" })).toBeTruthy();
    await fireEvent.click(screen.getByRole("radio", { name: "Finished 1" }));
    expect(titles()).toEqual(["Quiet Harbor"]);
    expect((await search() as HTMLInputElement).value).toBe("  SUPER ");
    await type("misty");
    expect(screen.getByRole("radio", { name: "Finished 0" })).toBeTruthy();
    expect(screen.getByText("No finished run matches \u201cmisty\u201d.")).toBeTruthy();
    expect(titles()).toEqual([]);
  });

  it("says when nothing matches, politely, and Clear search puts focus back in the box", async () => {
    runs("runsAll");
    await search();
    const status = document.querySelector(".page > [role=status]")!;   // there before it has anything to say, so the words are announced
    expect(status.textContent?.trim()).toBe("");
    await type(" zelda ");
    expect(status.textContent?.trim()).toBe("No active run matches \u201czelda\u201d.");
    await fireEvent.click(await button("Clear search"));
    expect((await search() as HTMLInputElement).value).toBe("");
    expect(titles().length).toBe(6);
    expect(focused()).toBe("Search runs");
    expect(status.textContent?.trim()).toBe("");
  });

  it("forgets the search on leaving the page", async () => {
    runs("runsAll");
    await type("calm");
    await fireEvent.click(await button("Games"));
    await fireEvent.click(await button("Runs"));
    expect((await search() as HTMLInputElement).value).toBe("");
  });

  it("hides Search and Sort under two runs, and a search in progress then no longer hides the run left", async () => {
    runs("runsFail");   // two runs, once the first read has failed
    await fireEvent.click(await button("Try again"));
    await type("rainy");
    await details("Rainy Day Run");
    await fireEvent.click(await button("Delete run\u2026"));
    await fireEvent.click(await button("Delete run"));
    await waitFor(() => expect(screen.queryByRole("searchbox")).toBeNull());
    expect(screen.queryByRole("combobox", { name: "Sort" })).toBeNull();
    expect(screen.getByRole("radio", { name: "Finished 1" })).toBeTruthy();
    await waitFor(() => expect(focused()).toBe("New run"));
    await fireEvent.click(screen.getByRole("radio", { name: "Finished 1" }));
    expect(titles()).toEqual(["Quiet Harbor"]);
  });

  it("closing the details of an only run that finished meanwhile focuses New run, as there is no search box", async () => {
    const fake = new Fake({ scenario: "runsFinished", delayMs: 0, now: () => 0 });
    fakes.push(fake);
    const finish = (finished: boolean) => { const f = fake as unknown as { savedGames: SavedGame[] }; f.savedGames = f.savedGames.map((g) => ({ ...g, finished })); };
    finish(false);
    render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: "runs" });
    await details("Quiet Harbor");
    finish(true);
    await fireEvent.click(await button("Rename"));   // a rename reads the list again
    const field = await screen.findByRole("textbox", { name: "Name for Quiet Harbor" });
    await fireEvent.input(field, { target: { value: "Done" } });
    await fireEvent.keyDown(field, { key: "Enter" });
    expect(await screen.findByText("Every run here is finished.")).toBeTruthy();
    await fireEvent.click(await button("Close"));
    await waitFor(() => expect(focused()).toBe("New run"));
  });

  it("a hidden live run shows the header's button and leaves focus in the box", async () => {
    runs("runsLive");
    const box = await search();
    box.focus();
    expect(document.querySelector("header .live")).toBeNull();
    await type("rainy");
    expect(titles()).toEqual(["Rainy Day Run"]);
    expect(document.querySelector("header .live")).toBeTruthy();
    expect(document.activeElement).toBe(box);
  });

  const rename = async (from: string, to: string) => {
    await details(from);
    await fireEvent.click(await button("Rename"));
    const field = await screen.findByRole("textbox", { name: `Name for ${from}` });
    await fireEvent.input(field, { target: { value: to } });
    await fireEvent.keyDown(field, { key: "Enter" });
    expect(await screen.findByRole("dialog", { name: to })).toBeTruthy();
  };

  it("a renamed run moves to its new place, and closing its details focuses its row", async () => {
    runs("runsAll");
    await sortBy("name");
    await rename("Calm River", "Zebra");
    expect(titles().at(-1)).toBe("Zebra");
    await fireEvent.click(await button("Close"));
    await waitFor(() => expect(focused()).toBe("Details for Zebra"));
  });

  it("details stay open when a rename filters the run out, and closing them focuses the search box", async () => {
    runs("runsAll");
    await type("calm");
    await rename("Calm River", "Zebra");
    expect(titles()).toEqual([]);
    await fireEvent.click(await button("Close"));
    await waitFor(() => expect(focused()).toBe("Search runs"));
  });

  it("a delete focuses the next row shown, and the search box after the last match", async () => {
    runs("runsAll");
    await sortBy("name");
    await type("r");
    const [first, second] = titles();
    const remove = async (title: string) => {
      await details(title);
      await fireEvent.click(await button("Delete run\u2026"));
      await fireEvent.click(await button("Delete run"));
    };
    await remove(first!);
    await waitFor(() => expect(focused()).toBe(`Details for ${second}`));
    await type("misty");
    await remove("Misty Pebble");
    await waitFor(() => expect(focused()).toBe("Search runs"));
  });
});
