// A full keyboard-only path through each flow, checking that every stop shows a visible focus ring.
import { expect, test, type Locator, type Page } from "@playwright/test";

/** Presses Tab until `target` has focus, and checks the focused control shows a ring. */
async function tabTo(page: Page, target: Locator, limit = 40) {
  for (let i = 0; i < limit; i++) {
    await page.keyboard.press("Tab");
    if (await target.evaluate((el) => el === document.activeElement)) {
      expect(await focusRing(page), "focus ring").toBe(true);
      return;
    }
  }
  throw new Error(`Tab never reached ${target}`);
}

/** The focused control, or the label or box drawn around it, has an outline. */
const focusRing = (page: Page) => page.evaluate(() => {
  const el = document.activeElement as HTMLElement;
  return [el, el.closest("label"), el.parentElement].some((n) => n && getComputedStyle(n).outlineStyle !== "none");
});

test.beforeEach(async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
});

/** flows: the screens for people who know Archipelago open from the Advanced menu: Tab to its button, Enter, ArrowDown to the item, Enter. */
async function openAdvanced(page: Page, item: string | RegExp) {
  await tabTo(page, page.getByRole("button", { name: "Advanced" }));
  await page.keyboard.press("Enter");
  const target = page.getByRole("menuitem", { name: item });
  for (let i = 0; i < 10 && !(await target.evaluate((el) => el === document.activeElement)); i++) {
    await page.keyboard.press("ArrowDown");
  }
  await expect(target).toBeFocused();
  await page.keyboard.press("Enter");
}

test("join a room, use the tracker, disconnect", async ({ page }) => {
  await page.goto("/?delay=20");
  await openAdvanced(page, "Join by address");
  await expect(page.getByLabel("Room link")).toBeFocused();
  await page.keyboard.type("https://archipelago.gg/room/aBcD123");
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByRole("radio", { name: /Bridge/ }));
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("radio", { name: /Mara/ })).toBeChecked();
  await page.keyboard.press("ArrowUp");
  await tabTo(page, page.getByRole("button", { name: "Join" }));
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: /of 194 checks/ })).toBeVisible();

  await tabTo(page, page.getByRole("radio", { name: "Available" }));
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("radio", { name: "All" })).toBeChecked();
  const region = page.getByRole("button", { name: /^Rustboro City/ });
  await tabTo(page, region);
  await page.keyboard.press("Enter");
  await expect(region).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Shift+Tab");
  await tabTo(page, page.getByRole("button", { name: "Disconnect" }), 200);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Your runs" })).toBeVisible();
});

test("make a player file", async ({ page }) => {
  await page.goto("/?delay=20");
  await openAdvanced(page, "Player file");
  await tabTo(page, page.getByRole("searchbox", { name: "Search games" }));
  await page.keyboard.type("emer");
  await tabTo(page, page.getByRole("button", { name: "Pokemon Emerald" }));
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByLabel("Player name"));
  await page.keyboard.type("Bridge");
  const goal = page.getByRole("combobox", { name: "Goal" });
  await tabTo(page, goal);
  await page.keyboard.type("St");   // type-ahead picks "Steven" without opening the menu, on every OS
  await expect(goal).toHaveValue("1");
  const keyItems = page.getByRole("switch", { name: "Randomize Key Items" });
  await tabTo(page, keyItems);
  await page.keyboard.press("Space");
  await expect(keyItems).toBeChecked();
  await tabTo(page, page.getByText(/More options/));
  await page.keyboard.press("Enter");
  await expect(page.getByText("ITEM & LOCATION OPTIONS")).toBeVisible();
  await tabTo(page, page.getByRole("button", { name: "Save" }));
  await page.keyboard.press("Enter");
  await expect(page.getByText(/Saved to/)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("heading", { name: "Your games" })).toBeVisible();
});

test("host on this computer and join it", async ({ page }) => {
  await page.goto("/?delay=20");
  await openAdvanced(page, "Host a game");
  await tabTo(page, page.getByRole("button", { name: "Choose files…" }));
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByRole("button", { name: "Remove Mara" }));
  await tabTo(page, page.getByRole("radio", { name: /On archipelago.gg/ }));
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("radio", { name: /On this computer/ })).toBeChecked();
  await tabTo(page, page.getByLabel("Password for friends, optional"));
  await page.keyboard.type("hunter2");
  await tabTo(page, page.getByRole("button", { name: "Create game" }));
  await page.keyboard.press("Enter");
  await expect(page.getByText("Your game is ready")).toBeVisible();
  await tabTo(page, page.getByRole("button", { name: "Copy" }));
  await tabTo(page, page.getByRole("button", { name: "Join as Bridge" }));
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: /of 194 checks/ })).toBeVisible();
});

