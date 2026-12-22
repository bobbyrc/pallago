import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import App from "../src/App.svelte";
import KeysOption from "../src/lib/KeysOption.svelte";
import { Fake } from "../src/lib/fake/fake";
// runfix-progress:
import Starting from "../src/screens/Starting.svelte";
import PlayAlone from "../src/screens/PlayAlone.svelte";
import type { Backend, PallagoEvent, SavedGame, Shell, StartView, StepState } from "../src/lib/api";

// polish: "reduce motion" on, as the screenshots run.
import "./jsdom-motion";

const fakes: Fake[] = [];
function start(scenario = "", appScreen = "home") {
  const fake = new Fake({ scenario, delayMs: 0, now: () => 0 });
  fakes.push(fake);
  render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: appScreen });
  return fake;
}
afterEach(() => { cleanup(); fakes.splice(0).forEach((f) => f.dispose()); });

const button = (name: string | RegExp) => screen.findByRole("button", { name });
// flows: the screens for people who know Archipelago open from the Advanced menu in the title bar.
const advanced = async (item: string | RegExp) => {
  await fireEvent.click(await button("Advanced"));
  await fireEvent.click(await screen.findByRole("menuitem", { name: item }));
};

describe("App routing", () => {
  it("starts at the Library", async () => {
    start();
    expect(await screen.findByRole("heading", { name: "Your games" })).toBeTruthy();
  });

  it("shows the tracker while connected and the first screen after disconnecting", async () => {
    const fake = start();
    await screen.findByRole("heading", { name: "Your games" });
    fake.connect();
    expect(await screen.findByRole("heading", { name: "61 of 194 checks" })).toBeTruthy();
    expect(screen.getByText("Pokemon Emerald", { selector: ".title-bar > span" })).toBeTruthy();   // the title bar shows the game
    await fireEvent.click(await button("Disconnect"));
    expect(await screen.findByRole("heading", { name: "Your games" })).toBeTruthy();
  });

  it("names the native window after the room, and only when the title changes", async () => {
    const fake = start();
    const titles = () => fake.calls.filter((c) => c.method === "setWindowTitle").map((c) => c.args[0]);
    await waitFor(() => expect(titles()).toEqual(["pallago"]));
    fake.connect();
    await waitFor(() => expect(titles()).toEqual(["pallago", "Pokemon Emerald"]));
    fake.connect("Pokemon Emerald", "Other");   // another session event, same game
    await screen.findByText("Playing as Other");
    expect(titles()).toEqual(["pallago", "Pokemon Emerald"]);
    await fireEvent.click(await button("Disconnect"));
    await waitFor(() => expect(titles()).toEqual(["pallago", "Pokemon Emerald", "pallago"]));
  });

  it("goes from Join to the tracker once connected", async () => {
    const fake = start("", "join");
    await fireEvent.input(await screen.findByLabelText("Room link"), { target: { value: "localhost:38281" } });
    await fireEvent.click(await button("Continue"));
    await fireEvent.input(await screen.findByLabelText("Your player name"), { target: { value: "Bridge" } });
    await fireEvent.click(await button("Join"));
    expect(await screen.findByRole("heading", { name: /of 194 checks/ })).toBeTruthy();
    expect(fake.calls.find((c) => c.method === "join")?.args).toEqual(["localhost:38281", "Bridge", null]);
  });

  // invited: a friend's file dropped on the first screen goes to "I was invited" at the Play step.
  it("starts the game a patch file dropped on the first screen is for", async () => {
    const fake = start();
    await screen.findByRole("heading", { name: "Your games" });
    fake.dropFiles({ kind: "drop", paths: ["/tmp/AP_1_P1_Bridge.apemerald"] });
    expect(await button("Open the tracker")).toBeTruthy();
    expect(fake.calls.find((c) => c.method === "gameJoinFile")?.args).toEqual(["/tmp/AP_1_P1_Bridge.apemerald", undefined]);
  });

  it("opens Play for a patch file opened from the file manager", async () => {
    const fake = start();
    await screen.findByRole("heading", { name: "Your games" });
    fake.openFiles(["/tmp/notes.txt", "/tmp/AP_1_P1_Bridge.apemerald"]);
    expect(await screen.findByText("Your Pokemon Emerald ROM")).toBeTruthy();
    expect(fake.calls.find((c) => c.method === "playOpen")?.args).toEqual(["/tmp/AP_1_P1_Bridge.apemerald"]);
  });
});

describe("The first screen", () => {
  it("says when a dropped file is none of patch, .apworld or .yaml", async () => {
    const fake = start();
    await screen.findByRole("heading", { name: "Your games" });
    fake.dropFiles({ kind: "drop", paths: ["/home/player/Downloads/notes.txt"] });
    expect((await screen.findByRole("alert")).textContent).toBe("pallago can't open notes.txt here.");
  });
  it("shows a remembered game under Continue, and Continue opens the Play step", async () => {
    start("games");
    await button("Continue Sleepy Lantern");
    expect(screen.getByRole("heading", { name: "Continue" })).toBeTruthy();
    await fireEvent.click(await button("Continue Sleepy Lantern"));
    expect(await button("Open the tracker")).toBeTruthy();
    expect(screen.queryByRole("heading", { name: "Your games" })).toBeNull();
  });
  it("tells two runs of one game apart: the run's name is the headline, the game starts the small line", async () => {
    start("gamesTwoRuns");
    expect(await button("Continue Sleepy Lantern")).toBeTruthy();
    expect(await button("Continue Rainy Day Run")).toBeTruthy();
    expect(screen.getAllByText(/^Stardew Valley · By myself/)).toHaveLength(2);
  });
  it("renames a run in place: Enter saves, Escape cancels, leaving the field saves, empty picks a new name", async () => {
    const fake = start("gamesTwoRuns");
    const rename = async (title: string, value: string, key: string) => {
      await fireEvent.click(await button(`Rename ${title}`));
      const field = await screen.findByRole("textbox", { name: `Name for ${title}` });
      await fireEvent.input(field, { target: { value } });
      await fireEvent.keyDown(field, { key });
    };
    await rename("Sleepy Lantern", "Nope", "Escape");
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(fake.calls.some((c) => c.method === "gameRename")).toBe(false);
    await rename("Sleepy Lantern", "  Friday run ", "Enter");
    expect(await button("Continue Friday run")).toBeTruthy();
    expect(fake.calls.find((c) => c.method === "gameRename")?.args).toEqual(["g1", "Friday run"]);
    await fireEvent.click(await button("Rename Rainy Day Run"));
    const blurred = await screen.findByRole("textbox", { name: "Name for Rainy Day Run" });
    await fireEvent.input(blurred, { target: { value: "Saturday" } });
    await fireEvent.blur(blurred);
    expect(await button("Continue Saturday")).toBeTruthy();
    await rename("Saturday", "   ", "Enter");
    await waitFor(() => expect(screen.queryByRole("button", { name: "Continue Saturday" })).toBeNull());
    expect(fake.calls.filter((c) => c.method === "gameRename").at(-1)?.args).toEqual(["g6", ""]);
  });
  it("lists all four remembered games when there are more than three", async () => {
    start("gamesMany");
    await fireEvent.click(await button("All 4 games you started"));
    for (const title of ["Sleepy Lantern", "Quiet Harbor", "Lucky Kettle", "Calm River"]) {
      expect(await button(`Continue ${title}`)).toBeTruthy();
    }
  });
  it("says Pick a game to play. until a game has been played", async () => {
    start();
    expect(await screen.findByText("Pick a game to play.")).toBeTruthy();
    cleanup();
    start("games");
    await button("Continue Sleepy Lantern");
    expect(screen.queryByText("Pick a game to play.")).toBeNull();
  });
  it("offers to host a dropped .yaml settings file", async () => {
    const fake = start();
    await screen.findByRole("heading", { name: "Your games" });
    fake.dropFiles({ kind: "drop", paths: ["/home/player/Downloads/Bridge.yaml"] });
    expect(await button("Host a game with this")).toBeTruthy();
  });
  it("shows the room's host:port on Join after a link lookup", async () => {
    start("", "join");
    await fireEvent.input(await screen.findByLabelText("Room link"), { target: { value: "https://archipelago.gg/room/aBcD123" } });
    await fireEvent.click(await button("Continue"));
    expect(await screen.findByText("Room: archipelago.gg:38281")).toBeTruthy();
  });
  it("lists recent rooms with Resume in the Advanced menu, and Resume opens Join with that room", async () => {
    const fake = start("recent");
    await fireEvent.click(await button("Advanced"));
    expect(await screen.findByRole("menuitem", { name: "Resume Pokemon Emerald as Bridge on https://archipelago.gg/room/aBcD123" })).toBeTruthy();
    await fireEvent.click(screen.getByRole("menuitem", { name: "Resume A Link to the Past as Mara on 127.0.0.1:38281" }));
    // Resume opens Join with the room filled in, and joins it.
    await waitFor(() => expect(fake.calls.find((c) => c.method === "join")?.args).toEqual(["127.0.0.1:38281", "Mara", null]));
  });
  it("gives two recent rooms with the same game and player distinct Resume names", async () => {
    const fake = new Fake({ scenario: "", delayMs: 0, now: () => 0 });
    fakes.push(fake);
    fake.backend.recentRooms = async () => [
      { target: "archipelago.gg:38281", name: "Bridge", game: "Pokemon Emerald" },
      { target: "127.0.0.1:38281", name: "Bridge", game: "Pokemon Emerald" },
    ];
    render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: "home" });
    await fireEvent.click(await button("Advanced"));
    expect(await screen.findByRole("menuitem", { name: "Resume Pokemon Emerald as Bridge on archipelago.gg:38281" })).toBeTruthy();
    expect(await screen.findByRole("menuitem", { name: "Resume Pokemon Emerald as Bridge on 127.0.0.1:38281" })).toBeTruthy();
  });
});

