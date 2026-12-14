// twitch-screen: every Twitch fake scenario has a screen state, no secret reaches the screen, and Twitch's
// longest texts (45-character question, 25-character answers) fit the smallest windows without overflow.
import { expect, test } from "@playwright/test";
import { TWITCH_SCENARIOS } from "../src/lib/fake/fake";
import type { TwitchView } from "../src/lib/api";
import { states } from "./states";

test("every Twitch scenario has a screen state", () => {
  const covered = states.filter((s) => s.query.startsWith("screen=twitch&")).map((s) => new URLSearchParams(s.query).get("scenario"));
  expect(covered.sort()).toEqual([...TWITCH_SCENARIOS].sort());
});

test("no token, device code or Authorization value reaches the Twitch screen", async ({ page }) => {
  for (const scenario of TWITCH_SCENARIOS) {
    await page.goto(`/?screen=twitch&scenario=${scenario}&delay=20`);
    await expect(page.getByRole("heading", { name: "Twitch" })).toBeVisible();
    const html = await page.locator(".window").evaluate((el) => el.outerHTML);
    for (const secret of [/token/i, /device_?code/i, /authorization/i, /bearer/i, /oauth:/i]) {
      expect(html, `${scenario}: ${secret}`).not.toMatch(secret);
    }
  }
});

const QUESTION = "Which of my friends sends me the Hookshot now";   // 45 characters
const ANSWERS = ["Wwwwwwwwwwwwwwwwwwwwwwwww", "A very long player name 1", "Mara the Magnificent Ones", "My own game"];
const longView = (): TwitchView => ({
  account: { kind: "connected", login: "wwwwwwwwwwwwwwwwwwwwwwwww", displayName: "Wwwwwwwwwwwwwwwwwwwwwwwww", canPredict: true, needsReconnect: false },
  accountError: null,
  questions: (["keyItemSoon", "nextCheck", "whoSends", "pace", "unstuck"] as const).map((question) => ({
    question, title: QUESTION, description: "Settled by who sends your next key item, from any world in the room.",
    canStart: false, whyNot: "Needs 1 to 9 other players in the room.", auto: true,
  })),
  settings: { windowSeconds: 300, gapSeconds: 1800, checkCount: 30 },
  paused: true,
  now: { question: "whoSends", title: QUESTION, outcomes: [...ANSWERS, ...Array.from({ length: 6 }, (_, i) => `Wwwwwwwwwwwwwwwwwwwwwwww${i}`)], phase: "counting",
    progress: "Waiting for your next key item, 29 minutes left before it is cancelled" },
  recent: Array.from({ length: 10 }, (_, i) => ({ question: "whoSends" as const, title: QUESTION, result: i % 2 ? ANSWERS[0] : "Cancelled: a check happened while the room was gone" })),
  notice: "Another prediction is already running.",
});

for (const [width, height] of [[900, 620], [860, 560]]) {
  test(`long Twitch texts fit at ${width}x${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await page.goto("/?screen=twitch&scenario=twitchConnected&delay=20");
    await expect(page.getByRole("heading", { name: "Questions" })).toBeVisible();
    await page.evaluate((view) => (globalThis as unknown as { pallagoFake: { emit(e: unknown): void } }).pallagoFake.emit({ kind: "twitch", value: view }), longView());
    await expect(page.getByText(QUESTION).first()).toBeVisible();
    await expect(page.getByText(ANSWERS[0]).first()).toBeVisible();
    // Every element inside the card stays within the card, and nothing scrolls sideways.
    const overflow = await page.evaluate(() => {
      const card = document.querySelector(".twitch")!.getBoundingClientRect();
      const out = [...document.querySelectorAll(".twitch *")].filter((el) => {
        const r = el.getBoundingClientRect();
        return r.width > 0 && (r.left < card.left - 0.5 || r.right > card.right + 0.5 || el.scrollWidth > el.clientWidth + 1);
      }).map((el) => `${el.tagName}.${el.className}: ${el.textContent?.slice(0, 40)}`);
      const page = document.documentElement.scrollWidth > document.documentElement.clientWidth;
      return { out, page };
    });
    expect(overflow.out).toEqual([]);
    expect(overflow.page).toBe(false);
  });
}

test("a setting out of range shows the value the core saved", async ({ page }) => {
  await page.goto("/?screen=twitch&scenario=twitchConnected&delay=20");
  const window = page.getByLabel("Seconds viewers have to bet (30 to 300)");
  await window.fill("5");
  await window.press("Enter");
  await expect(window).toHaveValue("30");
});

test("Reconnect signs in again to ask for the new permissions", async ({ page }) => {
  await page.goto("/?screen=twitch&scenario=twitchNeedsReconnect&delay=200");
  await page.getByRole("button", { name: "Reconnect to grant new permissions" }).click();
  await expect(page.getByText("WDJB-MJHT")).toBeVisible();
});