test("play a patch file", async ({ page }) => {
  // The Home drop zone is gone; a patch file opens Play directly.
  await page.goto("/?screen=play&scenario=noServer&delay=20");
  await tabTo(page, page.getByLabel("Room address"));
  await page.keyboard.type("localhost:38281");
  await tabTo(page, page.getByRole("button", { name: "I have it elsewhere…" }));
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByRole("button", { name: "Install" }));
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByRole("button", { name: "Choose file…" }));
  await page.keyboard.press("Enter");
  const play = page.getByRole("button", { name: "Play" });
  await expect(play).toBeEnabled();
  await tabTo(page, play);
  await page.keyboard.press("Enter");
  await expect(page.getByText("Starting your game")).toBeVisible();
  await expect(page.getByRole("heading", { name: /of 194 checks/ })).toBeVisible();
});

test("resume a recent room", async ({ page }) => {
  await page.goto("/?delay=20&scenario=recent");
  await openAdvanced(page, "Resume Pokemon Emerald as Bridge");
  await expect(page.getByRole("heading", { name: /of 194 checks/ })).toBeVisible();
});

test("play by myself, from the first screen to the tracker", async ({ page }) => {
  await page.goto("/?delay=20");
  await tabTo(page, page.getByRole("button", { name: /^Stardew Valley/ }), 80);
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByRole("button", { name: "Play by myself" }));
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByLabel("Your name in the game"));
  await page.keyboard.type("Ash");
  await tabTo(page, page.getByRole("button", { name: "Start playing" }));
  await page.keyboard.press("Enter");
  const allow = page.getByRole("button", { name: "Allow and continue" });
  await expect(allow).toBeVisible();
  await tabTo(page, allow);
  await page.keyboard.press("Enter");
  const launch = page.getByRole("button", { name: "Launch game" });
  await expect(launch).toBeEnabled();
  await tabTo(page, launch);
  await page.keyboard.press("Enter");
  const open = page.getByRole("button", { name: "Open the tracker" });
  await expect(open).toBeEnabled();
  await tabTo(page, open);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: /of 194 checks/ })).toBeVisible();
});

// flows: the same path, but the tracker opens before the game is launched.
test("play by myself, open the tracker without launching", async ({ page }) => {
  await page.goto("/?delay=20");
  await tabTo(page, page.getByRole("button", { name: /^Stardew Valley/ }), 80);
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByRole("button", { name: "Play by myself" }));
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByLabel("Your name in the game"));
  await page.keyboard.type("Ash");
  await tabTo(page, page.getByRole("button", { name: "Start playing" }));
  await page.keyboard.press("Enter");
  const allow = page.getByRole("button", { name: "Allow and continue" });
  await expect(allow).toBeVisible();
  await tabTo(page, allow);
  await page.keyboard.press("Enter");
  const open = page.getByRole("button", { name: "Open the tracker" });
  await expect(page.getByRole("button", { name: "Launch game" })).toBeVisible();
  await expect(open).toBeEnabled();
  await tabTo(page, open);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: /of 194 checks/ })).toBeVisible();
});

// twitch-screen: connect (the fake approves the code by itself), start a prediction and cancel it.
test("connect Twitch, start a prediction and cancel it", async ({ page }) => {
  await page.goto("/?delay=20&scenario=twitchDisconnected");
  await openAdvanced(page, "Twitch");
  await tabTo(page, page.getByRole("button", { name: "Connect Twitch" }));
  await page.keyboard.press("Enter");
  await expect(page.getByText("Connected as")).toBeVisible();
  await tabTo(page, page.getByRole("button", { name: "Start “Key item in my next 10 checks?”" }));
  await page.keyboard.press("Enter");
  await expect(page.getByText(/^Betting, \d+ s left$/)).toBeVisible();
  await tabTo(page, page.getByRole("button", { name: "Cancel prediction" }));
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Recent" })).toBeVisible();
  await expect(page.getByText("Cancelled: cancelled by the streamer")).toBeVisible();
});