describe("Join", () => {
  it("shows the back end's sentence for a link it can't read", async () => {
    start("", "join");
    await fireEvent.input(await screen.findByLabelText("Room link"), { target: { value: "nope" } });
    await fireEvent.click(await button("Continue"));
    expect((await screen.findByRole("alert")).textContent).toMatch(/doesn't look like a room link/);
  });
  it("shows a refusal and stays on the name step", async () => {
    start("", "join");
    await fireEvent.input(await screen.findByLabelText("Room link"), { target: { value: "localhost:38281" } });
    await fireEvent.click(await button("Continue"));
    await fireEvent.input(await screen.findByLabelText("Your player name"), { target: { value: "Nobody" } });
    await fireEvent.click(await button("Join"));
    expect((await screen.findByRole("alert")).textContent).toBe("No player with that name is in this room.");
  });
});

describe("Tracker", () => {
  it("offers Available while availability is ready, and Left otherwise", async () => {
    const fake = start("", "home");
    fake.connect();
    expect(await screen.findByRole("radio", { name: "Available" })).toBeTruthy();
    cleanup();
    const off = start("off");
    off.connect();
    expect(await screen.findByRole("radio", { name: "Left" })).toBeTruthy();
    expect(screen.getByText("pallago can't tell what's available in this game yet.")).toBeTruthy();
  });
  it("asks the back end to filter, and toggles a region open", async () => {
    const fake = start();
    fake.connect();
    // The first screen fades out after the tracker shows; its own "All" radio must not be the one clicked.
    await waitFor(() => expect(screen.queryByRole("heading", { name: "Your games" })).toBeNull());
    await fireEvent.click(await screen.findByRole("radio", { name: "All" }));
    expect(fake.calls.at(-1)).toEqual({ method: "setTrackerFilter", args: ["all"] });
    const region = await button(/^Dewford Town/);
    expect(region.getAttribute("aria-expanded")).toBe("false");
    await fireEvent.click(region);
    expect(region.getAttribute("aria-expanded")).toBe("true");
  });
  it("celebrates a finished game", async () => {
    const fake = start("finished");
    fake.connect();
    expect(await screen.findByRole("heading", { name: "All 194 checks done!" })).toBeTruthy();
  });
});

describe("Host", () => {
  it("creates a game on this computer with the password", async () => {
    const fake = start("", "host");
    await fireEvent.click(await button("Choose files…"));
    await fireEvent.click(await screen.findByRole("radio", { name: /On this computer/ }));
    await fireEvent.input(screen.getByLabelText("Password for friends, optional"), { target: { value: "pw" } });
    await fireEvent.click(await button("Create game"));
    expect(await screen.findByText("Your game is ready")).toBeTruthy();
    expect(fake.calls.find((c) => c.method === "hostCreate")?.args).toEqual([{ kind: "thisComputer", password: "pw" }]);
    expect(screen.getByText("Password: pw")).toBeTruthy();
  });
  it("marks the player whose file needs a fix", async () => {
    start("hostFails", "host");
    await fireEvent.click(await button("Choose files…"));
    await fireEvent.click(await button("Create game"));
    expect(await screen.findByText("Needs a fix")).toBeTruthy();
  });
});

describe("Play", () => {
  it("shows a failed step with Try again and Back to the checklist", async () => {
    start("launchFails", "play");
    await fireEvent.click(await button("Play"));
    expect(await screen.findByText(/RetroArch didn't answer/)).toBeTruthy();
    await fireEvent.click(await button("Back to the checklist"));
    expect(await screen.findByText("Read from your patch file. Check these, then you're in:")).toBeTruthy();
  });
  it("offers Open RetroArch after a failed core install, and opens it through the back end", async () => {
    const fake = start("coreError", "play");
    await fireEvent.click(await button("Install"));
    expect(await screen.findByText(/Couldn't install it automatically/)).toBeTruthy();
    await fireEvent.click(await button("Open RetroArch"));
    expect(fake.calls.some((c) => c.method === "playOpenRetroarch")).toBe(true);
  });
  it("drops the install error once a focus refresh finds the core", async () => {
    const fake = start("coreError", "play");
    await fireEvent.click(await button("Install"));
    await screen.findByText(/Couldn't install it automatically/);
    fake.focusWindow();
    expect(await screen.findByText("Installed")).toBeTruthy();
    expect(screen.queryByText(/Couldn't install it automatically/)).toBeNull();
  });
  it("asks the back end to refresh the checklist when the window regains focus", async () => {
    const fake = start("", "play");
    await screen.findByText("Your Pokemon Emerald ROM");
    fake.focusWindow();
    expect(fake.calls.some((c) => c.method === "playRefresh")).toBe(true);
  });
  it("opens the RetroArch page through the shell", async () => {
    const fake = start("", "play");
    await fireEvent.click(await button("Get RetroArch"));
    expect(fake.opened).toEqual(["https://www.retroarch.com/?page=platforms"]);
  });
  // play:
  it("passes the room password to the back end", async () => {
    const fake = start("ready", "play");
    await fireEvent.input(await screen.findByLabelText("Room password, if your room has one"), { target: { value: "hunter2" } });
    expect(fake.calls.filter((c) => c.method === "playSetPassword").at(-1)?.args).toEqual(["hunter2"]);
  });
  it("comes back from the tracker when RetroArch closes, and plays again", async () => {
    const fake = start("retroarchClosed", "play");
    await fireEvent.click(await button("Play"));
    await fireEvent.click(await button("Play again"));
    expect(fake.calls.filter((c) => c.method === "playStart")).toHaveLength(2);
  });
});

describe("Player file", () => {
  it("saves every option's value to the chosen path", async () => {
    const fake = start("", "playerFile");
    await fireEvent.click(await button("Pokemon Emerald"));
    await screen.findByText("Randomize Badges");
    await fireEvent.input(screen.getByLabelText("Player name"), { target: { value: "Bridge" } });
    const save = await button("Save");
    await waitFor(() => expect((save as HTMLButtonElement).disabled).toBe(false));
    await fireEvent.click(save);
    expect(await screen.findByText(/Saved to/)).toBeTruthy();
    await fireEvent.click(await button("Show in folder"));
    expect(fake.calls.find((c) => c.method === "showInFolder")?.args).toEqual(["/home/player/Documents/Bridge - Pokemon Emerald.yaml"]);
    const [game, name, values, path] = fake.calls.find((c) => c.method === "savePlayerFile")!.args as [string, string, Record<string, unknown>, string];
    expect([game, name, path]).toEqual(["Pokemon Emerald", "Bridge", "/home/player/Documents/Bridge - Pokemon Emerald.yaml"]);
    expect(Object.keys(values)).toHaveLength(15);
    expect(values.goal).toBe(0);
  });
  // options:
  it("edits set and dict options and saves them sorted", async () => {
    const fake = start("", "playerFile");
    await fireEvent.click(await button("Pokemon Emerald"));
    await screen.findByText("Randomize Badges");
    await fireEvent.input(screen.getByLabelText("Player name"), { target: { value: "Bridge" } });
    await fireEvent.click(await button(/^Remove Roadblocks: None/));
    await fireEvent.click(screen.getByLabelText("Route 110 Aqua Grunts"));
    await fireEvent.click(screen.getByLabelText("Aqua Hideout Grunts"));
    await button("Remove Roadblocks: Aqua Hideout Grunts, Route 110 Aqua Grunts");
    await fireEvent.click(await button(/^Dexsanity Encounter Types: 3 chosen/));
    await fireEvent.click(screen.getByLabelText("Water"));
    await fireEvent.click(await button(/^Start Inventory: None/));
    await fireEvent.input(screen.getByLabelText("Search Start Inventory"), { target: { value: "potion" } });
    expect(screen.queryByLabelText("Repel")).toBeNull();
    await fireEvent.change(screen.getByLabelText("Potion"), { target: { value: "3" } });
    await fireEvent.change(screen.getByLabelText("Max Potion"), { target: { value: "-2" } });   // clamped to 0: left out
    await button("Start Inventory: Potion ×3");
    const save = await button("Save");
    await waitFor(() => expect((save as HTMLButtonElement).disabled).toBe(false));
    await fireEvent.click(save);
    await screen.findByText(/Saved to/);
    const values = fake.calls.find((c) => c.method === "savePlayerFile")!.args[2] as Record<string, unknown>;
    expect(values.remove_roadblocks).toEqual(["Aqua Hideout Grunts", "Route 110 Aqua Grunts"]);
    expect(values.dexsanity_encounter_types).toEqual(["Fishing", "Land"]);
    expect(values.start_inventory).toEqual({ Potion: 3 });
    expect(values.exclude_locations).toEqual([]);
  });
  it("keeps counts at or above the minimum when a dict has no maximum", async () => {
    const reported: unknown[] = [];
    render(KeysOption, { option: { key: "filler", name: "Filler", description: "", type: "dict", default: {}, choices: null,
      min: null, max: null, named: null, keys: ["Gold", "Ruby"] }, value: {}, onchange: (v: unknown) => reported.push(v) });
    await fireEvent.click(await button(/^Filler: None/));
    await fireEvent.change(screen.getByLabelText("Ruby"), { target: { value: "-2" } });
    await fireEvent.change(screen.getByLabelText("Gold"), { target: { value: "7" } });
    expect(reported).toEqual([{}, { Gold: 7 }]);
  });
  it("copies the YAML for the host and says so", async () => {
    const fake = start("", "playerFile");
    await fireEvent.click(await button("Pokemon Emerald"));
    await screen.findByText("Randomize Badges");
    await fireEvent.input(screen.getByLabelText("Player name"), { target: { value: "Bridge" } });
    const copy = await button("Copy");
    await waitFor(() => expect((copy as HTMLButtonElement).disabled).toBe(false));
    await fireEvent.click(copy);
    expect(await screen.findByText("Copied. Paste it to your host.")).toBeTruthy();
    const yaml = "name: Bridge\ngame: Pokemon Emerald\nPokemon Emerald: {}\n";
    expect(fake.calls.filter((c) => c.method === "playerFileYaml" || c.method === "copyText").map((c) => c.method))
      .toEqual(["playerFileYaml", "copyText"]);
    expect(fake.calls.find((c) => c.method === "copyText")?.args).toEqual([yaml]);
  });
});

describe("Host and drops", () => {
  it("adds the files of a drop on the window, by full path", async () => {
    const fake = start("", "host");
    await screen.findByText("Drop player files here");
    fake.dropFiles({ kind: "drop", paths: ["/home/player/Downloads/Bridge.yaml"] });
    expect(await screen.findByText("Bridge")).toBeTruthy();
    expect(fake.calls.find((c) => c.method === "hostAdd")?.args).toEqual([["/home/player/Downloads/Bridge.yaml"]]);
  });
});

// library:
describe("First screen drawer", () => {
  const card = (name: string) => screen.getByRole("button", { name: new RegExp("^" + name) });

  it("Play by myself opens the Settings step with the game picked, and Back returns to the first screen", async () => {
    start("libraryPlay", "home");
    await fireEvent.click(await button(/^Pokemon Emerald/));
    await fireEvent.click(await button("Play by myself"));
    expect(await screen.findByRole("heading", { name: "How do you want to play Pokemon Emerald?" })).toBeTruthy();
    await fireEvent.click(await button("Back"));
    expect(await screen.findByRole("heading", { name: "Your games" })).toBeTruthy();
  });

  it("Play with friends opens the Settings step for a PC game, with a Next button", async () => {
    start("", "home");
    await fireEvent.click(await button(/^Stardew Valley/));
    await fireEvent.click(await button("Play with friends"));
    expect(await screen.findByRole("heading", { name: "How do you want to play Stardew Valley?" })).toBeTruthy();
    expect(await button("Next")).toBeTruthy();
  });

  it("a ROM game with no ROM offers a folder, and a game Play can't start says so", async () => {
    start("", "home");
    await fireEvent.click(await button(/^Pokemon Emerald/));
    expect(await button("Add a ROM folder…")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Play by myself" })).toBeNull();
    await fireEvent.click(card("Super Mario Land 2"));
    expect(await screen.findByText("pallago can't set this game up yet. You can still join a room for it and track it here.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Play by myself" })).toBeNull();
  });

  it("rescans the library once per back end, not again when the first screen comes back", async () => {
    const fake = start();
    await waitFor(() => expect(fake.calls.filter((c) => c.method === "libraryRescan")).toHaveLength(1));
    await advanced("Join by address");
    await fireEvent.click(await button("Home"));
    expect(await screen.findByRole("heading", { name: "Your games" })).toBeTruthy();
    expect(fake.calls.filter((c) => c.method === "libraryRescan").length).toBe(1);
  });

  it("All 4 games you started lists four Continue buttons, and Continue opens the Play step", async () => {
    start("gamesMany");
    await fireEvent.click(await button("All 4 games you started"));
    expect(screen.getAllByRole("button", { name: /^Continue / })).toHaveLength(4);
    await fireEvent.click(await button("Continue Sleepy Lantern"));
    expect(await button("Open the tracker")).toBeTruthy();
  });

  it("a PC game whose folder isn't found offers a folder and its setup details, not Play", async () => {
    start("recipeNotFound", "home");
    await fireEvent.click(await button(/^Stardew Valley/));
    expect(await button("Choose its folder…")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Play by myself" })).toBeNull();
    await fireEvent.click(await button("Setup details for Stardew Valley"));
    expect(await screen.findByText("pallago records every file it changes, and Remove setup puts the game folder back.")).toBeTruthy();
  });

  it("Escape closes the Play by myself settings and returns to the first screen", async () => {
    start("", "home");
    await fireEvent.click(await button(/^Stardew Valley/));
    await fireEvent.click(await button("Play by myself"));
    expect(await screen.findByRole("heading", { name: "How do you want to play Stardew Valley?" })).toBeTruthy();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(await screen.findByRole("heading", { name: "Your games" })).toBeTruthy();
  });
});

describe("Library", () => {
  const playOpened = (fake: Fake) => fake.calls.filter((c) => c.method === "playOpen").map((c) => c.args[0]);
  const card = (name: string) => screen.getByRole("button", { name: new RegExp("^" + name) });
  /** The ROM folders drawer, opened from its header button. */
  const openFolders = async () => fireEvent.click(await button(/^ROM folders/));

  it("opens on the Library, rescans, and adds a folder", async () => {
    const fake = start();
    expect(await screen.findByRole("heading", { name: "Your games" })).toBeTruthy();
    await waitFor(() => expect(fake.calls.some((c) => c.method === "libraryRescan")).toBe(true));
    expect(await screen.findByText(/Add the folders where you keep your ROMs/)).toBeTruthy();
    await fireEvent.click(await button("Add folder…"));
    await openFolders();
    expect(await screen.findByText("/home/player/ROMs")).toBeTruthy();
    expect(fake.calls.find((c) => c.method === "libraryAddFolder")?.args).toEqual(["/home/player/ROMs"]);
  });

  it("plays the remembered patch", async () => {
    const fake = start("libraryPlay", "home");
    await fireEvent.click(await button(/^Pokemon Emerald/));
    await fireEvent.click(await screen.findByText("Other ways to play"));
    expect(await screen.findByText("Patch: AP_12345_P1_Bridge.apemerald")).toBeTruthy();
    await fireEvent.click(await button("Play this patch"));
    await waitFor(() => expect(playOpened(fake)).toEqual(["/home/player/Downloads/AP_12345_P1_Bridge.apemerald"]));
    expect(fake.calls.some((c) => c.method === "pickFiles")).toBe(false);
  });

  it("asks for the patch when none is remembered", async () => {
    const fake = start("libraryMixed", "home");
    await fireEvent.click(await button(/^Pokemon Emerald/));
    await fireEvent.click(await screen.findByText("Other ways to play"));
    await fireEvent.click(await button("Play a patch file…"));
    await waitFor(() => expect(fake.calls.find((c) => c.method === "pickFiles")?.args).toEqual(["Choose your Pokemon Emerald patch file", ["apemerald"], false]));
    expect(playOpened(fake)).toEqual(["/home/player/Downloads/AP_12345_P1_Bridge.apemerald"]);
  });

  it("lists unrecognised files and counts the rest", async () => {
    start("libraryUnrecognised", "home");
    await openFolders();
    expect(await screen.findByText("UNRECOGNISED FILES")).toBeTruthy();
    expect(screen.getByText("Homebrew 001.gba")).toBeTruthy();
    expect(screen.getByText("and 20 more")).toBeTruthy();
    expect(await screen.findByText(/Found 3 ROMs · 120 unrecognised files/)).toBeTruthy();
  });
});

describe("Library scan progress", () => {
  it("says how far the scan is, and keeps the count out of the live announcement", async () => {
    const fake = new Fake({ scenario: "libraryMixed", hold: "scan", delayMs: 0, now: () => 0 });
    fakes.push(fake);
    render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: "home" });
    const count = (await screen.findAllByText("412 of 1,904 files"))[0];
    expect(count.getAttribute("aria-hidden")).toBe("true");
    expect(count.closest("[aria-live=polite]")?.textContent).toContain("Looking for ROMs…");
  });
});

describe("Library sources", () => {
  it("names a ROM found in a zip and what was fixed", async () => {
    start("libraryMixed", "home");
    await fireEvent.click(await button(/^Super Metroid(?! &)/));
    expect((await screen.findByText("Super Metroid (Japan, USA) (En,Ja).smc")).textContent).toBe("Super Metroid (Japan, USA) (En,Ja).smc");
    expect(screen.getByText("in SNES.zip · header removed")).toBeTruthy();
    await fireEvent.click(await button(/^ROM folders/));
    expect(screen.getByText("Chrono Trigger (Japan).sfc").parentElement!.textContent).toBe("Chrono Trigger (Japan).sfc\u00a0in SNES.zip");
  });
});

// game-info: every game's title and description, and the games pallago can't set up.
describe("Library game info", () => {
  const card = (name: string) => screen.getByRole("button", { name: new RegExp("^" + name) });
  const search = async (text: string) => fireEvent.input(await screen.findByRole("searchbox", { name: "Search games" }), { target: { value: text } });

  it("shows SMZ3 by its full name on the card and the placeholder cover, and finds it by either name", async () => {
    start("libraryMixed", "home");
    await screen.findByRole("button", { name: /^Pokemon Emerald/ });
    const smz3 = card("Super Metroid & A Link to the Past Crossover");
    expect(smz3.querySelector(".name")?.textContent).toBe("Super Metroid & A Link to the Past Crossover");
    await waitFor(() => expect(smz3.querySelector(".fallback .title")?.textContent).toBe("Super Metroid & A Link to the Past Crossover"));
    await search("smz3");
    expect(card("Super Metroid & A Link to the Past Crossover")).toBeTruthy();
    await search("crossover");
    expect(card("Super Metroid & A Link to the Past Crossover")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Pokemon Emerald/ })).toBeNull();
  });

  it("shows the description under the title in the opened view, and none on the cards", async () => {
    start("libraryMixed", "home");
    await fireEvent.click(await button(/^Super Metroid & A Link to the Past Crossover/));
    const dialog = await screen.findByRole("dialog", { name: "Super Metroid & A Link to the Past Crossover" });
    expect(within(dialog).getByRole("heading", { name: "Super Metroid & A Link to the Past Crossover" })).toBeTruthy();
    expect(within(dialog).getByText(/doors leading between them.*It needs both ROMs\./).textContent).toContain("both games' items shuffled together");
    expect(document.querySelectorAll(".game-card .description")).toHaveLength(0);
  });

  // smz3:
  it("shows each of SMZ3's two ROMs, and names the one that is missing", async () => {
    start("libraryOnePart", "home");
    await fireEvent.click(await button(/^Super Metroid & A Link to the Past Crossover/));
    const dialog = await screen.findByRole("dialog", { name: "Super Metroid & A Link to the Past Crossover" });
    expect(card("Super Metroid & A Link to the Past Crossover").textContent).toContain("Needs ROM");
    expect(within(dialog).getByText("Super Metroid (Japan, USA)")).toBeTruthy();
    expect(within(dialog).getByText("A Link to the Past (Japan 1.0)").nextElementSibling?.textContent).toBe("Missing");
    expect(within(dialog).getByText(/builds this game from your ROMs of Super Metroid \(Japan, USA\) and A Link to the Past \(Japan 1\.0\)/)).toBeTruthy();
    expect(within(dialog).queryByRole("button", { name: "Play by myself" })).toBeNull();
  });

  it("makes SMZ3 ready once both of its ROMs are found", async () => {
    start("libraryMixed", "home");
    await screen.findByRole("button", { name: /^Pokemon Emerald/ });
    expect(card("Super Metroid & A Link to the Past Crossover").textContent).toContain("Ready");
    await fireEvent.click(card("Super Metroid & A Link to the Past Crossover"));
    const dialog = await screen.findByRole("dialog", { name: "Super Metroid & A Link to the Past Crossover" });
    expect(within(dialog).queryByText("Missing")).toBeNull();
    expect(within(dialog).getByRole("button", { name: "Play by myself" })).toBeTruthy();
  });

  it("shows no description box for a game without one", async () => {
    start("libraryMixed", "home");
    await fireEvent.click(await button(/^Mario & Luigi Superstar Saga/));
    const dialog = await screen.findByRole("dialog", { name: "Mario & Luigi Superstar Saga" });
    expect(dialog.querySelector(".description")).toBeNull();
  });

  it("marks a game pallago can't set up, in Other games, and opens it with no play buttons", async () => {
    start("libraryMixed", "home");
    await screen.findByRole("button", { name: /^Pokemon Emerald/ });
    expect(card("Hollow Knight").textContent).toContain("Not supported");
    const sections = [...document.querySelectorAll("section")].map((s) => s.querySelector("h2")?.textContent);
    expect(sections.at(-1)).toBe("Other games · 3");
    // community-library: the consoles moved from the sidebar to the console menu.
    await fireEvent.click(screen.getByRole("button", { name: /All consoles/ }));
    const consoles = within(screen.getByRole("menu", { name: "Console" })).getAllByRole("menuitemradio").map((b) => b.textContent);
    expect(consoles.at(-1)).toContain("Other games");
    await fireEvent.keyDown(screen.getByRole("menu", { name: "Console" }), { key: "Escape" });
    await fireEvent.click(card("Hollow Knight"));
    const dialog = await screen.findByRole("dialog", { name: "Hollow Knight" });
    expect(within(dialog).getByText(/Beneath the fading town of Dirtmouth/)).toBeTruthy();
    expect(within(dialog).getByText("pallago can't set this game up yet. You can still join a room for it and track it here.")).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: "I was invited" })).toBeTruthy();
    for (const label of [/Play by myself/, /Play with friends/, /Add a ROM folder/, /Setup details/]) expect(within(dialog).queryByRole("button", { name: label })).toBeNull();
    expect(within(dialog).queryByText("ROM")).toBeNull();
  });

  it("counts unsupported games under All but leaves them out of Ready to play and Needs something", async () => {
    start("libraryPlay", "home");
    await screen.findByRole("button", { name: /^Pokemon Emerald/ });
    expect(screen.getByRole("button", { name: /^All games/ }).textContent).toContain("27");
    await fireEvent.click(screen.getByText("Ready to play", { exact: true }));
    expect(screen.queryByRole("button", { name: /^Hollow Knight/ })).toBeNull();
    await fireEvent.click(screen.getByText("Needs something", { exact: true }));
    expect(screen.queryByRole("button", { name: /^Hollow Knight/ })).toBeNull();
    await fireEvent.click(screen.getByText("All", { exact: true }));
    expect(card("Hollow Knight")).toBeTruthy();
  });
});

describe("Library order", () => {
  const card = (name: string) => screen.getByRole("button", { name: new RegExp("^" + name) });
  // A shelf's cards, by name, in display order.
  const shelf = (label: string) => [...document.querySelectorAll("section")]
    .find((s) => s.querySelector("h2")?.textContent?.replace(/ · \d+$/, "") === label)!;
  const names = (label: string) => [...shelf(label).querySelectorAll(".game-card .name")].map((n) => n.textContent);

  it("puts Play ready first, then needs something, then the rest, each alphabetical", async () => {
    start("libraryMixed", "home");
    await screen.findByRole("button", { name: /^Pokemon Emerald/ });
    expect(names("Game Boy Advance")).toEqual(["Pokemon Emerald", "Castlevania - Circle of the Moon", "Mario & Luigi Superstar Saga", "MegaMan Battle Network 3", "Yu-Gi-Oh! 2006"]);
    expect(names("Game Boy")).toEqual(["Pokemon Red and Blue", "Super Mario Land 2"]);
  });

  it("says Not supported only for games Play can't start", async () => {
    start("", "home");
    await screen.findByRole("button", { name: /^Pokemon Emerald/ });
    expect(card("Super Mario Land 2").textContent).toContain("Not supported");
    expect(card("Pokemon Emerald").textContent).not.toContain("Not supported");
    expect(card("Pokemon Emerald").textContent).toContain("Needs ROM");
    expect(card("Super Metroid & A Link to the Past Crossover").textContent).toContain("Needs ROM");
    expect(card("Super Mario Land 2").querySelectorAll(".pill")).toHaveLength(1);
  });
});

describe("Community games", () => {
  // jsdom has no modal dialogs; the browser's own is covered by the Playwright states.
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.open = false;
    this.dispatchEvent(new Event("close"));
  };
  const installs = (fake: Fake, method: string) => fake.calls.filter((c) => c.method === method).map((c) => c.args[0]);

  it("opens from Advanced and installs a listed game only after the confirmation", async () => {
    const fake = start("community", "home");
    await advanced("Community games");
    expect(await screen.findByRole("heading", { name: "Community games" })).toBeTruthy();
    await fireEvent.click(await button("Install SBURBelago"));
    expect(await screen.findByRole("heading", { name: "Install SBURBelago 2.1.0?" })).toBeTruthy();
    expect(screen.getByText("From SephDB/SBURBelago on GitHub.")).toBeTruthy();
    expect(screen.getByText(/Python code that runs on this computer/)).toBeTruthy();
    expect(installs(fake, "communityInstall")).toEqual([]);
    await fireEvent.click(await button("Install"));
    await waitFor(() => expect(installs(fake, "communityInstall")).toEqual(["sburbelago"]));
    expect(await screen.findByText("From SephDB/SBURBelago")).toBeTruthy();
  });

  it("installs nothing when the confirmation is cancelled", async () => {
    const fake = start("community", "community");
    await fireEvent.click(await button("Install Celeste 64"));
    await fireEvent.click(await button("Cancel"));
    await waitFor(() => expect(screen.queryByRole("heading", { name: /^Install Celeste 64/ })).toBeNull());
    expect(installs(fake, "communityInstall")).toEqual([]);
  });

  it("searches the list and hides 18+ games until asked", async () => {
    const fake = start("community", "community");
    expect(await screen.findByText("Time Rifters")).toBeTruthy();
    expect(screen.queryByText("Metal Gear Solid")).toBeNull();
    await fireEvent.click(screen.getByLabelText("Show 18+ games"));
    expect(await screen.findByText("Metal Gear Solid")).toBeTruthy();
    expect(installs(fake, "communityShowAfterDark")).toEqual([true]);
    await fireEvent.input(screen.getByLabelText("Search the community list"), { target: { value: "circular chain" } });
    await waitFor(() => expect(screen.queryByText("Time Rifters")).toBeNull());
    expect(screen.getByText("SBURBelago")).toBeTruthy();
  });

  it("hides tools and add-ons, from search too, until asked", async () => {
    const fake = start("community", "community");
    expect(await screen.findByText("Time Rifters")).toBeTruthy();
    await fireEvent.input(screen.getByLabelText("Search the community list"), { target: { value: "tracker" } });
    expect(await screen.findByText("No games match “tracker”.")).toBeTruthy();
    const toggle = screen.getByLabelText<HTMLInputElement>("Show tools and add-ons");
    expect(toggle.checked).toBe(false);
    await fireEvent.click(toggle);
    expect(await screen.findByText("Universal Tracker")).toBeTruthy();
    expect(installs(fake, "communityShowNonGames")).toEqual([true]);
  });

  it("offers an update and shows a load error with Archipelago's message", async () => {
    start("communityError", "community");
    expect(await screen.findByRole("button", { name: "Update to 1.0.13" })).toBeTruthy();
    expect(screen.getAllByText("Couldn't load")).toHaveLength(2);
    expect(screen.getByText("ModuleNotFoundError: No module named 'worlds.timerifters.Options'")).toBeTruthy();
    expect(screen.getByText(/pallago moved it to .*worlds-disabled/)).toBeTruthy();
  });

  it("routes a dropped .apworld from the first screen to the confirmation", async () => {
    const fake = start("community");
    await screen.findByRole("heading", { name: "Your games" });
    fake.dropFiles({ kind: "drop", paths: ["/home/player/Downloads/sburbelago.apworld"] });
    expect(await screen.findByRole("heading", { name: "Install SBURBelago 2.1.0?" })).toBeTruthy();
    expect(screen.getByText("From the file sburbelago.apworld.")).toBeTruthy();
    await fireEvent.click(await button("Install"));
    await waitFor(() => expect(installs(fake, "communityInstallFile")).toEqual(["/home/player/Downloads/sburbelago.apworld"]));
    expect(fake.calls.find((c) => c.method === "communityInstallFile")?.args[1]).toBe("e3a972d2");
  });

  // changed-world:
  it("says when an older version was installed because the newest file changed, and installs it anyway only after a warning", async () => {
    const fake = start("communityChanged", "community");
    await fireEvent.click(await button("Install SBURBelago"));
    await fireEvent.click(await button("Install"));
    expect(await screen.findByText("SBURBelago 2.1.0 was changed after it was listed, so pallago installed 2.0.3 instead.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Update to 2.1.0" })).toBeNull();
    await fireEvent.click(await button("Install the changed file anyway…"));
    expect(await screen.findByRole("heading", { name: "Install SBURBelago 2.1.0 anyway?" })).toBeTruthy();
    expect(screen.getByText("From SephDB/SBURBelago on GitHub.")).toBeTruthy();
    expect(screen.getByText(/nothing has checked the new one/)).toBeTruthy();
    expect(screen.getByText("Replaces version 2.0.3.")).toBeTruthy();
    expect(installs(fake, "communityInstallChanged")).toEqual([]);
    await fireEvent.click(await button("Install anyway"));
    await waitFor(() => expect(fake.calls.find((c) => c.method === "communityInstallChanged")?.args).toEqual(["sburbelago", "2.1.0", "9f2c41d0"]));
    expect(await screen.findByText("From SephDB/SBURBelago · not checked against the community list")).toBeTruthy();
    expect(screen.queryByText(/was changed after it was listed/)).toBeNull();
  });
});

