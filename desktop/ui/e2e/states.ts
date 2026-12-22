// Every screen and state, reached the way a player would, so screenshots and axe checks share one list.
import { expect, type Page } from "@playwright/test";

export interface State {
  name: string;
  /** URL query, without appearance. */
  query: string;
  /** Steps after the page loads; ends when the state is on screen. */
  reach?: (page: Page) => Promise<void>;
}

const pickJoin = async (page: Page, link: string) => {
  await page.getByLabel("Room link").fill(link);
  await page.getByRole("button", { name: "Continue" }).click();
};

const emerald = async (page: Page) => {
  await page.getByRole("button", { name: "Pokemon Emerald" }).click();
  await expect(page.getByText("Randomize Badges")).toBeVisible();
};

// runs: a run's details drawer, opened from its row.
const openDetails = async (page: Page, title: string) => {
  await page.getByRole("button", { name: `Details for ${title}` }).click();
  await expect(page.getByRole("dialog", { name: title })).toBeVisible();
};

// runs-sort: the Runs page's Sort menu and search box.
const sortRuns = async (page: Page, order: string) => { await page.getByRole("combobox", { name: "Sort" }).selectOption({ label: order }); };
const searchRuns = async (page: Page, text: string) => { await page.getByRole("searchbox", { name: "Search runs" }).fill(text); };

// flows: on the first screen, a game's drawer has Play by myself, which opens its settings with the game picked;
// then its name (typed here: a new game has no name to start from).
export const soloStart = async (page: Page, game = "Stardew Valley") => {
  await page.locator(".game-card", { has: page.getByText(game, { exact: true }) }).first().click();
  await page.getByRole("button", { name: "Play by myself" }).click();
  await page.getByLabel("Your name in the game").fill("Ash");
  await page.getByRole("button", { name: "Start playing" }).click();
};

// invited: "I was invited" pastes a link and continues to "Which one are you?".
export const invitePaste = async (page: Page, link = "https://archipelago.gg/room/aBcD123") => {
  await page.getByLabel("Link from your friend").fill(link);
  await page.getByRole("button", { name: "Continue" }).click();
};

// community-library: the sidebar's sections, and the console menu in the toolbar.
const section = (page: Page, name: string) => page.getByRole("navigation", { name: "Games" }).getByRole("button", { name: new RegExp("^" + name) }).click();
const pickConsole = async (page: Page, name: RegExp) => {
  await page.getByRole("button", { name: /All consoles/ }).click();
  await page.getByRole("menuitemradio", { name }).click();
};

// changed-world: installs SBURBelago in the *Changed scenarios, where its newest file was changed after it was listed.
async function installChanged(p: Page) {
  await p.getByRole("button", { name: "Install SBURBelago" }).click();
  await p.getByRole("dialog").getByRole("button", { name: "Install" }).click();
  await p.getByRole("button", { name: "Install the changed file anyway…" }).scrollIntoViewIfNeeded();
  await expect(p.getByText(/so pallago installed 2.0.3 instead/)).toBeVisible();
}
async function installChangedInLibrary(p: Page) {
  await p.getByRole("button", { name: /^SBURBelago/ }).click();
  await p.getByRole("dialog", { name: "SBURBelago" }).getByRole("button", { name: "Install" }).click();
  await p.getByRole("heading", { name: "Install SBURBelago 2.1.0?" }).locator("..").getByRole("button", { name: "Install" }).click();
  await p.getByRole("button", { name: "Install the changed file anyway…" }).scrollIntoViewIfNeeded();
  await expect(p.getByText(/so pallago installed 2.0.3 instead/)).toBeVisible();
}
async function askAnyway(p: Page) {
  await p.getByRole("button", { name: "Install the changed file anyway…" }).click();
  await expect(p.getByRole("heading", { name: "Install SBURBelago 2.1.0 anyway?" })).toBeVisible();
}

const addFiles = async (page: Page) => {
  await page.getByRole("button", { name: "Choose files…" }).click();
  await expect(page.getByText("Mara", { exact: true })).toBeVisible();
};

// friends: Play with friends, from a game's drawer: the name, then Next, which makes the game and goes to Invite.
export const friendsSetUp = async (page: Page, game = "Stardew Valley") => {
  await page.locator(".game-card", { hasText: game }).first().click();
  await page.getByRole("button", { name: "Play with friends" }).click();
  await page.getByLabel("Your name in the game").fill("Ash");
  await page.getByRole("button", { name: "Next" }).click();
  await expect(page.getByRole("heading", { name: "Invite your friends" })).toBeVisible();
};