// twitch-screen: in a room, the sidebar's Stream group opens Twitch over the tracker; Back returns with the room intact.
test("open Twitch from the tracker, start a prediction and go back", async ({ page }) => {
  await page.goto("/?screen=tracker&delay=20&scenario=twitchConnected");
  await expect(page.getByRole("heading", { name: /of 194 checks/ })).toBeVisible();
  await tabTo(page, page.getByRole("button", { name: "Twitch", exact: true }), 200);
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByRole("button", { name: "Start “What's in my next check?”" }));
  await page.keyboard.press("Enter");
  await expect(page.getByText(/^Betting, \d+ s left$/)).toBeVisible();
  await page.keyboard.press("Shift+Tab");   // from the page start, back to the top
  await tabTo(page, page.getByRole("button", { name: "Back" }));
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: /of 194 checks/ })).toBeVisible();
  await expect(page.getByText("Connected", { exact: true })).toBeVisible();
  // The prediction kept running while the screen was closed.
  await tabTo(page, page.getByRole("button", { name: "Twitch", exact: true }), 200);
  await page.keyboard.press("Enter");
  await expect(page.getByText(/^Betting, \d+ s left$/)).toBeVisible();
});

// library-frontend:
test("library: browse the grid and open a game with the keyboard", async ({ page }) => {
  await page.goto("/?screen=home&scenario=libraryMixed&delay=20");
  await tabTo(page, page.getByRole("button", { name: /^Stardew Valley/ }));
  await page.keyboard.press("ArrowRight");   // the first NES card: the PC shelf has one game
  await expect(page.getByRole("button", { name: /^Mega Man 2/ })).toBeFocused();
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Mega Man 2" });
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("button", { name: /^Mega Man 2/ })).toBeFocused();
});

// invited: paste a link, pick a player, allow and open the tracker; then the file for a friend, all without a pointer.
test("I was invited, from the first screen to the tracker", async ({ page }) => {
  await page.goto("/?delay=20");
  await tabTo(page, page.getByRole("button", { name: /I was invited/ }));
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByLabel("Link from your friend"));
  await page.keyboard.type("https://archipelago.gg/room/aBcD123");
  await page.keyboard.press("Enter");
  const bridge = page.getByRole("radio", { name: /Bridge/ });
  await tabTo(page, bridge);
  await page.keyboard.press("Space");
  await expect(bridge).toBeChecked();
  await tabTo(page, page.getByRole("button", { name: "Join" }));
  await page.keyboard.press("Enter");
  const allow = page.getByRole("button", { name: "Allow and continue" });
  await expect(allow).toBeVisible();
  await tabTo(page, allow);
  await page.keyboard.press("Enter");
  const launch = page.getByRole("button", { name: "Launch game" });
  await expect(launch).toBeEnabled();
  await tabTo(page, launch);
  await page.keyboard.press("Enter");
  const open = page.getByRole("button", { name: "Open the tracker" });
  await expect(open).toBeEnabled();
  await tabTo(page, open);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: /of 194 checks/ })).toBeVisible();
});

test("I don't have a link yet, to the file for a friend", async ({ page }) => {
  await page.goto("/?screen=invited&delay=20");
  await tabTo(page, page.getByRole("button", { name: "Pick my game" }));
  await page.keyboard.press("Enter");
  const stardew = page.getByRole("radio", { name: /Stardew Valley/ });
  await tabTo(page, stardew);
  await page.keyboard.press("Space");
  await tabTo(page, page.getByRole("button", { name: "Next" }));
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByLabel("Your name in the game"));
  await page.keyboard.type("Ash");
  await tabTo(page, page.getByRole("button", { name: "Make the file" }));
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Send this file to your friend" })).toBeVisible();
  await tabTo(page, page.getByRole("button", { name: "Show in folder" }));
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Show in folder" })).toBeFocused();
});

