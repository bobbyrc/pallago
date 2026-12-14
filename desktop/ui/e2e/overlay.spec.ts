// overlay: each widget page in each registered theme, against the stand-in feed, screenshotted over a
// game-like backdrop and checked with axe. A theme's folder in src/overlay/themes/ adds its states here.
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { existsSync, readdirSync } from "node:fs";

const themesDir = new URL("../src/overlay/themes/", import.meta.url);
const themeIds = readdirSync(themesDir, { withFileTypes: true })
  .filter((d) => d.isDirectory() && existsSync(new URL(`${d.name}/index.ts`, themesDir)))
  .map((d) => d.name);

const SIZES = { cards: [440, 420], map: [640, 400], stuck: [380, 160], recap: [480, 400] } as const;

/** What each widget shows once the stand-in feed has sent its room and first items. */
const shown: Record<keyof typeof SIZES, (p: Page) => Promise<void>> = {
  cards: (p) => expect(p.getByText("Ice Trap")).toBeVisible(),
  map: (p) => expect(p.getByText(/Morph Ball/).first()).toBeVisible(),
  stuck: (p) => expect(p.getByText("Stuck for 4:12")).toBeVisible(),
  recap: (p) => expect(p.getByText("Best gift")).toBeVisible(),
};

for (const theme of themeIds) {
  for (const [widget, [width, height]] of Object.entries(SIZES) as [keyof typeof SIZES, readonly [number, number]][]) {
    test(`overlay ${theme} ${widget}`, async ({ page }, testInfo) => {
      await page.clock.setFixedTime(new Date("2026-12-13T20:00:00Z"));
      await page.setViewportSize({ width, height });
      await page.emulateMedia({ reducedMotion: "reduce" });
      await page.goto(`/overlay.html?widget=${widget}&theme=${theme}&feed=fake`);
      await shown[widget](page);
      // A stand-in for the game the widget sits on in OBS; the page itself stays transparent.
      expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe("rgba(0, 0, 0, 0)");
      await page.addStyleTag({ content: "html { background: #4a5260; }" });
      const file = `overlay-${theme}-${widget}.png`;
      const path = process.env.npm_lifecycle_event === "screenshots" ? `screenshots/${file}` : testInfo.outputPath(file);
      await page.screenshot({ path, animations: "disabled" });
      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(" ")}`)).toEqual([]);
    });
  }
}

test("the cards widget shows the default theme for an unknown theme, and Preview plays through the fake feed", async ({ page }) => {
  await page.goto("/overlay.html?widget=cards&theme=nonesuch&feed=fake&seconds=60&max=10&filler=1");
  await expect(page.getByText("Rupees (5)")).toBeVisible();
  await expect(page.getByText("Small Key")).toHaveCount(0);
  await page.evaluate(() => new BroadcastChannel("pallago-overlay-fake").postMessage({ kind: "preview" }));
  await expect(page.getByText("Small Key")).toBeVisible({ timeout: 15_000 });
});