export const states: State[] = [
  { name: "home", query: "screen=home" },

  { name: "join-link", query: "screen=join",
    reach: (p) => p.getByLabel("Room link").fill("https://archipelago.gg/room/aBcD123") },
  { name: "join-looking", query: "screen=join&hold=lookUp",
    reach: (p) => pickJoin(p, "https://archipelago.gg/room/aBcD123") },
  { name: "join-bad-link", query: "screen=join",
    reach: async (p) => { await pickJoin(p, "my friend's game"); await expect(p.getByRole("alert")).toBeVisible(); } },
  { name: "join-not-found", query: "screen=join",
    reach: async (p) => { await pickJoin(p, "https://archipelago.gg/room/missing"); await expect(p.getByRole("alert")).toBeVisible(); } },
  { name: "join-pick", query: "screen=join",
    reach: async (p) => { await pickJoin(p, "https://archipelago.gg/room/aBcD123"); await p.getByRole("radio", { name: /Bridge/ }).check(); } },
  { name: "join-address", query: "screen=join",
    reach: async (p) => { await pickJoin(p, "localhost:38281"); await p.getByLabel("Your player name").fill("Bridge"); } },
  { name: "join-connecting", query: "screen=join&hold=join",
    reach: async (p) => {
      await pickJoin(p, "localhost:38281");
      await p.getByLabel("Your player name").fill("Bridge");
      await p.getByRole("button", { name: "Join" }).click();
      await expect(p.getByRole("button", { name: "Cancel" })).toBeVisible();
    } },
  { name: "join-wrong-name", query: "screen=join",
    reach: async (p) => {
      await pickJoin(p, "localhost:38281");
      await p.getByLabel("Your player name").fill("Brigde");
      await p.getByRole("button", { name: "Join" }).click();
      await expect(p.getByRole("alert")).toBeVisible();
    } },
  { name: "join-wrong-password", query: "screen=join&scenario=password",
    reach: async (p) => {
      await pickJoin(p, "https://archipelago.gg/room/aBcD123");
      await p.getByRole("radio", { name: /Bridge/ }).check();
      await p.getByRole("button", { name: "Join" }).click();
      await expect(p.getByRole("alert")).toBeVisible();
    } },

  { name: "tracker", query: "screen=tracker" },
  { name: "tracker-all", query: "screen=tracker",
    reach: async (p) => {
      await p.getByText("All", { exact: true }).click();
      await p.getByRole("button", { name: /^Route 102/ }).click();
      await expect(p.getByText("Item 18")).toBeVisible();
    } },
  { name: "tracker-done", query: "screen=tracker",
    reach: async (p) => { await p.getByText("Done", { exact: true }).click(); await expect(p.getByRole("button", { name: /^Littleroot Town/ })).toBeVisible(); } },
  { name: "tracker-working", query: "screen=tracker&scenario=working" },
  { name: "tracker-off", query: "screen=tracker&scenario=off" },
  { name: "tracker-finished", query: "screen=tracker&scenario=finished" },
  { name: "tracker-reconnecting", query: "screen=tracker&scenario=reconnecting" },
  { name: "tracker-quiet", query: "screen=tracker&scenario=quiet" },

  { name: "player-file", query: "screen=playerFile", reach: (p) => expect(p.getByText("A Hat in Time")).toBeVisible() },
  { name: "player-file-loading", query: "screen=playerFile&hold=catalog" },
  { name: "player-file-catalog-error", query: "screen=playerFile&scenario=catalogError",
    reach: (p) => expect(p.getByRole("alert")).toBeVisible() },
  { name: "player-file-emerald", query: "screen=playerFile",
    reach: async (p) => { await emerald(p); await p.getByLabel("Player name").fill("Bridge"); } },
  { name: "player-file-more", query: "screen=playerFile",
    reach: async (p) => {
      await emerald(p);
      await p.getByLabel("Player name").fill("Bridge");
      await p.getByText(/More options/).click();
      await p.getByText("ITEM & LOCATION OPTIONS").scrollIntoViewIfNeeded();
    } },
  { name: "player-file-name-problem", query: "screen=playerFile",
    reach: async (p) => { await emerald(p); await p.getByLabel("Player name").fill("Archipelago"); await expect(p.getByText(/is reserved/)).toBeVisible(); } },
  { name: "player-file-saved", query: "screen=playerFile",
    reach: async (p) => {
      await emerald(p);
      await p.getByLabel("Player name").fill("Bridge");
      await p.getByRole("button", { name: "Save" }).click();
      await expect(p.getByText(/Saved to/)).toBeVisible();
    } },
  { name: "player-file-copied", query: "screen=playerFile",
    reach: async (p) => {
      await emerald(p);
      await p.getByLabel("Player name").fill("Bridge");
      await p.getByRole("button", { name: "Copy" }).click();
      await expect(p.getByText("Copied. Paste it to your host.")).toBeVisible();
    } },
  { name: "player-file-save-error", query: "screen=playerFile&scenario=saveError",
    reach: async (p) => {
      await emerald(p);
      await p.getByLabel("Player name").fill("Bridge");
      await p.getByRole("button", { name: "Save" }).click();
      await expect(p.getByText(/don't fit/)).toBeVisible();
    } },

  { name: "host", query: "screen=host" },
  { name: "host-reading", query: "screen=host&hold=reading",
    reach: (p) => p.getByRole("button", { name: "Choose files…" }).click() },
  { name: "host-collect", query: "screen=host", reach: addFiles },
  { name: "host-problem", query: "screen=host&scenario=broken",
    reach: async (p) => { await p.getByRole("button", { name: "Choose files…" }).click(); await expect(p.getByText(/broken.yaml/)).toBeVisible(); } },
  { name: "host-this-computer-windows", query: "screen=host&os=windows",
    reach: async (p) => { await addFiles(p); await p.getByRole("radio", { name: /On this computer/ }).check(); await p.getByLabel("Password for friends, optional").fill("hunter2"); } },
  { name: "host-this-computer-linux", query: "screen=host&os=linux",
    reach: async (p) => { await addFiles(p); await p.getByRole("radio", { name: /On this computer/ }).check(); } },
  { name: "host-creating", query: "screen=host&hold=uploading",
    reach: async (p) => { await addFiles(p); await p.getByRole("button", { name: "Create game" }).click(); await expect(p.getByText("Uploading to archipelago.gg…")).toBeVisible(); } },
  { name: "host-ready", query: "screen=host",
    reach: async (p) => { await addFiles(p); await p.getByRole("button", { name: "Create game" }).click(); await expect(p.getByText("Your game is ready")).toBeVisible(); } },
  { name: "host-ready-this-computer", query: "screen=host",
    reach: async (p) => {
      await addFiles(p);
      await p.getByRole("radio", { name: /On this computer/ }).check();
      await p.getByLabel("Password for friends, optional").fill("hunter2");
      await p.getByRole("button", { name: "Create game" }).click();
      await expect(p.getByText("Your game is ready")).toBeVisible();
    } },
  { name: "host-failed", query: "screen=host&scenario=hostFails",
    reach: async (p) => { await addFiles(p); await p.getByRole("button", { name: "Create game" }).click(); await expect(p.getByText("Needs a fix")).toBeVisible(); } },

  { name: "play-checklist", query: "screen=play", reach: (p) => expect(p.getByText("Your Pokemon Emerald ROM")).toBeVisible() },
  { name: "play-checklist-ready", query: "screen=play&scenario=ready",
    reach: (p) => expect(p.getByRole("button", { name: "Play" })).toBeEnabled() },
  { name: "play-room-address", query: "screen=play&scenario=noServer",
    reach: (p) => expect(p.getByLabel("Room address")).toBeVisible() },
  { name: "play-unsupported", query: "screen=play&scenario=unsupported",
    reach: (p) => expect(p.getByText(/can't start/)).toBeVisible() },
  { name: "play-open-error", query: "screen=play&scenario=openError",
    reach: (p) => expect(p.getByText("Can't open this file")).toBeVisible() },
  { name: "play-wrong-rom", query: "screen=play&scenario=wrongRom",
    reach: async (p) => { await p.getByRole("button", { name: "Choose file…" }).click(); await expect(p.getByText(/isn't the Pokemon Emerald ROM/)).toBeVisible(); } },
  { name: "play-core-error", query: "screen=play&scenario=coreError",
    reach: async (p) => { await p.getByRole("button", { name: "Install" }).click(); await expect(p.getByText(/Couldn't install/)).toBeVisible(); } },
  { name: "play-core-failed", query: "screen=play&scenario=coreError",
    reach: async (p) => { await p.getByRole("button", { name: "Install" }).click(); await expect(p.getByRole("button", { name: "Open RetroArch" })).toBeVisible(); } },
  { name: "play-launch", query: "screen=play&scenario=launch&hold=link",
    reach: async (p) => { await p.getByRole("button", { name: "Play" }).click(); await expect(p.getByText("Pokemon Emerald is running")).toBeVisible(); } },
  { name: "play-launch-failed", query: "screen=play&scenario=launchFails",
    reach: async (p) => { await p.getByRole("button", { name: "Play" }).click(); await expect(p.getByRole("button", { name: "Try again" })).toBeVisible(); } },

  // options:
  { name: "player-file-set", query: "screen=playerFile",
    reach: async (p) => {
      await emerald(p);
      await p.getByLabel("Player name").fill("Bridge");
      await p.getByText(/More options/).click();
      await p.getByRole("button", { name: /^Remove Roadblocks:/ }).click();
      await p.getByRole("checkbox", { name: "Lilycove City Wailmer" }).check();
      await p.getByRole("checkbox", { name: "Route 110 Aqua Grunts" }).check();
      await p.getByRole("checkbox", { name: "Route 119 Aqua Grunts" }).scrollIntoViewIfNeeded();
    } },
  { name: "player-file-dict", query: "screen=playerFile",
    reach: async (p) => {
      await emerald(p);
      await p.getByLabel("Player name").fill("Bridge");
      await p.getByText(/More options/).click();
      await p.getByRole("button", { name: /^Start Inventory:/ }).click();
      await p.getByLabel("Search Start Inventory").fill("potion");
      await p.getByLabel("Potion", { exact: true }).fill("3");
      await p.getByLabel("Potion", { exact: true }).blur();
      await expect(p.getByRole("button", { name: "Start Inventory: Potion ×3" })).toBeVisible();
      await p.getByLabel("Search Start Inventory").scrollIntoViewIfNeeded();
    } },

  // play:
  { name: "play-password", query: "screen=play&scenario=ready",
    reach: async (p) => { await p.getByLabel("Room password, if your room has one").fill("hunter2"); await expect(p.getByLabel("Room password, if your room has one")).toHaveValue("hunter2"); } },
  { name: "play-retroarch-closed", query: "screen=play&scenario=retroarchClosed",
    reach: async (p) => { await p.getByRole("button", { name: "Play" }).click(); await expect(p.getByRole("button", { name: "Play again" })).toBeVisible(); } },

  // chat:
  { name: "tracker-items", query: "screen=tracker",
    reach: async (p) => { await p.getByRole("button", { name: /^Items/ }).click(); await expect(p.getByText("PROGRESSION")).toBeVisible(); } },
  { name: "tracker-hints", query: "screen=tracker",
    reach: async (p) => { await p.getByRole("button", { name: /^Hints/ }).click(); await expect(p.getByText("FOR OTHERS")).toBeVisible(); } },
  { name: "tracker-chat", query: "screen=tracker",
    reach: async (p) => {
      await p.getByRole("button", { name: /^Chat/ }).click();
      await p.getByLabel("Message the room").fill("found it, thanks!");
      await p.getByRole("button", { name: "Send" }).click();
      await expect(p.getByText("Bridge: found it, thanks!")).toBeVisible();
    } },
  { name: "tracker-chat-quiet", query: "screen=tracker&scenario=quiet",
    reach: async (p) => { await p.getByRole("button", { name: /^Chat/ }).click(); await expect(p.getByText("Messages from the room")).toBeVisible(); } },

  // library:
  { name: "library-empty", query: "screen=home",
    reach: async (p) => { await expect(p.getByText(/Add the folders/)).toBeVisible(); await expect(p.getByLabel("Scanning")).toHaveCount(0); } },
  { name: "library-scanning", query: "screen=home&scenario=libraryMixed&hold=scan",
    reach: (p) => expect(p.getByText("412 of 1,904 files").first()).toBeVisible() },
  { name: "library-mixed", query: "screen=home&scenario=libraryMixed",
    reach: async (p) => { await expect(p.getByRole("button", { name: /^Pokemon Emerald/ })).toBeVisible(); await expect(p.getByRole("button", { name: /^Stardew Valley/ })).toBeVisible(); } },
  { name: "library-filtered", query: "screen=home&scenario=libraryMixed",
    reach: async (p) => {
      await pickConsole(p, /^Game Boy Advance/);
      await p.getByText("Ready to play", { exact: true }).click();
      await expect(p.getByRole("button", { name: /^Pokemon Emerald/ })).toBeVisible();
      await expect(p.getByRole("button", { name: /^Castlevania - Circle of the Moon/ })).toHaveCount(0);
    } },
  { name: "library-search-empty", query: "screen=home&scenario=libraryMixed",
    reach: async (p) => { await p.getByRole("searchbox", { name: "Search games" }).fill("zelda ocarina"); await expect(p.getByText(/No games match/)).toBeVisible(); } },
  { name: "library-detail-rom", query: "screen=home&scenario=libraryPlay",
    reach: async (p) => {
      await p.getByRole("button", { name: /^Pokemon Emerald/ }).click();
      await expect(p.getByRole("dialog", { name: "Pokemon Emerald" })).toBeVisible();
      await p.getByText("Other ways to play").click();
      await expect(p.getByRole("button", { name: "Play a patch file…" })).toBeVisible();
    } },
  { name: "library-detail-zip", query: "screen=home&scenario=libraryMixed",
    reach: async (p) => { await p.getByRole("button", { name: /^Super Metroid(?! &)/ }).click(); await expect(p.getByText(/in SNES\.zip · header removed/)).toBeVisible(); } },
  // game-info: SMZ3 shown by its full name with a description. smz3: both of its ROMs found, so it is ready.
  { name: "library-detail-smz3", query: "screen=home&scenario=libraryMixed",
    reach: async (p) => {
      await p.getByRole("button", { name: /^Super Metroid & A Link to the Past Crossover/ }).click();
      const dialog = p.getByRole("dialog", { name: "Super Metroid & A Link to the Past Crossover" });
      await expect(dialog.getByText(/doors leading between them/)).toBeVisible();
      await expect(dialog.getByRole("button", { name: "Play by myself" })).toBeVisible();
    } },
  // smz3: one of SMZ3's two ROMs found; the missing one is named.
  { name: "library-detail-smz3-one-part", query: "screen=home&scenario=libraryOnePart",
    reach: async (p) => {
      await p.getByRole("button", { name: /^Super Metroid & A Link to the Past Crossover/ }).click();
      const dialog = p.getByRole("dialog", { name: "Super Metroid & A Link to the Past Crossover" });
      await expect(dialog.getByText("Missing")).toBeVisible();
    } },
  { name: "library-detail-unsupported", query: "screen=home&scenario=libraryMixed",
    reach: async (p) => {
      await p.getByRole("button", { name: /^Hollow Knight/ }).click();
      const dialog = p.getByRole("dialog", { name: "Hollow Knight" });
      await expect(dialog.getByText(/pallago can't set this game up yet/)).toBeVisible();
      await expect(dialog.getByRole("button", { name: "Play by myself" })).toHaveCount(0);
      // libraryArt's source: Hollow Knight's cover comes from the IGDB list, so its credit says so.
      await expect(dialog.getByText("Cover: IGDB")).toBeVisible();
    } },
  // pc-installed: Hollow Knight is installed in Steam, so it shows as installed and counts under Installed.
  { name: "library-steam-installed", query: "screen=home&scenario=librarySteam",
    reach: async (p) => {
      await section(p, "Installed");
      await pickConsole(p, /^Other games/);
      await expect(p.getByRole("button", { name: /^Hollow Knight/ })).toBeVisible();
      await expect(p.getByRole("button", { name: /^Terraria/ })).toHaveCount(0);
    } },
  { name: "library-detail-steam", query: "screen=home&scenario=librarySteam",
    reach: async (p) => {
      await p.getByRole("button", { name: /^Hollow Knight/ }).click();
      await expect(p.getByRole("dialog", { name: "Hollow Knight" }).getByText("Installed on Steam")).toBeVisible();
    } },
  { name: "library-other-games", query: "screen=home&scenario=libraryMixed",
    reach: async (p) => {
      await pickConsole(p, /^Other games/);
      await expect(p.getByRole("button", { name: /^Hollow Knight/ })).toBeVisible();
      await expect(p.getByRole("button", { name: /^Pokemon Emerald/ })).toHaveCount(0);
      // igdb-covers: an official game with no box art gets its IGDB cover; one the list lacks keeps the placeholder.
      await expect(p.getByRole("button", { name: /^Hollow Knight/ }).locator("img")).toBeVisible();
      await expect(p.getByRole("button", { name: /^Terraria/ }).locator(".fallback")).toBeVisible();
    } },
  { name: "library-art-loading", query: "screen=home&scenario=libraryMixed&hold=art",
    reach: (p) => expect(p.getByRole("button", { name: /^Pokemon Emerald/ })).toBeVisible() },
  { name: "library-art-failed", query: "screen=home&scenario=libraryArtFail",
    reach: (p) => expect(p.getByRole("button", { name: /^Pokemon Emerald/ })).toBeVisible() },
  { name: "library-long", query: "screen=home&scenario=libraryLong",
    reach: async (p) => { await expect(p.locator(".game-card")).toHaveCount(411); await p.locator(".shelves").evaluate((el) => el.scrollTo(0, 3000)); } },
  // community-library: the sidebar's sections, the console menu, community games opened, and 1,200 of them.
  { name: "library-installed", query: "screen=home&scenario=libraryCommunity",
    reach: async (p) => { await section(p, "Installed"); await expect(p.getByRole("button", { name: /^Celeste 64/ })).toBeVisible(); } },
  { name: "library-official", query: "screen=home&scenario=libraryCommunity",
    reach: async (p) => { await section(p, "Official games"); await expect(p.getByRole("button", { name: /^Hollow Knight/ })).toBeVisible(); } },
  { name: "library-community", query: "screen=home&scenario=libraryCommunity",
    reach: async (p) => { await section(p, "Community games"); await expect(p.getByRole("button", { name: /^A Hat in Time/ })).toBeVisible();
      // igdb-covers: a community game the list covers shows its cover, and one it doesn't keeps the placeholder.
      await expect(p.getByRole("button", { name: /^A Hat in Time/ }).locator("img")).toBeVisible();
      await expect(p.getByRole("button", { name: /^SBURBelago/ }).getByText("Artwork not available")).toBeVisible(); } },
  { name: "library-community-tools", query: "screen=home&scenario=libraryCommunity",
    reach: async (p) => { await section(p, "Community games"); await p.getByLabel("Show tools and add-ons").click();
      // On the second row: a cover is looked up only once its tile is in view, and fonts decide whether it is.
      const tool = p.getByRole("button", { name: /^Universal Tracker/ });
      await tool.scrollIntoViewIfNeeded();
      await expect(tool.getByText("Artwork not available")).toBeVisible(); } },
  { name: "library-console-menu", query: "screen=home&scenario=libraryCommunity",
    reach: async (p) => {
      await expect(p.getByRole("button", { name: /^A Hat in Time/ })).toBeVisible();
      await p.getByRole("button", { name: /All consoles/ }).click();
      await expect(p.getByRole("menuitemradio", { name: /Other games/ })).toBeVisible();
    } },
  { name: "library-community-detail", query: "screen=home&scenario=libraryCommunity",
    reach: async (p) => {
      await p.getByRole("button", { name: /^SBURBelago/ }).click();
      await expect(p.getByRole("dialog", { name: "SBURBelago" }).getByRole("button", { name: "Install" })).toBeVisible();
    } },
  { name: "library-community-installed", query: "screen=home&scenario=libraryCommunity",
    reach: async (p) => {
      await p.getByRole("button", { name: /^Celeste 64/ }).click();
      await expect(p.getByRole("dialog", { name: "Celeste 64" }).getByRole("button", { name: "Update to 1.3.1" })).toBeVisible();
    } },
  { name: "library-community-failed", query: "screen=home&scenario=libraryCommunityOffline",
    reach: async (p) => { await section(p, "Community games"); await expect(p.getByRole("button", { name: "Try again" })).toBeVisible(); } },
  { name: "library-huge", query: "screen=home&scenario=libraryHuge",
    reach: async (p) => {
      await expect(p.locator(".game-card")).toHaveCount(1232, { timeout: 5000 });
      await p.locator(".shelves").evaluate((el) => el.scrollTo(0, 60_000));
      await p.getByRole("searchbox", { name: "Search games" }).fill("neon harbor");
      await expect(p.locator(".game-card")).toHaveCount(12, { timeout: 2000 });
    } },
  { name: "library-folders", query: "screen=home&scenario=libraryUnrecognised",
    reach: async (p) => { await p.getByRole("button", { name: /^ROM folders/ }).click(); await p.getByText("and 20 more").scrollIntoViewIfNeeded(); await expect(p.getByText("and 20 more")).toBeVisible(); } },

  // community:
  { name: "community-list", query: "screen=community&scenario=community",
    reach: (p) => expect(p.getByRole("button", { name: "Install SBURBelago" })).toBeVisible() },
  { name: "community-list-tools", query: "screen=community&scenario=community",
    reach: async (p) => { await p.getByLabel("Show tools and add-ons").click(); await p.getByText("Universal Tracker").scrollIntoViewIfNeeded(); await expect(p.getByText("Universal Tracker")).toBeVisible(); } },
  { name: "community-confirm", query: "screen=community&scenario=community",
    reach: async (p) => {
      await p.getByRole("button", { name: "Install SBURBelago" }).click();
      await expect(p.getByRole("heading", { name: "Install SBURBelago 2.1.0?" })).toBeVisible();
    } },
  { name: "community-update", query: "screen=community&scenario=communityUpdate",
    reach: (p) => expect(p.getByRole("button", { name: "Update to 1.3.1" })).toBeVisible() },
  { name: "community-error", query: "screen=community&scenario=communityError",
    reach: async (p) => {
      await expect(p.getByRole("button", { name: "Install SBURBelago" })).toBeVisible();
      await p.getByText("Archipelago's error").click();
      await expect(p.getByText(/Traceback/)).toBeVisible();
    } },
  { name: "community-offline", query: "screen=community&scenario=communityOffline",
    reach: (p) => expect(p.getByRole("alert")).toBeVisible() },
  // changed-world: SBURBelago 2.1.0's file was changed after it was listed: 2.0.3 installs instead, then the changed file anyway.
  { name: "community-changed", query: "screen=community&scenario=communityChanged",
    reach: async (p) => { await installChanged(p); } },
  { name: "community-changed-warning", query: "screen=community&scenario=communityChanged",
    reach: async (p) => { await installChanged(p); await askAnyway(p); } },
  { name: "community-unchecked", query: "screen=community&scenario=communityChanged",
    reach: async (p) => {
      await installChanged(p); await askAnyway(p);
      await p.getByRole("button", { name: "Install anyway" }).click();
      await expect(p.getByText(/not checked against the community list/)).toBeVisible();
    } },
  { name: "library-community-changed", query: "screen=home&scenario=libraryCommunityChanged",
    reach: async (p) => { await installChangedInLibrary(p); } },
  { name: "library-community-unchecked", query: "screen=home&scenario=libraryCommunityChanged",
    reach: async (p) => {
      await installChangedInLibrary(p); await askAnyway(p);
      await p.getByRole("button", { name: "Install anyway" }).click();
      await expect(p.getByText(/^Not checked against the community list/)).toBeVisible();
    } },

  // overlay:
  { name: "overlay-off", query: "screen=overlay",
    reach: (p) => expect(p.getByRole("switch", { name: "Show the overlay to OBS" })).not.toBeChecked() },
  { name: "overlay-on", query: "screen=overlay&scenario=overlayOn",
    reach: async (p) => {
      await expect(p.getByText(/^http:\/\/127\.0\.0\.1:38291\/overlay\/cards\?theme=[a-z]+$/)).toBeVisible();
      await expect(p.frameLocator('iframe[title="Item cards preview"]').getByText("Hookshot").first()).toBeVisible();
    } },
  { name: "overlay-port-in-use", query: "screen=overlay&scenario=overlayPortInUse",
    reach: (p) => expect(p.getByRole("alert")).toContainText("Port 38291 is already in use") },

  // flows:
  { name: "home-played", query: "screen=games&scenario=games",
    reach: async (p) => {
      await expect(p.getByRole("heading", { name: "Your games" })).toBeAttached();
      await expect(p.getByText("Pick a game to play.")).toHaveCount(0);
      await expect(p.locator(".game-card").first()).toBeVisible();
    } },
  { name: "home-drawer-ready", query: "screen=home&scenario=libraryPlay",
    reach: async (p) => { await p.getByRole("button", { name: /^Pokemon Emerald/ }).click(); await expect(p.getByRole("button", { name: "Play by myself" })).toBeVisible(); } },
  { name: "home-drawer-ready-more", query: "screen=home&scenario=libraryPlay",
    reach: async (p) => {
      await p.getByRole("button", { name: /^Pokemon Emerald/ }).click();
      await p.getByText("Other ways to play").click();
      await expect(p.getByRole("button", { name: "Play this patch" })).toBeVisible();
    } },
  { name: "home-drawer-pc", query: "screen=home",
    reach: async (p) => { await p.getByRole("button", { name: /^Stardew Valley/ }).click(); await expect(p.getByRole("button", { name: "Play by myself" })).toBeVisible(); } },
  { name: "home-drawer-needs-rom", query: "screen=home",
    reach: async (p) => { await p.getByRole("button", { name: /^Pokemon Emerald/ }).click(); await expect(p.getByRole("button", { name: "Add a ROM folder…" })).toBeVisible(); } },
  { name: "home-advanced", query: "screen=home",
    reach: async (p) => { await p.getByRole("button", { name: "Advanced" }).click(); await expect(p.getByRole("menu")).toBeVisible(); } },
  { name: "solo-settings", query: "screen=solo",
    reach: async (p) => { await expect(p.getByLabel("Your name in the game")).toBeVisible(); } },
  { name: "solo-settings-choose", query: "screen=solo",
    reach: async (p) => {
      await expect(p.getByLabel("Your name in the game")).toBeVisible();
      await p.locator("label.opt", { hasText: "Let me choose" }).click();
      await expect(p.locator(".choose .option").first()).toBeVisible();
    } },
  { name: "starting-shuffling", query: "screen=home&hold=shuffle",
    reach: async (p) => { await soloStart(p); await expect(p.getByRole("img", { name: "In progress" })).toBeVisible(); } },
  { name: "starting-allow", query: "screen=home",
    reach: async (p) => { await soloStart(p); await expect(p.getByRole("button", { name: "Allow and continue" })).toBeVisible(); } },
  { name: "starting-done", query: "screen=home",
    reach: async (p) => {
      await soloStart(p);
      await p.getByRole("button", { name: "Allow and continue" }).click();
      await p.getByRole("button", { name: "Launch game" }).click();
      await expect(p.getByRole("button", { name: "Open the tracker" })).toBeEnabled();
      await expect(p.getByText(/One step in the game:/)).toBeVisible();
    } },
  { name: "starting-details", query: "screen=home",
    reach: async (p) => {
      await soloStart(p);
      await p.getByRole("button", { name: "Allow and continue" }).click();
      await p.getByRole("button", { name: "Launch game" }).click();
      await expect(p.getByRole("button", { name: "Open the tracker" })).toBeEnabled();
      await p.getByText("Details (the Archipelago words for this)").click();
      await expect(p.getByText("Room address")).toBeVisible();
    } },
  // runfix-flow:
  { name: "starting-ready", query: "screen=home",
    reach: async (p) => {
      await soloStart(p);
      await p.getByRole("button", { name: "Allow and continue" }).click();
      await expect(p.getByRole("button", { name: "Launch game" })).toBeEnabled();
      await expect(p.getByText(/One step in the game:/)).toBeVisible();
    } },
  { name: "starting-launch-failed", query: "screen=home&scenario=startLaunchFails",
    reach: async (p) => {
      await soloStart(p);
      await p.getByRole("button", { name: "Allow and continue" }).click();
      await p.getByRole("button", { name: "Launch game" }).click();
      await expect(p.getByRole("button", { name: "Try again" })).toBeVisible();
    } },
  { name: "starting-remove-setup", query: "screen=home",
    reach: async (p) => {
      await soloStart(p);
      await p.getByRole("button", { name: "Allow and continue" }).click();
      await expect(p.getByRole("button", { name: "Launch game" })).toBeVisible();
      await p.getByText("Details (the Archipelago words for this)").click();
      await expect(p.getByRole("button", { name: "Remove setup…" })).toBeVisible();
      await p.getByRole("button", { name: "Remove setup…" }).scrollIntoViewIfNeeded();
    } },
  // runfix-progress: the set-up step's stage, unmeasured while the installer runs, then measured.
  { name: "starting-setup-installer", query: "screen=home&hold=setUpInstall",
    reach: async (p) => {
      await soloStart(p);
      await p.getByRole("button", { name: "Allow and continue" }).click();
      await expect(p.getByRole("progressbar", { name: "Running the installer" })).toBeVisible();
    } },
  { name: "starting-setup-copying", query: "screen=home&hold=setUpCopy",
    reach: async (p) => {
      await soloStart(p);
      await p.getByRole("button", { name: "Allow and continue" }).click();
      await expect(p.getByRole("progressbar", { name: "Copying files" })).toBeVisible();
    } },
  // rom-onboarding: a ROM game's set-up stages, and the question to download RetroArch first.
  { name: "starting-retroarch-ask", query: "screen=home&scenario=romNoRetroArch",
    reach: async (p) => {
      await soloStart(p, "Pokemon Emerald");
      await expect(p.getByRole("button", { name: "Download and continue" })).toBeVisible();
    } },
  { name: "starting-retroarch-download", query: "screen=home&scenario=romNoRetroArch&hold=raDownload",
    reach: async (p) => {
      await soloStart(p, "Pokemon Emerald");
      await p.getByRole("button", { name: "Download and continue" }).click();
      await expect(p.getByRole("progressbar", { name: "Downloading RetroArch 1.22.2" })).toBeVisible();
    } },
  { name: "starting-core-install", query: "screen=home&scenario=romNoRetroArch&hold=coreInstall",
    reach: async (p) => {
      await soloStart(p, "Pokemon Emerald");
      await p.getByRole("button", { name: "Download and continue" }).click();
      await expect(p.getByRole("progressbar", { name: "Installing mGBA" })).toBeVisible();
    } },
  // rom-onboarding: romPatch makes Pokemon Emerald ROM-ready, as the other ROM scenarios do.
  { name: "starting-rom-patch", query: "screen=home&scenario=romPatch&hold=romPatch",
    reach: async (p) => {
      await soloStart(p, "Pokemon Emerald");
      await expect(p.getByRole("progressbar", { name: "Patching your ROM" })).toBeVisible();
    } },
  { name: "starting-retroarch-failed", query: "screen=home&scenario=romDownloadFails",
    reach: async (p) => {
      await soloStart(p, "Pokemon Emerald");
      await p.getByRole("button", { name: "Download and continue" }).click();
      await expect(p.getByText("pallago couldn't download RetroArch.")).toBeVisible();
      await expect(p.getByRole("button", { name: "Try again" })).toBeVisible();
    } },
  // snes-sni: a Super Nintendo game's set-up asks to download SNI, with RetroArch in the same question when it is missing too.
  { name: "starting-sni-ask", query: "screen=home&scenario=romNoSni",
    reach: async (p) => {
      await soloStart(p, "Super Metroid");
      await expect(p.getByRole("button", { name: "Download and continue" })).toBeVisible();
    } },
  { name: "starting-sni-retroarch-ask", query: "screen=home&scenario=romNoRetroArchNoSni",
    reach: async (p) => {
      await soloStart(p, "Super Metroid");
      await expect(p.getByText("pallago needs RetroArch and SNI to run")).toBeVisible();
    } },
  { name: "starting-sni-download", query: "screen=home&scenario=romNoSni&hold=sniDownload",
    reach: async (p) => {
      await soloStart(p, "Super Metroid");
      await p.getByRole("button", { name: "Download and continue" }).click();
      await expect(p.getByRole("progressbar", { name: "Downloading SNI 0.0.100" })).toBeVisible();
    } },
  { name: "starting-sni-failed", query: "screen=home&scenario=romSniDownloadFails",
    reach: async (p) => {
      await soloStart(p, "Super Metroid");
      await p.getByRole("button", { name: "Download and continue" }).click();
      await expect(p.getByText("pallago couldn't download SNI.")).toBeVisible();
      await expect(p.getByRole("button", { name: "Try again" })).toBeVisible();
    } },
  { name: "starting-failed", query: "screen=home&scenario=startFail",
    reach: async (p) => { await soloStart(p); await expect(p.getByRole("button", { name: "Try again" })).toBeVisible(); } },
  { name: "starting-folder", query: "screen=home&scenario=startNotFound",
    reach: async (p) => { await soloStart(p); await expect(p.getByRole("button", { name: "Choose its folder…" })).toBeVisible(); } },
  { name: "starting-checklist", query: "screen=home&scenario=startChecklist",
    reach: async (p) => { await soloStart(p, "Pokemon Emerald"); await expect(p.getByRole("button", { name: "Choose file…" })).toBeVisible(); } },
  { name: "starting-replace", query: "screen=home&scenario=startReplace",
    reach: async (p) => { await soloStart(p); await expect(p.getByRole("button", { name: "Stop it and start this one" })).toBeVisible(); } },
  { name: "continue-files-missing", query: "screen=home&scenario=startFilesMissing",
    reach: async (p) => {
      await p.getByRole("button", { name: "Continue Sleepy Lantern" }).click();
      await expect(p.getByRole("button", { name: "Forget this game" }).first()).toBeVisible();
    } },
  { name: "continue-done", query: "screen=home&scenario=games",
    reach: async (p) => {
      await p.getByRole("button", { name: "Continue Sleepy Lantern" }).click();
      await p.getByRole("button", { name: "Allow and continue" }).click();
      await p.getByRole("button", { name: "Launch game" }).click();
      await expect(p.getByRole("button", { name: "Open the tracker" })).toBeEnabled();
    } },

  // runs: the Runs page, which opens first when a run is saved.
  { name: "runs", query: "screen=runs&scenario=runsAll",
    reach: async (p) => {
      await expect(p.getByText("Starting…", { exact: true })).toBeVisible();
      await expect(p.getByText("Inviting friends", { exact: true })).toBeVisible();
      await expect(p.getByRole("button", { name: "Continue Rainy Day Run" })).toBeVisible();
    } },
  { name: "runs-finished", query: "screen=runs&scenario=runsAll",
    reach: async (p) => {
      await p.getByText("Finished 1", { exact: true }).click();
      await expect(p.getByText("Finished", { exact: true })).toBeVisible();
    } },
  { name: "runs-active-empty", query: "screen=runs&scenario=runsFinished",
    reach: (p) => expect(p.getByText("Every run here is finished.")).toBeVisible() },
  { name: "runs-empty", query: "screen=runs",
    reach: (p) => expect(p.getByRole("heading", { name: "No runs yet" })).toBeVisible() },
  { name: "runs-loading", query: "screen=runs&hold=games",
    reach: (p) => expect(p.getByText("Getting your runs…")).toBeVisible() },
  { name: "runs-failed", query: "screen=runs&scenario=runsFail",
    reach: (p) => expect(p.getByRole("alert")).toContainText("pallago couldn't read your runs.") },
  { name: "runs-details", query: "screen=runs&scenario=runsAll",
    reach: (p) => openDetails(p, "Calm River") },
  { name: "runs-details-friends", query: "screen=runs&scenario=runsAll",
    reach: (p) => openDetails(p, "Rainy Day Run") },
  { name: "runs-link-copied", query: "screen=runs&scenario=runsAll",
    reach: async (p) => {
      await openDetails(p, "Rainy Day Run");
      await p.getByRole("button", { name: "Copy invite link" }).click();
      await expect(p.getByRole("button", { name: "Copied" })).toBeVisible();
    } },
  { name: "runs-rename", query: "screen=runs&scenario=runsAll",
    reach: async (p) => {
      await openDetails(p, "Rainy Day Run");
      await p.getByRole("button", { name: "Rename" }).click();
      // The spec blurs the page before its screenshot, and leaving the field saves it: keep it open for the picture.
      await p.evaluate(() => { HTMLElement.prototype.blur = () => {}; });
      await expect(p.getByRole("textbox", { name: "Name for Rainy Day Run" })).toBeFocused();
    } },
  { name: "runs-delete", query: "screen=runs&scenario=runsAll",
    reach: async (p) => {
      await openDetails(p, "Rainy Day Run");
      await p.getByRole("button", { name: "Delete run…" }).click();
      await expect(p.getByRole("alertdialog")).toBeVisible();
    } },
  { name: "runs-delete-refused", query: "screen=runs&scenario=runsDeleteFails",
    reach: async (p) => {
      await openDetails(p, "Rainy Day Run");
      await p.getByRole("button", { name: "Delete run…" }).click();
      await p.getByRole("alertdialog").getByRole("button", { name: "Delete run", exact: true }).click();
      await expect(p.getByRole("alert")).toContainText("Couldn't forget the game: the disk is full.");
    } },
  { name: "runs-details-starting", query: "screen=runs&scenario=runsAll",
    reach: async (p) => {
      await openDetails(p, "Sleepy Lantern");
      await expect(p.getByText("This run is starting. Stop it before you delete it.")).toBeVisible();
    } },
  { name: "runs-long", query: "screen=runs&scenario=runsLong",
    reach: (p) => expect(p.locator(".run").first()).toBeVisible() },
  { name: "runs-long-details", query: "screen=runs&scenario=runsLong",
    reach: (p) => openDetails(p, "W".repeat(40)) },
  // The list is long: wait for its last row, which is only in view once the list is scrolled down.
  { name: "runs-many", query: "screen=runs&scenario=runsMany",
    reach: async (p) => {
      await expect(p.locator(".run")).toHaveCount(40);
      const last = p.getByRole("button", { name: "Details for Run number 40" });
      await last.scrollIntoViewIfNeeded();
      await expect(last).toBeInViewport();
    } },
  // runs-sort:
  { name: "runs-sort-progress", query: "screen=runs&scenario=runsAll",
    reach: async (p) => { await sortRuns(p, "Progress"); await expect(p.locator(".run").first()).toContainText("Rainy Day Run"); } },
  { name: "runs-sort-game", query: "screen=runs&scenario=runsAll",
    reach: async (p) => { await sortRuns(p, "Game"); await expect(p.locator(".run").first()).toContainText("Lucky Kettle"); } },
  { name: "runs-search", query: "screen=runs&scenario=runsAll",
    reach: async (p) => { await searchRuns(p, "stardew"); await expect(p.locator(".run")).toHaveCount(2); } },
  { name: "runs-search-none", query: "screen=runs&scenario=runsAll",
    reach: async (p) => { await searchRuns(p, "zelda"); await expect(p.getByText("No active run matches “zelda”.")).toBeVisible(); } },
  { name: "runs-smallest", query: "screen=runs&scenario=runsBig",
    reach: async (p) => { await p.setViewportSize({ width: 860, height: 560 }); await sortRuns(p, "Name"); await expect(p.locator(".run")).toHaveCount(121); } },
  { name: "runs-smallest-search-live", query: "screen=runs&scenario=runsBig&titleBar=off",
    reach: async (p) => {
      await p.setViewportSize({ width: 860, height: 560 });
      await searchRuns(p, "run number");
      await expect(p.getByRole("button", { name: "Sleepy Lantern Open tracker" })).toBeVisible();
    } },
  // runs-live: a live connection the Runs and Games pages show, and the question asked before a join or a start leaves it.
  { name: "runs-live", query: "screen=runs&scenario=runsLive",
    reach: (p) => expect(p.getByText("Connected", { exact: true })).toBeVisible() },
  { name: "runs-reconnecting", query: "screen=runs&scenario=runsReconnecting",
    reach: (p) => expect(p.getByText("Reconnecting…", { exact: true })).toBeVisible() },
  { name: "runs-live-details", query: "screen=runs&scenario=runsLive",
    reach: async (p) => {
      await openDetails(p, "Sleepy Lantern");
      await expect(p.getByText("Disconnect before you delete it.")).toBeVisible();
      await expect(p.getByRole("dialog", { name: "Sleepy Lantern" }).getByRole("button", { name: "Launch game" })).toBeVisible();
    } },
  { name: "runs-playing-details", query: "screen=runs&scenario=runsPlaying",
    reach: async (p) => {
      await openDetails(p, "Sleepy Lantern");
      await expect(p.getByText("Playing now", { exact: true })).toBeVisible();
      await expect(p.getByRole("dialog", { name: "Sleepy Lantern" }).getByRole("button", { name: "Launch game" })).toHaveCount(0);
    } },
  { name: "runs-live-long", query: "screen=runs&scenario=runsLiveLong",
    reach: (p) => expect(p.locator(".run").first()).toBeVisible() },
  { name: "runs-live-long-details", query: "screen=runs&scenario=runsLiveLong",
    reach: (p) => openDetails(p, "W".repeat(40)) },
  { name: "runs-unsaved", query: "screen=runs&scenario=runsUnsaved",
    reach: (p) => expect(p.getByRole("button", { name: "Pokemon Emerald Open tracker" })).toBeVisible() },
  { name: "games-live", query: "screen=games&scenario=runsLive",
    reach: async (p) => {
      await expect(p.getByRole("button", { name: "Sleepy Lantern Open tracker" })).toBeVisible();
      await expect(p.getByRole("heading", { name: "Your games" })).toBeVisible();
    } },
  { name: "games-live-long", query: "screen=games&scenario=runsLiveLong",
    reach: (p) => expect(p.getByRole("heading", { name: "Your games" })).toBeVisible() },
  { name: "games-reconnecting", query: "screen=games&scenario=runsReconnecting",
    reach: (p) => expect(p.getByRole("button", { name: /^Sleepy Lantern Open tracker\s*, reconnecting$/ })).toBeVisible() },
  { name: "leave-run", query: "screen=runs&scenario=runsLive",
    reach: async (p) => {
      await p.getByRole("button", { name: "Continue Rainy Day Run" }).click();
      await expect(p.getByRole("button", { name: "Leave and start" })).toBeVisible();
    } },
  { name: "leave-join", query: "screen=runs&scenario=runsLive",
    reach: async (p) => {
      await p.getByRole("button", { name: "Advanced" }).click();
      await p.getByRole("menuitem", { name: "Join by address" }).click();
      await pickJoin(p, "localhost:38281");
      await p.getByLabel("Your player name").fill("Bridge");
      await p.getByRole("button", { name: "Join" }).click();
      await expect(p.getByRole("button", { name: "Leave and join" })).toBeVisible();
    } },
  { name: "tracker-launch-small", query: "screen=runs&scenario=runsLiveLong",
    reach: async (p) => {
      await p.setViewportSize({ width: 860, height: 560 });
      await p.getByRole("button", { name: /^Open tracker for W/ }).click();
      await expect(p.locator(".sidebar").getByRole("button", { name: "Launch game" })).toBeVisible();
    } },
  { name: "tracker-run", query: "screen=runs&scenario=runsLive",
    reach: async (p) => {
      await p.getByRole("button", { name: "Open tracker for Sleepy Lantern" }).click();
      await expect(p.getByRole("button", { name: "Runs and games" })).toBeVisible();
      await expect(p.locator(".sidebar").getByText("Sleepy Lantern", { exact: true })).toBeVisible();
    } },

  // invited:
  { name: "invited-box", query: "screen=invited" },
  { name: "invited-looking", query: "screen=invited&hold=lookUp",
    reach: async (p) => { await invitePaste(p); await expect(p.getByText("Looking it up…")).toBeVisible(); } },
  { name: "invited-bad-link", query: "screen=invited",
    reach: async (p) => { await invitePaste(p, "my friend's game"); await expect(p.getByRole("alert")).toBeVisible(); } },
  { name: "invited-gone-link", query: "screen=invited",
    reach: async (p) => { await invitePaste(p, "https://archipelago.gg/room/missing"); await expect(p.getByRole("alert")).toBeVisible(); } },
  { name: "invited-pick", query: "screen=invited",
    reach: async (p) => { await invitePaste(p); await p.getByRole("radio", { name: /Bridge/ }).check(); } },
  { name: "invited-name", query: "screen=invited",
    reach: async (p) => { await invitePaste(p, "localhost:38281"); await p.getByLabel("Your name in the game").fill("Bridge"); } },
  { name: "invited-joining", query: "screen=invited&hold=room",
    reach: async (p) => {
      await invitePaste(p);
      await p.getByRole("radio", { name: /Bridge/ }).check();
      await p.getByRole("button", { name: "Join" }).click();
      await expect(p.getByRole("img", { name: "In progress" })).toBeVisible();
    } },
  { name: "invited-done", query: "screen=invited",
    reach: async (p) => {
      await invitePaste(p);
      await p.getByRole("radio", { name: /Bridge/ }).check();
      await p.getByRole("button", { name: "Join" }).click();
      await p.getByRole("button", { name: "Allow and continue" }).click();
      await p.getByRole("button", { name: "Launch game" }).click();
      await expect(p.getByRole("button", { name: "Open the tracker" })).toBeEnabled();
    } },
  { name: "invited-needs-file", query: "screen=invited",
    reach: async (p) => {
      await invitePaste(p);
      await p.getByRole("radio", { name: /Mara/ }).check();
      await p.getByRole("button", { name: "Join" }).click();
      await expect(p.getByRole("button", { name: "Choose the file…" })).toBeVisible();
    } },
  { name: "invited-password", query: "screen=invited&scenario=invitePassword",
    reach: async (p) => {
      await invitePaste(p, "localhost:38281");
      await p.getByLabel("Your name in the game").fill("Bridge");
      await p.getByRole("button", { name: "Join" }).click();
      await expect(p.getByLabel("Password from your friend")).toBeVisible();
    } },
  { name: "invited-file-done", query: "screen=invited",
    reach: async (p) => {
      await p.getByRole("button", { name: "choose it…" }).click();
      await p.getByRole("button", { name: "Launch game" }).click();
      await expect(p.getByRole("button", { name: "Open the tracker" })).toBeEnabled();
    } },
  { name: "no-link-pick", query: "screen=noLink" },
  // finished-rom: the game list names where each website game's ROM comes from.
  { name: "no-link-pick-site", query: "screen=noLink&scenario=libraryFinishedRom",
    reach: (p) => expect(p.getByText("Its ROM comes from finalfantasyrandomizer.com · plays in RetroArch")).toBeVisible() },
  // finished-rom: a game made on its website: the file to send is the website's settings file, so no save.
  { name: "no-link-site-settings", query: "screen=noLink&scenario=libraryFinishedRom",
    reach: async (p) => {
      await p.locator("label.game", { hasText: "Its ROM comes from finalfantasyrandomizer.com" }).click();
      await p.getByRole("button", { name: "Next" }).click();
      await expect(p.getByText("Send your friend the settings file (.yaml) the website gave you, then wait for their link.")).toBeVisible();
    } },
  { name: "no-link-sent", query: "screen=noLink",
    reach: async (p) => {
      await p.locator("label.game", { hasText: "Stardew Valley" }).click();
      await p.getByRole("button", { name: "Next" }).click();
      await p.getByLabel("Your name in the game").fill("Ash");
      await p.getByRole("button", { name: "Make the file" }).click();
      await expect(p.getByRole("heading", { name: "Send this file to your friend" })).toBeVisible();
    } },
  { name: "continue-gone", query: "screen=home&scenario=inviteGone",
    reach: async (p) => {
      await p.getByRole("button", { name: "Continue Merry Orchard" }).click();
      await expect(p.getByText("This game is gone from archipelago.gg.")).toBeVisible();
    } },

  // recipes:
  { name: "library-pc-games", query: "screen=home&scenario=recipeReady",
    reach: async (p) => { await p.getByRole("button", { name: /^Stardew Valley/ }).click(); await expect(p.getByRole("button", { name: "Play by myself" })).toBeVisible(); } },
  { name: "recipe-not-found", query: "screen=recipe&scenario=recipeNotFound",
    reach: (p) => expect(p.getByRole("button", { name: "Choose folder…" })).toBeVisible() },
  { name: "recipe-found", query: "screen=recipe",
    reach: (p) => expect(p.getByRole("button", { name: "Set up…" })).toBeVisible() },
  { name: "recipe-confirm", query: "screen=recipe",
    reach: async (p) => {
      await p.getByRole("button", { name: "Set up…" }).click();
      await expect(p.getByRole("heading", { name: "Set up Stardew Valley?" })).toBeVisible();
    } },
  { name: "recipe-setting-up", query: "screen=recipe&hold=install",
    reach: async (p) => {
      await p.getByRole("button", { name: "Set up…" }).click();
      await p.getByRole("button", { name: "Set up", exact: true }).click();
      // runfix-setup: the installer program runs: its stage and an unmeasured bar.
      await expect(p.getByText("Running the installer")).toBeVisible();
    } },
  // runfix-setup: a measured stage, and the download behind Set up….
  { name: "recipe-copying-files", query: "screen=recipe&hold=installCopy",
    reach: async (p) => {
      await p.getByRole("button", { name: "Set up…" }).click();
      await p.getByRole("button", { name: "Set up", exact: true }).click();
      await expect(p.getByRole("progressbar", { name: "Copying files" })).toHaveAttribute("aria-valuenow", "66");
    } },
  { name: "recipe-downloading", query: "screen=recipe&hold=prepare",
    reach: async (p) => {
      await p.getByRole("button", { name: "Set up…" }).click();
      await expect(p.getByRole("progressbar", { name: /^Downloading SMAPI/ })).toHaveAttribute("aria-valuenow", "41");
    } },
  { name: "recipe-removing", query: "screen=recipe&scenario=recipeReady&hold=remove",
    reach: async (p) => {
      await p.getByRole("button", { name: "Remove setup…" }).click();
      await p.getByRole("button", { name: "Remove setup", exact: true }).click();
      await expect(p.getByRole("progressbar", { name: "Removing pallago's files" })).toBeVisible();
    } },
  { name: "recipe-loader-too-old", query: "screen=recipe&scenario=recipeLoaderTooOld",
    reach: (p) => expect(p.getByText(/too old for the Archipelago mod/)).toBeVisible() },
  { name: "recipe-mismatch", query: "screen=recipe&scenario=recipeMismatch",
    reach: (p) => expect(p.getByRole("alert")).toBeVisible() },
  // runfix-setup: set up but in no game of it: no Play and no room details, only the way to start a game.
  { name: "recipe-ready", query: "screen=recipe&scenario=recipeReady",
    reach: async (p) => {
      await expect(p.getByRole("button", { name: "Play by myself" })).toBeVisible();
      await expect(p.getByRole("button", { name: "Play", exact: true })).toHaveCount(0);
      await expect(p.getByLabel("Address", { exact: true })).toHaveCount(0);
    } },
  { name: "recipe-joined", query: "screen=recipe&scenario=recipeJoined",
    reach: async (p) => {
      await expect(p.getByRole("button", { name: "Play", exact: true })).toBeEnabled();
      await expect(p.getByLabel("Address", { exact: true })).toHaveValue("archipelago.gg:38281");
    } },
  { name: "recipe-running", query: "screen=recipe&scenario=recipeJoined",
    reach: async (p) => {
      await p.getByRole("button", { name: "Play", exact: true }).click();
      await expect(p.getByText(/is running/)).toBeVisible();
    } },
  { name: "recipe-remove-confirm", query: "screen=recipe&scenario=recipeReady",
    reach: async (p) => {
      await p.getByRole("button", { name: "Remove setup…" }).click();
      await expect(p.getByRole("heading", { name: "Remove setup?" })).toBeVisible();
      // runfix-setup: says up front what goes without a second question.
      await expect(p.getByLabel("Folders whose new files go too")).toContainText("save-backups");
    } },
  { name: "recipe-removed", query: "screen=recipe&scenario=recipeReady",
    reach: async (p) => {
      await p.getByRole("button", { name: "Remove setup…" }).click();
      await p.getByRole("button", { name: "Remove setup", exact: true }).click();
      await expect(p.getByRole("heading", { name: "Setup removed" })).toBeVisible();
      // runfix-setup: what the loader and the game added in the recipe's folders went too, with no second prompt.
      await expect(p.getByText("The game folder matches how it was before setup.")).toBeVisible();
    } },
  // runfix-setup: something new outside the recipe's folders (a mod the player added) still waits for the player.
  { name: "recipe-delete-leftovers-confirm", query: "screen=recipe&scenario=recipeLeftovers",
    reach: async (p) => {
      await p.getByRole("button", { name: "Delete these too…" }).click();
      await expect(p.getByRole("heading", { name: "Delete these too?" })).toBeVisible();
      await expect(p.getByLabel("Files and folders to delete")).toContainText("ContentPatcher/");
    } },
  { name: "recipe-leftovers-deleted", query: "screen=recipe&scenario=recipeLeftovers",
    reach: async (p) => {
      await p.getByRole("button", { name: "Delete these too…" }).click();
      await p.getByRole("button", { name: "Delete", exact: true }).click();
      await expect(p.getByText("The game folder matches how it was before setup.")).toBeVisible();
    } },
  { name: "recipe-leftovers", query: "screen=recipe&scenario=recipeLeftovers",
    reach: async (p) => {
      await expect(p.getByRole("heading", { name: "Left over from setup" })).toBeVisible();
      await expect(p.getByRole("button", { name: "Keep them" })).toBeVisible();
    } },
  // runfix-setup: in a game of it, with the address cleared by hand.
  { name: "recipe-play-needs-room", query: "screen=recipe&scenario=recipeJoined",
    reach: async (p) => {
      await p.getByLabel("Address", { exact: true }).fill("");
      await expect(p.getByRole("button", { name: "Play", exact: true })).toBeDisabled();
      await p.getByRole("button", { name: "Play", exact: true }).scrollIntoViewIfNeeded();
      await expect(p.getByText("Enter the address and your name first.")).toBeVisible();
    } },
  // runfix-setup: hosting a game of it isn't being in it: no pre-filled room and no Play (the owner was misled twice).
  { name: "recipe-hosted-room", query: "screen=recipe&scenario=recipeHosted",
    reach: async (p) => {
      await expect(p.getByRole("button", { name: "Play by myself" })).toBeVisible();
      await expect(p.getByLabel("Address", { exact: true })).toHaveCount(0);
    } },
  // polish-library: the longest names these screens show, for the geometry check at the smallest window.
  { name: "library-long-names", query: "screen=home&scenario=longNames",
    reach: async (p) => { await p.getByRole("button", { name: /^Pokemon Emerald/ }).click(); await p.getByText("Other ways to play").click(); await expect(p.getByRole("button", { name: "Play a patch file…" })).toBeVisible(); } },
  { name: "community-long-names", query: "screen=community&scenario=longNames",
    reach: (p) => expect(p.getByRole("button", { name: "Remove Ship of Harkinian: The Legend of Zelda Ocarina of Time" })).toBeVisible() },
  // twitch-screen: one state per Twitch fake scenario.
  ...twitchStates(),
  { name: "twitch-over-tracker", query: "screen=tracker&scenario=twitchBetting",
    reach: async (p) => { await p.getByRole("button", { name: "Twitch", exact: true }).click(); await expect(p.getByRole("button", { name: "Back" })).toBeVisible(); } },
  { name: "overlay-over-tracker", query: "screen=tracker",
    reach: async (p) => { await p.getByRole("button", { name: "Stream overlay" }).click(); await expect(p.getByRole("button", { name: "Back" })).toBeVisible(); } },

  // friends: Play with friends, from a game's drawer to the start of the game.
  { name: "friends-pick", query: "screen=friendsPick",
    reach: (p) => expect(p.getByRole("list", { name: "Steps" }).getByRole("listitem")).toHaveCount(4) },
  { name: "friends-invite-empty", query: "screen=home",
    reach: (p) => friendsSetUp(p) },
  { name: "friends-invite-reading", query: "screen=home&hold=reading",
    reach: async (p) => {
      await friendsSetUp(p);
      await p.getByRole("button", { name: "Add a friend's file…" }).click();
      await expect(p.getByText("Reading the file…")).toBeVisible();
    } },
  { name: "friends-invite-two", query: "screen=home",
    reach: async (p) => {
      await friendsSetUp(p);
      await p.getByRole("button", { name: "Add a friend's file…" }).click();
      await expect(p.getByRole("region", { name: "Who's in" }).getByText("Bridge", { exact: true })).toBeVisible();
      await expect(p.getByRole("region", { name: "Who's in" }).getByText("Mara", { exact: true })).toBeVisible();
    } },
  { name: "friends-invite-unknown", query: "screen=home&scenario=friendUnknown",
    reach: async (p) => {
      await friendsSetUp(p);
      await p.getByRole("button", { name: "Add a friend's file…" }).click();
      await expect(p.getByRole("alert")).toContainText("Kirby's Dream Land");
    } },
  { name: "friends-invite-duplicate", query: "screen=inviting&scenario=friendsCollecting",
    reach: async (p) => {
      await p.getByRole("button", { name: "Add a friend's file…" }).click();
      await expect(p.getByRole("alert")).toContainText("is already in this game");
    } },
  { name: "friends-this-computer", query: "screen=inviting&scenario=friendsCollecting",
    reach: async (p) => {
      await p.locator("label.opt", { hasText: "On this computer" }).click();
      await expect(p.getByRole("radio", { name: /On this computer/ })).toBeChecked();
    } },
  { name: "friends-starting-website", query: "screen=inviting&scenario=friendsCollecting",
    reach: async (p) => {
      await p.getByRole("button", { name: "Start the game" }).click();
      await p.getByRole("button", { name: "Allow and continue" }).click();
      await expect(p.getByLabel("Your game's link")).toContainText("https://archipelago.gg/room/aBcD123");
      await p.getByRole("button", { name: "Launch game" }).click();
      await expect(p.getByRole("button", { name: "Open the tracker" })).toBeEnabled();
    } },
  { name: "friends-starting-this-computer", query: "screen=inviting&scenario=friendsCollecting",
    reach: async (p) => {
      await p.locator("label.opt", { hasText: "On this computer" }).click();
      await p.getByRole("button", { name: "Start the game" }).click();
      await p.getByRole("button", { name: "Allow and continue" }).click();
      await expect(p.getByLabel("Your game's link")).toContainText("192.168.1.20:38281");
      await expect(p.getByRole("region", { name: "Files for your friends" }).getByText("The file for Sam")).toBeVisible();
      await p.getByRole("button", { name: "Launch game" }).click();
      await expect(p.getByRole("button", { name: "Open the tracker" })).toBeEnabled();
    } },
  { name: "friends-invite-missing", query: "screen=inviting&scenario=friendsMissing",
    reach: (p) => expect(p.getByRole("region", { name: "Who's in" }).getByText("Their file is missing from this computer.")).toBeVisible() },
  { name: "friends-invite-needs-rom", query: "screen=inviting&scenario=friendsNeedsRom",
    reach: (p) => expect(p.getByRole("region", { name: "Who's in" }).getByText(/To shuffle Mara's A Link to the Past/)).toBeVisible() },
  { name: "friends-start-missing", query: "screen=inviting&scenario=friendsMissing",
    reach: async (p) => {
      await p.getByRole("button", { name: "Start the game" }).click();
      await expect(p.getByRole("button", { name: "Back to your friends" })).toBeVisible();
    } },
  { name: "friends-replace", query: "screen=home&scenario=startReplace",
    reach: async (p) => {
      await friendsSetUp(p);
      await p.getByRole("button", { name: "Add a friend's file…" }).click();
      await expect(p.getByRole("region", { name: "Who's in" }).getByText("Mara", { exact: true })).toBeVisible();
      await p.getByRole("button", { name: "Start the game" }).click();
      await expect(p.getByRole("button", { name: "Stop it and start this one" })).toBeVisible();
    } },
  // polish-setup: the longest names, to check the setup screens fit them.
  { name: "join-long-names", query: "screen=join&scenario=longNames",
    reach: async (p) => { await pickJoin(p, "https://archipelago.gg/room/aBcD123"); await p.getByRole("radio", { name: /WWWW/ }).check(); } },
  { name: "host-long-names", query: "screen=host&scenario=longNames", reach: addFiles },
  { name: "host-ready-long-names", query: "screen=host&scenario=longNames",
    reach: async (p) => { await addFiles(p); await p.getByRole("button", { name: "Create game" }).click(); await expect(p.getByText("Your game is ready")).toBeVisible(); } },
  { name: "play-long-names", query: "screen=play&scenario=longNames",
    reach: (p) => expect(p.getByText(/^Your Yu-Gi-Oh!/)).toBeVisible() },
  { name: "player-file-long-names", query: "screen=playerFile&scenario=longNames",
    reach: async (p) => {
      await p.getByRole("button", { name: /Yu-Gi-Oh! Ultimate/ }).click();
      await p.getByLabel("Player name").fill("WWWWWWWWWWWWWWWW");
      await expect(p.getByText("What you need to do to finish.")).toBeVisible();
    } },

  // finished-rom: games whose ROM the player makes on a website, reached the way a player reaches them.
  { name: "home-drawer-site-first", query: "screen=home&scenario=libraryFinishedRom",
    reach: async (p) => {
      await p.getByRole("button", { name: /^Final Fantasy(?! Mystic)/ }).click();
      await expect(p.getByRole("button", { name: "Open finalfantasyrandomizer.com" })).toBeVisible();
    } },
  { name: "home-drawer-site-last", query: "screen=home&scenario=libraryFinishedRom",
    reach: async (p) => {
      await p.getByRole("button", { name: /^Final Fantasy Mystic Quest/ }).click();
      await expect(p.getByRole("button", { name: "Open ap.ffmqrando.net" })).toBeVisible();
    } },
  { name: "solo-site-files", query: "screen=home&scenario=libraryFinishedRom",
    reach: async (p) => {
      await p.getByRole("button", { name: /^Final Fantasy(?! Mystic)/ }).click();
      await p.getByRole("button", { name: "Play by myself" }).click();
      await expect(p.getByRole("button", { name: "Choose the two files…" })).toBeVisible();
    } },
  { name: "solo-site-files-chosen", query: "screen=home&scenario=libraryFinishedRom",
    reach: async (p) => {
      await p.getByRole("button", { name: /^Final Fantasy(?! Mystic)/ }).click();
      await p.getByRole("button", { name: "Play by myself" }).click();
      await p.getByRole("button", { name: "Choose the two files…" }).click();
      await expect(p.getByText("Name: Ash")).toBeVisible();
    } },
  { name: "solo-site-files-wrong", query: "screen=home&scenario=libraryFinishedRomWrong",
    reach: async (p) => {
      await p.getByRole("button", { name: /^Final Fantasy(?! Mystic)/ }).click();
      await p.getByRole("button", { name: "Play by myself" }).click();
      await p.getByRole("button", { name: "Choose the two files…" }).click();
      await expect(p.getByRole("alert")).toContainText("That settings file is for another game.");
    } },
  { name: "starting-site-rom", query: "screen=home&scenario=libraryFinishedRom",
    reach: async (p) => {
      await soloStart(p, "Final Fantasy Mystic Quest");
      await expect(p.getByRole("button", { name: "Choose file…" })).toBeVisible();
      await expect(p.getByRole("button", { name: "Show the game's file" })).toBeVisible();
    } },
  { name: "starting-site-rom-wrong", query: "screen=home&scenario=libraryFinishedRomWrong",
    reach: async (p) => {
      await soloStart(p, "Final Fantasy Mystic Quest");
      await p.getByRole("button", { name: "Choose file…" }).click();
      await expect(p.getByText("That ROM was made from a different game's file. Make it again from this game's file.")).toBeVisible();
    } },
  { name: "invited-site-rom", query: "screen=invited&scenario=inviteFinalFantasy",
    reach: async (p) => {
      await invitePaste(p);
      await p.getByRole("radio", { name: /Bridge/ }).check();
      await p.getByRole("button", { name: "Join" }).click();
      await expect(p.getByRole("button", { name: "Open finalfantasyrandomizer.com" })).toBeVisible();
    } },
  { name: "invited-site-rom-other-player", query: "screen=invited&scenario=inviteFinalFantasy",
    reach: async (p) => {
      await invitePaste(p);
      await p.getByRole("radio", { name: /Bridge/ }).check();
      await p.getByRole("button", { name: "Join" }).click();
      await p.getByRole("button", { name: "Choose file…" }).click();
      await expect(p.getByText("That ROM was made for Ash, but you're Bridge in this game.")).toBeVisible();
    } },

  // polish-room: the room with the longest names, for the geometry and contrast checks.
  { name: "tracker-long", query: "screen=tracker&scenario=long",
    reach: async (p) => {
      await p.getByText("All", { exact: true }).click();
      await p.locator(".region").nth(1).click();
      await expect(p.locator(".check").first()).toBeVisible();
    } },
  { name: "tracker-items-long", query: "screen=tracker&scenario=long",
    reach: async (p) => { await p.getByRole("button", { name: /^Items/ }).click(); await expect(p.getByText("PROGRESSION")).toBeVisible(); } },
  { name: "tracker-hints-long", query: "screen=tracker&scenario=long",
    reach: async (p) => { await p.getByRole("button", { name: /^Hints/ }).click(); await expect(p.getByText("FOR OTHERS")).toBeVisible(); } },
];

// twitch-screen: what each Twitch scenario must show before its screenshot.
function twitchStates(): State[] {
  const start = (q: string) => (p: Page) => p.getByRole("button", { name: `Start “${q}”` });
  const shows: [string, string, (p: Page) => Promise<void>][] = [
    ["twitchNotSetUp", "not-set-up", (p) => expect(p.getByText("Twitch is not set up in this build of pallago.")).toBeVisible()],
    ["twitchKeychain", "keychain", (p) => expect(p.getByRole("alert")).toContainText("keychain")],
    ["twitchDisconnected", "disconnected", (p) => expect(p.getByRole("button", { name: "Connect Twitch" })).toBeVisible()],
    ["twitchConnectFailed", "connect-failed", (p) => expect(p.getByRole("alert")).toContainText("expired")],
    ["twitchWaiting", "waiting", (p) => expect(p.getByText("WDJB-MJHT")).toBeVisible()],
    ["twitchConnected", "connected", (p) => expect(start("What's in my next check?")(p)).toBeEnabled()],
    ["twitchNotAffiliate", "not-affiliate", (p) => expect(p.getByText(/only to Affiliates and Partners, because/)).toBeVisible()],
    ["twitchNeedsReconnect", "needs-reconnect", (p) => expect(p.getByRole("button", { name: "Reconnect to grant new permissions" })).toBeVisible()],
    ["twitchSignedOut", "signed-out", (p) => expect(p.getByRole("button", { name: "Connect again" })).toBeVisible()],
    ["twitchStarting", "starting", (p) => expect(p.getByText("Opening at Twitch…")).toBeVisible()],
    ["twitchBetting", "betting", (p) => expect(p.getByText("Betting, 62 s left")).toBeVisible()],
    ["twitchCounting", "counting", (p) => expect(p.getByText("4 of 10 checks, no key item yet")).toBeVisible()],
    ["twitchEnding", "ending", (p) => expect(p.getByText("Settling: Yes")).toBeVisible()],
    ["twitchWhoSends", "who-sends", (p) => expect(p.getByRole("listitem").filter({ hasText: "My own game" })).toBeVisible()],
    ["twitchRecent", "recent", async (p) => { await p.getByRole("heading", { name: "Recent" }).scrollIntoViewIfNeeded(); await expect(p.getByText("5–9")).toBeVisible(); }],
    ["twitchBusy", "busy", (p) => expect(p.getByRole("alert")).toContainText("Another prediction is already running.")],
    ["twitchPaused", "paused", (p) => expect(p.getByRole("button", { name: "Resume auto-start" })).toBeVisible()],
  ];
  return shows.map(([scenario, name, reach]) => ({ name: `twitch-${name}`, query: `screen=twitch&scenario=${scenario}`, reach }));
}