// friends: Play with friends, set up by the host, from the first screen to the tracker.
test("play with friends, from the first screen to the tracker", async ({ page }) => {
  await page.goto("/?delay=20");
  await tabTo(page, page.getByRole("button", { name: /^Stardew Valley/ }), 80);
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByRole("button", { name: "Play with friends" }));
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByLabel("Your name in the game"));
  await page.keyboard.type("Ash");
  await tabTo(page, page.getByRole("button", { name: "Next" }));
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Invite your friends" })).toBeVisible();
  const who = page.getByRole("region", { name: "Who's in" });
  await tabTo(page, page.getByRole("button", { name: "Copy the invite" }));
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Copy the invite" })).toHaveText("Copied");
  await tabTo(page, page.getByRole("button", { name: "Add a friend's file…" }));
  await page.keyboard.press("Enter");
  await expect(who.getByText("Mara", { exact: true })).toBeVisible();
  await tabTo(page, page.getByRole("button", { name: "Remove Bridge" }));
  await page.keyboard.press("Enter");
  await expect(who.getByText("Bridge", { exact: true })).toHaveCount(0);
  await tabTo(page, page.getByRole("radio", { name: /On archipelago\.gg/ }));
  await page.keyboard.press("Space");
  await tabTo(page, page.getByRole("button", { name: "Start the game" }));
  await page.keyboard.press("Enter");
  const allow = page.getByRole("button", { name: "Allow and continue" });
  await expect(allow).toBeVisible();
  await tabTo(page, allow);
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByRole("button", { name: "Copy the link" }));
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Copy the link" })).toHaveText("Copied");
  const launch = page.getByRole("button", { name: "Launch game" });
  await expect(launch).toBeEnabled();
  await tabTo(page, launch);
  await page.keyboard.press("Enter");
  const open = page.getByRole("button", { name: "Open the tracker" });
  await expect(open).toBeEnabled();
  await tabTo(page, open);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: /of 194 checks/ })).toBeVisible();
});

// friends: a friend whose file is gone stops the start; its fix goes back to Invite, where they are added again.
test("play with friends, a missing friend's file back to Invite and started again", async ({ page }) => {
  await page.goto("/?screen=inviting&scenario=friendsMissing&delay=20");
  const who = page.getByRole("region", { name: "Who's in" });
  await expect(who.getByText("Their file is missing from this computer.")).toBeVisible();
  await tabTo(page, page.getByRole("button", { name: "Start the game" }));
  await page.keyboard.press("Enter");
  const back = page.getByRole("button", { name: "Back to your friends" });
  await expect(back).toBeVisible();
  await tabTo(page, back);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Invite your friends" })).toBeVisible();
  await tabTo(page, page.getByRole("button", { name: "Remove Sam" }));
  await page.keyboard.press("Enter");
  await expect(who.getByText("Sam", { exact: true })).toHaveCount(0);
  // The radio group takes one Tab stop, on the chosen option; an arrow moves to the other.
  await tabTo(page, page.getByRole("radio", { name: /On archipelago\.gg/ }));
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("radio", { name: /On this computer/ })).toBeChecked();
  await tabTo(page, page.getByRole("button", { name: "Start the game" }));
  await page.keyboard.press("Enter");
  const allow = page.getByRole("button", { name: "Allow and continue" });
  await expect(allow).toBeVisible();
  await tabTo(page, allow);
  await page.keyboard.press("Enter");
  const files = page.getByRole("region", { name: "Files for your friends" });
  await expect(files.getByText("The file for Mara")).toBeVisible();
  await tabTo(page, files.getByRole("button", { name: "Show in folder" }));
});

// runfix-setup: a PC game's setup screen with no game of it: Remove setup, then Play by myself, by keyboard alone.
test("remove a PC game's setup, then play it by myself", async ({ page }) => {
  await page.goto("/?screen=recipe&scenario=recipeReady&delay=20");
  await tabTo(page, page.getByRole("button", { name: "Remove setup…" }));
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByRole("button", { name: "Remove setup", exact: true }));
  await page.keyboard.press("Enter");
  await expect(page.getByText("The game folder matches how it was before setup.")).toBeVisible();
  await tabTo(page, page.getByRole("button", { name: "Play by myself" }));
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "How do you want to play Stardew Valley?" })).toBeVisible();
});

