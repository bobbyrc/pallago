// Screenshots of every screen and state in light and dark, each checked with axe.
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { states } from "./states";

for (const appearance of ["light", "dark"] as const) {
  for (const state of states) {
    test(`${state.name} (${appearance})`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: appearance, reducedMotion: "reduce" });
      await page.goto(`/?${state.query}&appearance=${appearance}&delay=20`);
      await expect(page.locator(".window")).toBeVisible();
      await state.reach?.(page);
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.screenshot({ path: `screenshots/${state.name}-${appearance}.png`, animations: "disabled" });
      const results = await new AxeBuilder({ page }).analyze();
      expect(results.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(" ")}`)).toEqual([]);
    });
  }
}