// recipes:
describe("PC game recipes", () => {
  const recipeInstalls = (fake: Fake) => fake.calls.filter((c) => c.method === "recipeInstall").map((c) => c.args[0]);

  it("lists a ready PC game in the Library and opens its checklist", async () => {
    start("recipeReady", "home");
    await fireEvent.click(await button(/^Stardew Valley/));
    await fireEvent.click(await button("Setup details for Stardew Valley"));
    expect(await screen.findByRole("heading", { name: "Stardew Valley" })).toBeTruthy();
    // runfix-setup: in no game of it, so no room and no Play: Play by myself starts one.
    expect(screen.queryByRole("heading", { name: "YOUR GAME" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Play" })).toBeNull();
    await fireEvent.click(await button("Play by myself"));
    expect(await screen.findByRole("heading", { name: "How do you want to play Stardew Valley?" })).toBeTruthy();
  });

  it("shows the set-up program, its release and arguments, and sets up on Set up", async () => {
    const fake = start("", "recipe");
    await fireEvent.click(await button("Set up…"));
    expect(await screen.findByRole("heading", { name: "Set up Stardew Valley?" })).toBeTruthy();
    expect(screen.getByText("SMAPI.Installer")).toBeTruthy();
    expect(screen.getByText(/from SMAPI 4\.5\.2 \(SMAPI-4\.5\.2-installer\.zip\)/)).toBeTruthy();
    expect(screen.getByText(/^--install --game-path .* --no-prompt$/)).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Set up" }));   // a string name matches exactly, so not "Set up…"
    await waitFor(() => expect(recipeInstalls(fake)).toEqual(["stardew-valley"]));
  });

  it("disables Play until both the address and the slot are filled", async () => {
    start("recipeJoined", "recipe");   // runfix-setup: Play shows only in a game of it
    expect((await button("Play")).hasAttribute("disabled")).toBe(false);
    await fireEvent.input(screen.getByLabelText("Address"), { target: { value: "" } });
    expect((await button("Play")).hasAttribute("disabled")).toBe(true);
    await fireEvent.input(screen.getByLabelText("Address"), { target: { value: "archipelago.gg:38281" } });
    await fireEvent.input(screen.getByLabelText("Your name"), { target: { value: " " } });
    expect((await button("Play")).hasAttribute("disabled")).toBe(true);
  });

  // runfix-setup: the confirmation names the recipe's folders; what setup caused there goes without a second prompt.
  it("removes what setup caused in the recipe's folders with no second prompt", async () => {
    start("recipeReady", "recipe");
    await fireEvent.click(await button("Remove setup…"));
    expect(screen.getByLabelText("Folders whose new files go too").textContent).toContain("Contents/MacOS/save-backups");
    expect(screen.getByText(/copies of your saves/)).toBeTruthy();
    await fireEvent.click(await button("Remove setup"));
    expect(await screen.findByRole("heading", { name: "Setup removed" })).toBeTruthy();
    expect(screen.getByText("The game folder matches how it was before setup.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Delete these too…" })).toBeNull();
  });

  it("still asks about what's new outside the recipe's folders", async () => {
    start("recipeLeftovers", "recipe");
    expect(await screen.findByRole("heading", { name: "Left over from setup" })).toBeTruthy();
    expect(screen.getByText("Contents/MacOS/Mods/ContentPatcher/manifest.json")).toBeTruthy();
    expect(await button("Delete these too…")).toBeTruthy();
  });
});

// invited:
describe("I was invited", () => {
  const paste = async (link: string) => {
    await fireEvent.input(await screen.findByLabelText("Link from your friend"), { target: { value: link } });
    await fireEvent.click(await button("Continue"));
  };

  it("opens from the first screen's I was invited button, and a link asks which player you are, then joins as that player", async () => {
    const fake = start();
    await fireEvent.click(await button(/I was invited/));
    await paste("https://archipelago.gg/room/aBcD123");
    await fireEvent.click(await screen.findByRole("radio", { name: /Bridge/ }));
    await fireEvent.click(await button("Join"));
    expect(await button("Open the tracker")).toBeTruthy();
    expect(fake.calls.find((c) => c.method === "gameJoin")?.args).toEqual(["https://archipelago.gg/room/aBcD123", "Bridge", "Stardew Valley", ""]);
  });

  it("asks for the name when an address lists no players", async () => {
    const fake = start("", "invited");
    await paste("localhost:38281");
    await fireEvent.input(await screen.findByLabelText("Your name in the game"), { target: { value: "Bridge" } });
    await fireEvent.click(await button("Join"));
    await button("Open the tracker");
    expect(fake.calls.find((c) => c.method === "gameJoin")?.args).toEqual(["localhost:38281", "Bridge", "", ""]);
  });

  it("a join form sends the run's optional name too", async () => {
    const fake = start("", "invited");
    await paste("localhost:38281");
    await fireEvent.input(await screen.findByLabelText("Your name in the game"), { target: { value: "Bridge" } });
    await fireEvent.input(screen.getByLabelText("Name this run (optional)"), { target: { value: "Trip" } });
    await fireEvent.click(await button("Join"));
    await button("Open the tracker");
    expect(fake.calls.find((c) => c.method === "gameJoin")?.args[3]).toBe("Trip");
  });

  it("says why a link is wrong, in plain words, and stays on the box", async () => {
    start("", "invited");
    await paste("https://archipelago.gg/room/missing");
    expect((await screen.findByRole("alert")).textContent).toContain("This game is gone from archipelago.gg.");
    expect(screen.getByLabelText("Link from your friend")).toBeTruthy();
  });

  it("asks for the friend's file for a ROM game, then goes on", async () => {
    const fake = start("", "invited");
    await paste("https://archipelago.gg/room/aBcD123");
    await fireEvent.click(await screen.findByRole("radio", { name: /Mara/ }));
    await fireEvent.click(await button("Join"));
    await fireEvent.click(await button("Choose the file…"));
    expect(await button("Open the tracker")).toBeTruthy();
    await waitFor(() => expect(screen.getByRole("button", { name: "Open the tracker" }).hasAttribute("disabled")).toBe(false));
    expect(fake.calls.find((c) => c.method === "gameAddFile")?.args[1]).toMatch(/\.apemerald$/);
  });

  it("asks for a password only when the game has one", async () => {
    const fake = start("invitePassword", "invited");
    await paste("localhost:38281");
    await fireEvent.input(await screen.findByLabelText("Your name in the game"), { target: { value: "Bridge" } });
    await fireEvent.click(await button("Join"));
    await fireEvent.input(await screen.findByLabelText("Password from your friend"), { target: { value: "turnip" } });
    await fireEvent.click(await button("Join"));
    await fireEvent.click(await button("Allow and continue"));
    await waitFor(() => expect(screen.getByRole("button", { name: "Open the tracker" }).hasAttribute("disabled")).toBe(false));
    expect(fake.calls.filter((c) => c.method === "gameSetPassword")).toHaveLength(1);
  });

  it("makes the file for the friend who is setting up, and shows where it is", async () => {
    const fake = start("", "invited");
    await fireEvent.click(await button("Pick my game"));
    await fireEvent.click(await screen.findByRole("radio", { name: /Stardew Valley/ }));
    await fireEvent.click(await button("Next"));
    await fireEvent.input(await screen.findByLabelText("Your name in the game"), { target: { value: "Ash" } });
    await fireEvent.click(await button("Make the file"));
    expect(await screen.findByRole("heading", { name: "Send this file to your friend" })).toBeTruthy();
    expect(screen.getByText("In /home/player/Documents")).toBeTruthy();
    await fireEvent.click(await button("Show in folder"));
    // Text pasted in a chat is no use to the friend's side, which adds players from files.
    expect(screen.queryByRole("button", { name: /Copy/ })).toBeNull();
    expect(fake.calls.find((c) => c.method === "savePlayerFile")?.args.slice(0, 2)).toEqual(["Stardew Valley", "Ash"]);
    expect(fake.calls.some((c) => c.method === "gameNew")).toBe(false);
  });

  it("shows a joined game as With friends, and Continue says when it is gone", async () => {
    start("inviteGone");
    expect(await screen.findByText(/· With friends/)).toBeTruthy();
    await fireEvent.click((await screen.findAllByRole("button", { name: "Continue Merry Orchard" }))[0]);
    expect(await screen.findByText("This game is gone from archipelago.gg.")).toBeTruthy();
    expect((await screen.findAllByRole("button", { name: "Forget this game" })).length).toBeGreaterThan(0);
  });
});

// friends: Play with friends, from the game's drawer to the Invite list and the start.
describe("Play with friends", () => {
  const setUpFriends = async () => {
    await fireEvent.click(await button(/^Stardew Valley/));
    await fireEvent.click(await button("Play with friends"));
    await fireEvent.input(await screen.findByLabelText("Your name in the game"), { target: { value: "Ash" } });
    await fireEvent.click(await button("Next"));
    await screen.findByRole("heading", { name: "Invite your friends" });
  };
  it("the run's optional name goes with the new game", async () => {
    const fake = start();
    await fireEvent.click(await button(/^Stardew Valley/));
    await fireEvent.click(await button("Play with friends"));
    await fireEvent.input(await screen.findByLabelText("Your name in the game"), { target: { value: "Ash" } });
    await fireEvent.input(screen.getByLabelText("Name this run (optional)"), { target: { value: "Our run" } });
    expect(screen.getByText("pallago picks a name if you leave this empty.")).toBeTruthy();
    await fireEvent.click(await button("Next"));
    await screen.findByRole("heading", { name: "Invite your friends" });
    expect(fake.calls.find((c) => c.method === "friendsNew")?.args[4]).toBe("Our run");
  });
  const addFriends = async () => fireEvent.click(await button("Add a friend's file…"));

  it("the header's I was invited opens the link step", async () => {
    start();
    await fireEvent.click(await button(/I was invited/));
    expect(await screen.findByLabelText("Link from your friend")).toBeTruthy();
  });

  it("setting up makes the game with friendsNew, then Invite lists the player", async () => {
    const fake = start();
    await setUpFriends();
    expect(fake.calls.find((c) => c.method === "friendsNew")?.args).toEqual(["Stardew Valley", "stardew-valley", "Ash", {}, ""]);
    const who = screen.getByRole("region", { name: "Who's in" });
    expect(within(who).getByText("Ash")).toBeTruthy();
    expect(within(who).getByText("You")).toBeTruthy();
  });

  it("a refused file shows its reason and adds no one", async () => {
    start("friendUnknown");
    await setUpFriends();
    await addFriends();
    expect((await screen.findByRole("alert")).textContent).toContain("Kirby's Dream Land");
    expect(screen.queryByRole("button", { name: /^Remove/ })).toBeNull();
  });

  it("remove takes a friend out", async () => {
    const fake = start("friendsCollecting", "inviting");
    await addFriends();
    await fireEvent.click(await button("Remove Bridge"));
    expect(fake.calls.find((c) => c.method === "friendsRemove")?.args).toEqual(["g1", "Bridge"]);
    await waitFor(() => expect(screen.queryByRole("button", { name: "Remove Bridge" })).toBeNull());
  });

  it("Start is disabled until a friend is in, and starts on the chosen place", async () => {
    const fake = start();
    await setUpFriends();
    expect((await button("Start the game")).hasAttribute("disabled")).toBe(true);
    await addFriends();
    await waitFor(() => expect(screen.getByRole("button", { name: "Start the game" }).hasAttribute("disabled")).toBe(false));
    await fireEvent.click(await screen.findByRole("radio", { name: /On this computer/ }));
    await fireEvent.click(await button("Start the game"));
    expect(fake.calls.find((c) => c.method === "friendsStart")?.args).toEqual([expect.any(String), false]);
  });

  // rom-warning:
  it("warns on the row of a friend whose game needs a ROM this computer lacks, until a ROM folder is added", async () => {
    const fake = start("friendsNeedsRom", "inviting");
    const warning = /To shuffle Mara's A Link to the Past, pallago needs its ROM on this computer\./;
    expect(await screen.findByText(warning)).toBeTruthy();
    expect(screen.queryByText(/To shuffle Sam's/)).toBeNull();
    expect((await button("Start the game")).hasAttribute("disabled")).toBe(false);
    await fireEvent.click(await button("Add a ROM folder…"));
    await waitFor(() => expect(fake.calls.some((c) => c.method === "libraryAddFolder")).toBe(true));
    await waitFor(() => expect(screen.queryByText(warning)).toBeNull());
  });

  it("offers no ROM folder for a game the Library has no ROM for, but still warns", async () => {
    start("friendsNeedsRomUnlisted", "inviting");
    expect(await screen.findByText(/To shuffle Mara's A Link to the Past, pallago needs its ROM on this computer\./)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Add a ROM folder…" })).toBeNull();
  });

  it("shows no ROM warning when every friend's game can be shuffled", async () => {
    start("friendsCollecting", "inviting");
    await screen.findByText("Mara");
    expect(screen.queryByText(/needs its ROM/)).toBeNull();
    expect(screen.queryByRole("button", { name: "Add a ROM folder…" })).toBeNull();
  });

  it("the archipelago.gg line about sending the game is shown only for archipelago.gg", async () => {
    start("friendsCollecting", "inviting");
    const line = /Start sends your shuffled game to archipelago\.gg/;
    expect(await screen.findByText(line)).toBeTruthy();
    await fireEvent.click(await screen.findByRole("radio", { name: /On this computer/ }));
    expect(screen.queryByText(line)).toBeNull();
    await fireEvent.click(await screen.findByRole("radio", { name: /On archipelago\.gg/ }));
    expect(await screen.findByText(line)).toBeTruthy();
  });

  it("Continue on a game still collecting opens Invite", async () => {
    start("friendsCollecting");
    await fireEvent.click(await button("Continue Friday Crew"));
    expect(await screen.findByRole("heading", { name: "Invite your friends" })).toBeTruthy();
  });
});

// runfix-progress: the Starting screen draws the set-up step's stage and bar, for its own recipe only.
describe("Starting set-up progress", () => {
  const stepView = (setUp: StepState["kind"]): StartView => ({
    gameId: "g1", game: "Stardew Valley", running: true, done: false, ask: null, details: null, inGame: null,
    invite: null, friendFiles: [], ready: false, setup: null, site: null,
    steps: [{ step: "setUp", title: "Setting up Stardew Valley", detail: "", state: { kind: setUp } as StepState, fix: null }],
  });
  function mount() {
    const handlers: ((e: PallagoEvent) => void)[] = [];
    let release = () => {};
    const games = new Promise<SavedGame[]>((r) => {
      release = () => r([{ id: "g1", game: "Stardew Valley", start: { kind: "recipe", id: "stardew-valley" } } as SavedGame]);
    });
    const backend = {
      onEvent: (h: (e: PallagoEvent) => void) => { handlers.push(h); return () => {}; },
      games: () => games,
      gameStartView: async () => null,
    } as unknown as Backend;
    render(Starting, { backend, shell: {} as Shell, id: "g1", fromSolo: true, onDone: () => {}, onTracker: () => {} });
    const emit = (e: PallagoEvent) => handlers.forEach((h) => h(e));
    const progress = (id: string, stage: string, done: number, total: number) =>
      emit({ kind: "recipeProgress", value: { id, progress: { stage, done, total } } });
    return { emit, progress, release };
  }

  it("shows its own recipe's stage and bar while setting up, and clears them after", async () => {
    const { emit, progress, release } = mount();
    emit({ kind: "start", value: stepView("running") });
    // Sent before the screen knows which recipe it is setting up: still shown once it does.
    progress("stardew-valley", "Running the installer", 0, 0);
    release();
    expect(await screen.findByRole("progressbar", { name: "Running the installer" })).toBeTruthy();
    // The step's own mark already turns: the stage line adds no second spinner.
    expect(screen.getByText("Setting up Stardew Valley").closest("li")!.querySelectorAll(".spinner")).toHaveLength(1);
    progress("stardew-valley", "Copying files", 4, 10);
    expect(await screen.findByRole("progressbar", { name: "Copying files" })).toBeTruthy();
    expect(screen.getByText("· 40%")).toBeTruthy();
    // runfix-progress: the measured bar's gradient moves, so a stage stuck at one percent doesn't look frozen.
    expect(document.querySelector('[role="progressbar"] .fill.flow')).toBeTruthy();
    emit({ kind: "start", value: stepView("done") });
    await waitFor(() => expect(screen.queryByRole("progressbar")).toBeNull());
    expect(screen.queryByText("Copying files")).toBeNull();
  });

  it("hides the stage during a question and never shows one sent while not setting up", async () => {
    const { emit, progress, release } = mount();
    release();
    emit({ kind: "start", value: stepView("running") });
    progress("stardew-valley", "Downloading SMAPI-4.5.2-installer.zip", 10, 10);
    expect(await screen.findByRole("progressbar")).toBeTruthy();
    const plan = { folder: "/games/Stardew Valley", add: [], replace: [], runs: [], notes: [] };
    emit({ kind: "start", value: { ...stepView("running"), ask: { kind: "allow", plan } } });
    await waitFor(() => expect(screen.queryByRole("progressbar")).toBeNull());
    progress("stardew-valley", "Downloading SMAPI-4.5.2-installer.zip", 10, 10);   // late, while the question is open
    emit({ kind: "start", value: stepView("running") });
    await new Promise((r) => setTimeout(r, 0));
    expect(screen.queryByRole("progressbar")).toBeNull();
  });

  it("ignores another recipe's stages", async () => {
    const { emit, progress, release } = mount();
    release();
    emit({ kind: "start", value: stepView("running") });
    progress("another-game", "Copying files", 4, 10);
    await screen.findByText("Setting up Stardew Valley");
    await new Promise((r) => setTimeout(r, 0));
    expect(screen.queryByRole("progressbar")).toBeNull();
    expect(screen.queryByText("Copying files")).toBeNull();
  });
});

// runfix-progress: the Recipe screen keeps the spinner beside an unmeasured stage.
describe("Recipe set-up stage", () => {
  it("shows a spinner beside an unmeasured stage", async () => {
    const fake = new Fake({ scenario: "", delayMs: 0, now: () => 0, hold: "install" });
    fakes.push(fake);
    render(App, { connection: { backend: fake.backend, shell: fake.shell, fake }, screen: "recipe" });
    await fireEvent.click(await button("Set up…"));
    await fireEvent.click(await screen.findByRole("button", { name: "Set up" }));
    expect(await screen.findByRole("progressbar", { name: "Running the installer" })).toBeTruthy();
    expect(screen.getByRole("status", { name: "Running the installer" })).toBeTruthy();
  });
});

// community-library: community games in the Library, beside the official ones.
describe("Library community games", () => {
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.open = false;
    this.dispatchEvent(new Event("close"));
  };
  const calls = (fake: Fake, method: string) => fake.calls.filter((c) => c.method === method).map((c) => c.args[0]);
  const section = (name: string) => screen.findByRole("button", { name: new RegExp("^" + name + "\\d") });
  const card = (name: string) => screen.findByRole("button", { name: new RegExp("^" + name) });

  it("has four sidebar entries with counts and opens on All games", async () => {
    start("libraryCommunity", "home");
    await card("A Hat in Time");
    const rail = within(screen.getByRole("navigation", { name: "Games" })).getAllByRole("button");
    expect(rail.map((b) => b.textContent?.replace(/\d+$/, ""))).toEqual(["Installed", "All games", "Official games", "Community games"]);
    expect(rail[1].getAttribute("aria-pressed")).toBe("true");
    // 27 official games; 7 listed, less two 18+ ones and the two installed; the 2 installed ones once each, not twice.
    // smz3: Installed counts SMZ3 too, ready with both of its ROMs.
    expect(rail.map((b) => Number(b.textContent?.match(/\d+$/)?.[0]))).toEqual([6, 32, 27, 5]);
    expect(screen.getAllByRole("button", { name: /^Celeste 64/ })).toHaveLength(1);
  });

  it("installs a community game from its card only after the confirmation", async () => {
    const fake = start("libraryCommunity", "home");
    await fireEvent.click(await section("Community games"));
    await fireEvent.click(await card("SBURBelago"));
    const drawer = await screen.findByRole("dialog", { name: "SBURBelago" });
    expect(within(drawer).getByText(/Other players wrote this game's code/)).toBeTruthy();
    expect(within(drawer).getByText(/By SephDB/)).toBeTruthy();
    await fireEvent.click(within(drawer).getByRole("button", { name: "Install" }));
    expect(await screen.findByRole("heading", { name: "Install SBURBelago 2.1.0?" })).toBeTruthy();
    expect(calls(fake, "communityInstall")).toEqual([]);
    const confirm = screen.getByRole("heading", { name: "Install SBURBelago 2.1.0?" }).closest("dialog")!;
    await fireEvent.click(within(confirm).getByRole("button", { name: "Install" }));
    await waitFor(() => expect(calls(fake, "communityInstall")).toEqual(["sburbelago"]));
    expect(await within(drawer).findByRole("button", { name: "Remove" })).toBeTruthy();
    expect(within(drawer).getByRole("button", { name: "I was invited" })).toBeTruthy();
  });

  it("shows a failed install in place", async () => {
    start("libraryCommunity", "home");
    await fireEvent.click(await card("Time Rifters"));
    const drawer = await screen.findByRole("dialog", { name: "Time Rifters" });
    await fireEvent.click(within(drawer).getByRole("button", { name: "Install" }));
    const confirm = (await screen.findByRole("heading", { name: /^Install Time Rifters/ })).closest("dialog")!;
    await fireEvent.click(within(confirm).getByRole("button", { name: "Install" }));
    expect((await within(drawer).findByRole("alert")).textContent).toBe("The download of Time Rifters failed. Try again later.");
  });

  // changed-world:
  it("shows the changed-file notice in the game's detail, and installs the changed file anyway after a warning", async () => {
    const fake = start("libraryCommunityChanged", "home");
    await fireEvent.click(await card("SBURBelago"));
    const drawer = await screen.findByRole("dialog", { name: "SBURBelago" });
    await fireEvent.click(within(drawer).getByRole("button", { name: "Install" }));
    const confirm = (await screen.findByRole("heading", { name: "Install SBURBelago 2.1.0?" })).closest("dialog")!;
    await fireEvent.click(within(confirm).getByRole("button", { name: "Install" }));
    expect(await within(drawer).findByText("SBURBelago 2.1.0 was changed after it was listed, so pallago installed 2.0.3 instead.")).toBeTruthy();
    expect(within(drawer).queryByRole("button", { name: "Update to 2.1.0" })).toBeNull();
    await fireEvent.click(within(drawer).getByRole("button", { name: "Install the changed file anyway…" }));
    const warning = (await screen.findByRole("heading", { name: "Install SBURBelago 2.1.0 anyway?" })).closest("dialog")!;
    await fireEvent.click(within(warning).getByRole("button", { name: "Install anyway" }));
    await waitFor(() => expect(calls(fake, "communityInstallChanged")).toEqual(["sburbelago"]));
    expect(await within(drawer).findByText("Not checked against the community list: installed anyway after its file was changed.")).toBeTruthy();
  });

  it("offers Update and Remove for an installed game", async () => {
    const fake = start("libraryCommunity", "home");
    await fireEvent.click(await section("Installed"));
    await fireEvent.click(await card("Celeste 64"));
    const drawer = await screen.findByRole("dialog", { name: "Celeste 64" });
    expect(within(drawer).getByText("pallago can't set this game up yet. You can still join a room for it and track it here.")).toBeTruthy();
    await fireEvent.click(within(drawer).getByRole("button", { name: "Update to 1.3.1" }));
    expect(await screen.findByText("Replaces version 1.2.0.")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await fireEvent.click(within(drawer).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(calls(fake, "communityRemove")).toHaveLength(1));
    expect(calls(fake, "communityInstall")).toEqual([]);
  });

  it("says when the community list can't be had, and retries", async () => {
    const fake = start("libraryCommunityOffline", "home");
    await fireEvent.click(await section("Community games"));
    expect((await screen.findByRole("alert")).textContent).toContain("Couldn't download the community list");
    await fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(fake.calls.some((c) => c.method === "communityRetry")).toBe(true);
  });

  it("filters by console from the menu, community games under Other games", async () => {
    start("libraryCommunity", "home");
    await card("A Hat in Time");
    await fireEvent.click(screen.getByRole("button", { name: /All consoles/ }));
    await fireEvent.click(screen.getByRole("menuitemradio", { name: /Game Boy Advance/ }));
    const headings = () => [...document.querySelectorAll("section h2")].map((h) => h.textContent);
    expect(headings()).toEqual(["Game Boy Advance · 5"]);
    await fireEvent.click(screen.getByRole("button", { name: /Game Boy Advance/ }));
    await fireEvent.click(screen.getByRole("menuitemradio", { name: /Other games/ }));
    expect(screen.getByRole("button", { name: /^A Hat in Time/ })).toBeTruthy();
  });
});

// finished-rom: a ROM game the player makes on a website, from the drawer to the settings files and the checklist.
describe("Finished ROM games", () => {
  it("never says Ready, since the player still makes the ROM on the website, and stays pickable", async () => {
    start("libraryFinishedRom");
    const card = await button(/^Final Fantasy(?! Mystic)/);
    expect(within(card).getByText("Needs ROM")).toBeTruthy();
    expect(within(card).queryByText("Ready")).toBeNull();
    cleanup();
    const solo = new Fake({ scenario: "libraryFinishedRom", delayMs: 0, now: () => 0 });
    fakes.push(solo);
    render(PlayAlone, { backend: solo.backend, shell: solo.shell, onDone: () => {}, onStarted: () => {}, onLibrary: () => {} });
    expect(await screen.findByText("Its ROM comes from finalfantasyrandomizer.com · plays in RetroArch")).toBeTruthy();
    expect(screen.queryByText(/Final Fantasy.*Needs its ROM/)).toBeNull();
  });

  it("making a file for a friend: a settings-first game points to the website's file and offers no save", async () => {
    const fake = new Fake({ scenario: "libraryFinishedRom", delayMs: 0, now: () => 0 });
    fakes.push(fake);
    render(PlayAlone, { backend: fake.backend, shell: fake.shell, forFriend: true, onDone: () => {}, onStarted: () => {}, onLibrary: () => {} });
    await fireEvent.click(await screen.findByText("Final Fantasy", { exact: true }));
    await fireEvent.click(await button("Next"));
    expect(await screen.findByText("Send your friend the settings file (.yaml) the website gave you, then wait for their link.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Open finalfantasyrandomizer.com" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Make the file" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Choose the two files…" })).toBeNull();
    expect(fake.calls.some((c) => c.method === "savePlayerFile")).toBe(false);
  });

  it("shows the website in the drawer and opens it only on the button", async () => {
    const fake = start("libraryFinishedRom");
    await fireEvent.click(await button(/^Final Fantasy(?! Mystic)/));
    expect(fake.opened).toEqual([]);
    await fireEvent.click(await button("Open finalfantasyrandomizer.com"));
    expect(fake.opened).toEqual(["https://finalfantasyrandomizer.com/"]);
    expect(screen.getByRole("button", { name: "Play by myself" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Play with friends" })).toBeTruthy();
    expect(screen.queryByText("Other ways to play")).toBeNull();
  });

  it("takes the name from the settings file, and starts only once the two files are chosen", async () => {
    const fake = start("libraryFinishedRom");
    await fireEvent.click(await button(/^Final Fantasy(?! Mystic)/));
    await fireEvent.click(await button("Play by myself"));
    expect(((await button("Start playing")) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.queryByLabelText("Your name in the game")).toBeNull();
    await fireEvent.click(await button("Choose the two files…"));
    expect(await screen.findByText("Name: Ash")).toBeTruthy();
    expect(screen.getByText("Game: Ash.nes")).toBeTruthy();
    expect(screen.getByText("Settings: Ash.yaml")).toBeTruthy();
    expect(((await button("Start playing")) as HTMLButtonElement).disabled).toBe(false);
    await fireEvent.click(await button("Start playing"));
    await waitFor(() => expect(fake.calls.some((c) => c.method === "gameNewFromSite")).toBe(true));
    expect(fake.calls.find((c) => c.method === "gameNewFromSite")?.args).toEqual([
      "Final Fantasy", "/home/player/Downloads/Ash.nes", "/home/player/Downloads/Ash.yaml", false, "",
    ]);
  });

  it("keeps Start off, with the reason, when the website's files are the wrong pair", async () => {
    start("libraryFinishedRomWrong");
    await fireEvent.click(await button(/^Final Fantasy(?! Mystic)/));
    await fireEvent.click(await button("Play by myself"));
    await fireEvent.click(await button("Choose the two files…"));
    expect((await screen.findByRole("alert")).textContent).toContain("That settings file is for another game.");
    expect(((await button("Start playing")) as HTMLButtonElement).disabled).toBe(true);
  });

  it("opens the website from the checklist, at the game file's own address", async () => {
    const fake = new Fake({ scenario: "", delayMs: 0, now: () => 0 });
    fakes.push(fake);
    const saved = await fake.backend.gameNew("Final Fantasy Mystic Quest", null, "Ash", {}, "");
    render(Starting, { backend: fake.backend, shell: fake.shell, id: saved.id, fromSolo: true, onDone: () => {}, onTracker: () => {} });
    await fireEvent.click(await button("Open ap.ffmqrando.net"));
    expect(fake.opened).toEqual(["https://ap.ffmqrando.net/Archipelago"]);
    expect(await button("Show the game's file")).toBeTruthy();
  });
});