// runs: switch between the two pages, then open a run's details, rename it and close it, all by keyboard.
test("runs: switch pages, then a run's details, rename and close", async ({ page }) => {
  await page.goto("/?screen=home&scenario=runsAll&delay=20");
  const games = page.getByRole("button", { name: "Games", exact: true });
  const runs = page.getByRole("button", { name: "Runs", exact: true });
  await tabTo(page, games);
  await page.keyboard.press("Enter");
  await expect(games).toBeFocused();
  await expect(games).toHaveAttribute("aria-current", "page");
  await page.keyboard.press("Shift+Tab");
  await expect(runs).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Your runs" })).toBeVisible();
  await expect(runs).toHaveAttribute("aria-current", "page");

  await tabTo(page, page.getByRole("button", { name: "Continue Rainy Day Run" }));
  await page.keyboard.press("Shift+Tab");
  const details = page.getByRole("button", { name: "Details for Rainy Day Run" });
  await expect(details).toBeFocused();
  await page.keyboard.press("Enter");
  const drawer = page.getByRole("dialog", { name: "Rainy Day Run" });
  await expect(drawer).toBeVisible();
  await tabTo(page, page.getByRole("button", { name: "Rename", exact: true }));
  await page.keyboard.press("Enter");
  await expect(page.getByRole("textbox", { name: "Name for Rainy Day Run" })).toBeFocused();
  await page.keyboard.type(" Two");
  await page.keyboard.press("Escape");   // leaves the field only: the drawer stays open
  await expect(drawer).toBeVisible();
  await expect(page.getByRole("button", { name: "Rename", exact: true })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(drawer).toBeHidden();
  await expect(details).toBeFocused();
});

// runs: delete a run by keyboard. Escape closes the confirmation box only, and the next row takes focus after the delete.
test("runs: delete a run by keyboard", async ({ page }) => {
  await page.goto("/?screen=runs&scenario=runsAll&delay=20");
  await tabTo(page, page.getByRole("button", { name: "Details for Calm River" }));
  await page.keyboard.press("Enter");
  const drawer = page.getByRole("dialog", { name: "Calm River" });
  await expect(drawer).toBeVisible();
  await tabTo(page, page.getByRole("button", { name: "Delete run…" }));
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Keep it" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("alertdialog")).toBeHidden();
  await expect(drawer).toBeVisible();
  await expect(page.getByRole("button", { name: "Delete run…" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Keep it" })).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(page.getByRole("button", { name: "Delete run", exact: true })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Details for Calm River" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Details for Misty Pebble" })).toBeFocused();
});

// runs-sort: the tabs row in order, then the first row. Escape empties the search box, and Clear search gives focus back to it.
test("runs: tabs, search, sort, New run and the first row by keyboard", async ({ page }) => {
  await page.goto("/?screen=runs&scenario=runsAll&delay=20");
  const search = page.getByRole("searchbox", { name: "Search runs" });
  await tabTo(page, page.getByRole("radio", { name: "Active 6" }));
  await tabTo(page, search, 1);
  await tabTo(page, page.getByRole("combobox", { name: "Sort", exact: true }), 1);
  await page.keyboard.type("Name");   // a closed native select picks by typing
  await expect(page.locator(".run").first()).toContainText("Calm River");
  await tabTo(page, page.getByRole("button", { name: "New run" }), 1);
  await tabTo(page, page.getByRole("button", { name: "Details for Calm River" }), 1);
  await search.focus();
  await page.keyboard.type("calm");
  await expect(page.locator(".run")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(search).toHaveValue("");
  await expect(page.locator(".run")).toHaveCount(6);
  await page.keyboard.type("zelda");
  await tabTo(page, page.getByRole("button", { name: "Clear search" }), 3);
  await page.keyboard.press("Enter");
  await expect(search).toBeFocused();
  await expect(search).toHaveValue("");
});

// live: the tracker, out to Runs and back with the keyboard, by the live row and then by the header button.
test("live: back to Runs, the live row opens the tracker", async ({ page }) => {
  await page.goto("/?screen=runs&scenario=runsLive&delay=20");
  await tabTo(page, page.getByRole("button", { name: "Open tracker for Sleepy Lantern" }), 60);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Runs and games" })).toBeVisible();
  await tabTo(page, page.getByRole("button", { name: "Runs and games" }), 60);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Your runs" })).toBeVisible();
  await tabTo(page, page.getByRole("button", { name: "Runs", exact: true }), 60);
  await tabTo(page, page.getByRole("button", { name: "Open tracker for Sleepy Lantern" }), 60);
  await page.keyboard.press("Enter");
  await expect(page.locator(".sidebar .pair-tracker")).toBeFocused();
});

test("live: back to Games, the header button opens the tracker", async ({ page }) => {
  await page.goto("/?screen=games&scenario=runsLive&delay=20");
  await tabTo(page, page.locator("header .live"), 60);
  await page.keyboard.press("Enter");
  // The tracker's Runs and games returns to the page the player left, which is Games here.
  await tabTo(page, page.getByRole("button", { name: "Runs and games" }), 60);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Your games" })).toBeVisible();
  await tabTo(page, page.locator("header .live"), 60);
  await page.keyboard.press("Enter");
  await expect(page.locator(".sidebar .pair-tracker")).toBeFocused();
});

// live: a join that would leave the connection asks first; Escape answers Stay, so the join form stays and nothing changes.
test("live: Escape on the leave question keeps the connection and the join form", async ({ page }) => {
  await page.goto("/?screen=runs&scenario=runsLive&delay=20");
  await openAdvanced(page, "Join by address");
  await expect(page.getByLabel("Room link")).toBeFocused();
  await page.keyboard.type("localhost:38281");
  await page.keyboard.press("Enter");
  await page.getByLabel("Your player name").fill("Bridge");
  await tabTo(page, page.getByRole("button", { name: "Join" }));
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog")).toBeVisible();
  await expect(page.getByRole("button", { name: "Stay" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toBeHidden();
  await expect(page.getByLabel("Your player name")).toBeVisible();
  await expect(page.getByRole("button", { name: "Join" })).toBeVisible();
  const session = await page.evaluate(() => (globalThis as any).pallagoFake.session);
  expect(session.status.kind).toBe("connected");
  expect(session.slotName).toBe("Robin");
});

// Starting may first ask "Allow and continue" for the PC set-up; answer it by keyboard once the question is on screen.
async function allowIfAsked(page: Page) {
  const allow = page.getByRole("button", { name: "Allow and continue" });
  const running = page.getByRole("heading", { level: 1, name: /is running/ });
  await expect(allow.or(running)).toBeVisible();
  if (await allow.isVisible()) {
    await tabTo(page, allow, 60);
    await page.keyboard.press("Enter");
  }
}

// Runs to a live run's Launch game and back to its tracker, with the keyboard only. Launch game opens Starting, whose
// heading takes focus; the game launches by itself, and the set-up may ask first.
test("live: Launch game from the run's details starts the game, then the tracker opens", async ({ page }) => {
  await page.goto("/?screen=runs&scenario=runsLive&delay=20");
  await tabTo(page, page.getByRole("button", { name: "Details for Sleepy Lantern" }), 60);
  await page.keyboard.press("Enter");
  const drawer = page.getByRole("dialog", { name: "Sleepy Lantern" });
  await expect(drawer).toBeVisible();
  await tabTo(page, drawer.getByRole("button", { name: "Launch game" }), 60);
  await page.keyboard.press("Enter");
  const heading = page.getByRole("heading", { level: 1 });
  await expect(heading).toBeFocused();
  await allowIfAsked(page);
  await expect(heading).toContainText("is running");
  await tabTo(page, page.getByRole("button", { name: "Open the tracker" }), 60);
  await page.keyboard.press("Enter");
  await expect(page.locator(".sidebar .pair-tracker")).toBeFocused();
});

// From the sidebar's Launch game to Starting, then Starting's Home by keyboard back to Runs, focus on the Runs switch.
test("live: the sidebar's Launch game opens Starting, and Home returns to Runs", async ({ page }) => {
  await page.goto("/?screen=runs&scenario=runsLive&delay=20");
  await tabTo(page, page.getByRole("button", { name: "Open tracker for Sleepy Lantern" }), 60);
  await page.keyboard.press("Enter");
  const launch = page.locator(".sidebar .launch");
  await tabTo(page, launch, 60);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { level: 1 })).toBeFocused();
  await allowIfAsked(page);
  await expect(page.getByRole("heading", { level: 1 })).toContainText("is running");
  await tabTo(page, page.getByRole("button", { name: "Home", exact: true }), 60);
  await page.keyboard.press("Enter");
  await expect(page.locator(".pages [aria-current='page']")).toBeFocused();
});
