// The main path speaks of games, not Archipelago's machinery: no player files, YAMLs, rooms, slots, seeds or patches.
import { expect, test, type Page } from "@playwright/test";
import { invitePaste, soloStart, states } from "./states";

// finished-rom: ".yaml" as a file extension is allowed: the player looks for that file in their file manager.
const BANNED = /\b(player files?|(?<!\.)yaml|rooms?|slots?|seeds?|patch(es)?|hosts?|hosting)\b/i;

/**
 * The visible words of the screen: main with every details (open or closed) and menu removed. The Let me choose
 * card (.choose) is left out too: its option names are the game's own settings, not pallago's words.
 */
async function screenWords(page: Page) {
  return page.evaluate(() => {
    const main = document.querySelector("main")!.cloneNode(true) as HTMLElement;
    main.querySelectorAll("details, [role=menu], .choose").forEach((el) => el.remove());
    // friends: a link the player copies is the site's own address (its path says "room"), not pallago's words. It
    // is cut out of each text node on its own, so a word in the next element can't be swallowed with it.
    const walker = document.createTreeWalker(main, NodeFilter.SHOW_TEXT);
    const parts: string[] = [];
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      parts.push((node.textContent ?? "").replace(/https?:\/\/\S+/g, ""));
    }
    return parts.join(" ");
  });
}

async function expectPlainWords(page: Page) {
  const text = await screenWords(page);
  const found = BANNED.exec(text);
  const near = found ? text.slice(Math.max(0, found.index - 40), found.index + found[0].length + 40) : "";
  expect(found, `"${found?.[0]}" is on screen, near: "${near}"`).toBeNull();
}

async function open(page: Page, query: string) {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?${query}&delay=20`);
  await expect(page.locator(".window")).toBeVisible();
}

test("the first screen says no Archipelago machinery words", async ({ page }) => {
  await open(page, "screen=home");
  await expect(page.getByRole("heading", { name: "Your games" })).toBeVisible();
  await expectPlainWords(page);
});

test("the first screen with remembered games says no machinery words", async ({ page }) => {
  await open(page, "screen=home&scenario=games");
  await expect(page.getByRole("heading", { name: "Your runs" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Continue Sleepy Lantern" })).toBeVisible();
  await expectPlainWords(page);
});

test("the first screen's drawer says no machinery words", async ({ page }) => {
  await open(page, "screen=home&scenario=libraryPlay");
  await page.locator(".game-card", { hasText: "Pokemon Emerald" }).first().click();
  await expect(page.getByRole("button", { name: "Play by myself" })).toBeVisible();
  await expectPlainWords(page);
});

test("the pick step says no machinery words", async ({ page }) => {
  await open(page, "screen=noLink");
  await expect(page.getByRole("heading", { name: "Which game do you want to play?" })).toBeVisible();
  await expectPlainWords(page);
});

test("the settings step says no machinery words, with Recommended and with Let me choose", async ({ page }) => {
  await open(page, "screen=solo");
  await expect(page.getByLabel("Your name in the game")).toBeVisible();
  await expectPlainWords(page);
  await page.locator("label.opt", { hasText: "Let me choose" }).click();
  await expect(page.locator(".choose .option").first()).toBeVisible();
  await expectPlainWords(page);
});

test("the Play step says no machinery words while it runs, at the allow question, and when done", async ({ page }) => {
  await open(page, "screen=home&hold=shuffle");
  await soloStart(page);
  await expect(page.getByRole("img", { name: "In progress" })).toBeVisible();
  await expectPlainWords(page);
  await expect(page.locator(".title-bar > span")).toHaveText("pallago");

  await open(page, "screen=home");
  await soloStart(page);
  await expect(page.getByRole("button", { name: "Allow and continue" })).toBeVisible();
  await expectPlainWords(page);

  await page.getByRole("button", { name: "Allow and continue" }).click();
  await expect(page.getByRole("button", { name: "Launch game" })).toBeVisible();
  await expectPlainWords(page);
  await page.getByRole("button", { name: "Launch game" }).click();
  await expect(page.getByRole("button", { name: "Open the tracker" })).toBeEnabled();
  await expectPlainWords(page);
  await expect(page.locator(".title-bar > span")).toHaveText("pallago");
});

test("Remove setup opens the PC game's setup screen", async ({ page }) => {
  await open(page, "screen=home");
  await soloStart(page);
  await page.getByRole("button", { name: "Allow and continue" }).click();
  await expect(page.getByRole("button", { name: "Launch game" })).toBeVisible();
  await page.getByText("Details (the Archipelago words for this)").click();
  await page.getByRole("button", { name: "Remove setup…" }).click();
  await expect(page.getByRole("heading", { name: "Stardew Valley", level: 1 })).toBeVisible();
});

test("a failed launch offers Try again once, not Launch game as well", async ({ page }) => {
  await open(page, "screen=home&scenario=startLaunchFails");
  await soloStart(page);
  await page.getByRole("button", { name: "Allow and continue" }).click();
  await page.getByRole("button", { name: "Launch game" }).click();
  await expect(page.getByRole("button", { name: "Try again" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Launch game" })).toHaveCount(0);
});

test("the tracker's title names the game, not the address", async ({ page }) => {
  await open(page, "screen=tracker");
  await expect(page.getByRole("heading", { name: /of 194 checks/ })).toBeVisible();
  await expect(page.locator(".title-bar > span")).toHaveText("Pokemon Emerald");
  await expect(page.locator(".title-bar > span")).not.toContainText(":");
});

test("Pokemon Emerald, picked to done, says no machinery words", async ({ page }) => {
  await open(page, "screen=home&scenario=library");
  await page.locator(".game-card", { hasText: "Pokemon Emerald" }).first().click();
  await page.getByRole("button", { name: "Play by myself" }).click();
  await page.getByLabel("Your name in the game").fill("Ash");
  await page.getByRole("button", { name: "Start playing" }).click();
  await page.getByRole("button", { name: "Launch game" }).click();
  await expect(page.getByRole("button", { name: "Open the tracker" })).toBeEnabled();
  await expectPlainWords(page);
  await expect(page.locator(".title-bar > span")).toHaveText("pallago");
});

// invited: every state of "I was invited", the file for a friend, and a joined game on Runs.
// runs: every state of the Runs page.
for (const state of states.filter((s) => /^(invited|no-link|continue-gone|runs|games-live|games-reconnecting|leave-run)/.test(s.name))) {
  test(`${state.name} says no machinery words`, async ({ page }) => {
    await open(page, state.query);
    await state.reach?.(page);
    await expectPlainWords(page);
  });
}

test("a joined game asking for the friend's file says no machinery words", async ({ page }) => {
  await open(page, "screen=invited");
  await invitePaste(page);
  await page.getByRole("radio", { name: /Mara/ }).check();
  await page.getByRole("button", { name: "Join" }).click();
  await page.getByRole("button", { name: "Choose the file…" }).click();
  await page.getByRole("button", { name: "Launch game" }).click();
  await expect(page.getByRole("button", { name: "Open the tracker" })).toBeEnabled();
  await expectPlainWords(page);
});

// friends: every state of Play with friends.
for (const state of states.filter((s) => /^friends-/.test(s.name))) {
  test(`${state.name} says no machinery words`, async ({ page }) => {
    await open(page, state.query);
    await state.reach?.(page);
    await expectPlainWords(page);
  });
}
