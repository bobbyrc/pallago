import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import App from "../src/App.svelte";
import { Fake } from "../src/lib/fake/fake";
import type { SavedGame } from "../src/lib/api";

// polish: "reduce motion" on, as the screenshots run.
import "./jsdom-motion";

HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
const fakes: Fake[] = [];
function start(scenario = "", appScreen = "home") {
  const fake = new Fake({ scenario, delayMs: 0, now: () => 0 });
  fakes.push(fake);
  render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: appScreen });
  return fake;
}
afterEach(() => { cleanup(); fakes.splice(0).forEach((f) => f.dispose()); });

const button = (name: string | RegExp) => screen.findByRole("button", { name });
const RUNS = "Your runs";
const GAMES = "Your games";

describe("The first screen's pages", () => {
  it("opens on Runs when a run is saved", async () => {
    start("games");
    expect(await screen.findByRole("heading", { name: RUNS })).toBeTruthy();
    expect(screen.queryByRole("heading", { name: GAMES })).toBeNull();
  });

  it("opens on Games when no run is saved, with no Continue heading", async () => {
    start();
    expect(await screen.findByRole("heading", { name: GAMES })).toBeTruthy();
    expect(screen.queryByRole("heading", { name: "Continue" })).toBeNull();
  });

  it("opens on Games when games() fails", async () => {
    start("runsFail");
    expect(await screen.findByRole("heading", { name: GAMES })).toBeTruthy();
  });

  it("shows neither page until games() answers", async () => {
    const fake = new Fake({ scenario: "", delayMs: 0, now: () => 0 });
    fakes.push(fake);
    let answer: (runs: SavedGame[]) => void = () => {};
    fake.backend.games = () => new Promise<SavedGame[]>((resolve) => (answer = resolve));
    render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: "home" });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(screen.queryByRole("heading", { name: RUNS })).toBeNull();
    expect(screen.queryByRole("heading", { name: GAMES })).toBeNull();
    answer([]);
    expect(await screen.findByRole("heading", { name: GAMES })).toBeTruthy();
  });

  it("the switch changes the page, marks the current one and keeps focus on it", async () => {
    start("games");
    await screen.findByRole("heading", { name: RUNS });
    await fireEvent.click(await button("Games"));
    expect(await screen.findByRole("heading", { name: GAMES })).toBeTruthy();
    // The switch is part of each page's header, so it is a new element after the change.
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole("button", { name: "Games" })));
    expect(screen.getByRole("button", { name: "Games" }).getAttribute("aria-current")).toBe("page");
    expect(screen.getByRole("button", { name: "Runs" }).getAttribute("aria-current")).toBeNull();
  });

  it("Back from I was invited lands on Runs when it was opened from Runs", async () => {
    start("games");
    await fireEvent.click(await button("I was invited"));
    await fireEvent.click(await button("Back"));
    expect(await screen.findByRole("heading", { name: RUNS })).toBeTruthy();
  });

  it("Back from I was invited lands on Games when it was opened from Games", async () => {
    start();
    await fireEvent.click(await button("I was invited"));
    await fireEvent.click(await button("Back"));
    expect(await screen.findByRole("heading", { name: GAMES })).toBeTruthy();
  });

  it("disconnecting lands on Runs", async () => {
    const fake = start("games", "games");
    await screen.findByRole("heading", { name: GAMES });
    fake.connect();
    expect(await screen.findByRole("heading", { name: "61 of 194 checks" })).toBeTruthy();
    await fireEvent.click(await button("Disconnect"));
    expect(await screen.findByRole("heading", { name: RUNS })).toBeTruthy();
  });

  for (const [scenario, heading] of [["games", RUNS], ["", GAMES]] as const) {
    describe(`dropped files on ${heading}`, () => {
      it("offers to host a dropped .yaml settings file", async () => {
        const fake = start(scenario);
        await screen.findByRole("heading", { name: heading });
        fake.dropFiles({ kind: "drop", paths: ["/home/player/Downloads/Bridge.yaml"] });
        expect(await button("Host a game with this")).toBeTruthy();
      });

      it("opens I was invited for a dropped patch", async () => {
        const fake = start(scenario);
        await screen.findByRole("heading", { name: heading });
        fake.dropFiles({ kind: "drop", paths: ["/tmp/AP_1_P1_Bridge.apemerald"] });
        expect(await button("Open the tracker")).toBeTruthy();
        expect(fake.calls.find((c) => c.method === "gameJoinFile")?.args).toEqual(["/tmp/AP_1_P1_Bridge.apemerald", undefined]);
      });

      it("opens Community for a dropped .apworld", async () => {
        const fake = start(scenario);
        await screen.findByRole("heading", { name: heading });
        fake.dropFiles({ kind: "drop", paths: ["/home/player/Downloads/sburbelago.apworld"] });
        expect(await screen.findByText("From the file sburbelago.apworld.")).toBeTruthy();
      });

      it("says what it can't open", async () => {
        const fake = start(scenario);
        await screen.findByRole("heading", { name: heading });
        fake.dropFiles({ kind: "drop", paths: ["/home/player/Downloads/notes.txt"] });
        expect((await screen.findByRole("alert")).textContent).toBe("pallago can't open notes.txt here.");
      });
    });
  }
});
