// Screenshots of every screen and state in light and dark, each checked with axe.
// Plain test runs write screenshots to the per-test test-results/ folder; only `npm run screenshots` updates screenshots/.
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { states } from "./states";

for (const appearance of ["light", "dark"] as const) {
  for (const state of states) {
    test(`${state.name} (${appearance})`, async ({ page }, testInfo) => {
      await page.emulateMedia({ colorScheme: appearance, reducedMotion: "reduce" });
      await page.goto(`/?${state.query}&appearance=${appearance}&delay=20`);
      await expect(page.locator(".window")).toBeVisible();
      await state.reach?.(page);
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.mouse.move(0, 0);   // polish: no hover state left on the last control clicked
      const file = `${state.name}-${appearance}.png`;
      const path = process.env.npm_lifecycle_event === "screenshots" ? `screenshots/${file}` : testInfo.outputPath(file);
      await page.screenshot({ path, animations: "disabled" });
      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(" ")}`)).toEqual([]);
    });
  }
}
