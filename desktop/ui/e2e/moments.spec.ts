// polish: the three moments' layer in a real browser: banners, the goal card, accessibility, and that
// "reduce motion" never creates a particle element.
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
// runfix-progress:
import { soloStart } from "./states";

const play = (page: Page, name: string) => page.evaluate((n) => (globalThis as any).pallagoFake.playMoment(n), name);

/** Counts every particle element ever added to the page. */
const countParticles = (page: Page) => page.evaluate(() => {
  (globalThis as any).particlesSeen = 0;
  new MutationObserver((records) => {
    for (const r of records) for (const n of r.addedNodes) if (n instanceof Element && n.classList.contains("particle")) (globalThis as any).particlesSeen++;
  }).observe(document.body, { childList: true, subtree: true });
});
const seen = (page: Page) => page.evaluate(() => (globalThis as any).particlesSeen as number);

for (const reducedMotion of ["reduce", "no-preference"] as const) {
  test(`moments with motion ${reducedMotion === "reduce" ? "off" : "on"}`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion });
    await page.goto("/?screen=tracker&delay=20");
    await expect(page.getByRole("heading", { name: /of 194 checks/ })).toBeVisible();
    await countParticles(page);

    await play(page, "keyItem");
    await expect(page.getByRole("status").filter({ hasText: "Surf" })).toContainText("Key item from Mara");
    await expect(page.locator(".banner")).toHaveCount(0, { timeout: 5000 });

    await play(page, "keyItems");
    await expect(page.locator(".banner")).toContainText("Surf");
    await expect(page.locator(".banner")).toContainText("4 key items", { timeout: 5000 });

    await page.getByRole("radio", { name: "All" }).focus();
    await play(page, "goal");
    const dialog = page.getByRole("dialog", { name: "Goal complete!" });
    await expect(dialog).toBeFocused();
    await expect(dialog).toContainText("194");
    const axe = await new AxeBuilder({ page }).analyze();
    expect(axe.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(" ")}`)).toEqual([]);
    await page.keyboard.press("Enter");
    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole("radio", { name: "All" })).toBeFocused();

    if (reducedMotion === "reduce") expect(await seen(page)).toBe(0);
    else {
      expect(await seen(page)).toBeGreaterThan(0);
      await expect(page.locator(".particle")).toHaveCount(0, { timeout: 8000 });   // each removes itself
    }
  });
}

// twitch-screen: the moments' layer sits above every screen, so it still shows with Twitch open over the tracker.
test("moments show while the Twitch screen is open over the tracker", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?screen=tracker&delay=20&scenario=twitchCounting");
  await page.getByRole("button", { name: "Twitch" }).click();
  await expect(page.getByText("4 of 10 checks, no key item yet")).toBeVisible();
  await play(page, "keyItem");
  await expect(page.getByRole("status").filter({ hasText: "Surf" })).toContainText("Key item from Mara");
  await play(page, "goal");
  await expect(page.getByRole("dialog", { name: "Goal complete!" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByText("4 of 10 checks, no key item yet")).toBeVisible();
});

// runfix-progress: the set-up stage's measured bar flows with motion on and is still under "reduce motion".
for (const reducedMotion of ["reduce", "no-preference"] as const) {
  test(`set-up bar with motion ${reducedMotion === "reduce" ? "off" : "on"}`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion });
    await page.goto("/?screen=home&hold=setUpCopy");
    await soloStart(page);
    await page.getByRole("button", { name: "Allow and continue" }).click();
    const fill = page.getByRole("progressbar", { name: "Copying files" }).locator(".fill.flow");
    const animation = await fill.evaluate((el) => getComputedStyle(el).animationName);
    expect(animation).toEqual(reducedMotion === "reduce" ? "none" : expect.stringContaining("flow"));
  });
}
