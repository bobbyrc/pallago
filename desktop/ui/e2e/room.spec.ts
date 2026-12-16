// polish-room: the in-room screens with the longest names, at the default and the minimum window size, and
// the "location checked" moment against the fake's own session events.
import { expect, test, type Page } from "@playwright/test";

type FakeHandle = { checkLocations(n: number): void; receiveItem(item: string, from: string, kind: string): void };
const fake = (page: Page, fn: (f: FakeHandle) => void) =>
  page.evaluate(`(${fn.toString()})(globalThis.pallagoFake)`);

const sections: [string, (p: Page) => Promise<void>][] = [
  ["Tracker", async (p) => {
    await p.getByText("All", { exact: true }).click();
    await p.locator(".region").nth(1).click();
    await expect(p.locator(".check").first()).toBeVisible();
  }],
  ["Items", async (p) => { await p.getByRole("button", { name: /^Items/ }).click(); await expect(p.getByText("PROGRESSION")).toBeVisible(); }],
  ["Hints", async (p) => { await p.getByRole("button", { name: /^Hints/ }).click(); await expect(p.getByText("FOR OTHERS")).toBeVisible(); }],
  ["Chat", async (p) => { await p.getByRole("button", { name: /^Chat/ }).click(); await expect(p.getByLabel("Message the room")).toBeVisible(); }],
];

for (const [width, height] of [[900, 620], [860, 560]]) {
  for (const appearance of ["light", "dark"]) {
    for (const [name, reach] of sections) {
      test(`${name} with long names fits at ${width}x${height} (${appearance})`, async ({ page }) => {
        await page.emulateMedia({ reducedMotion: "reduce" });
        await page.setViewportSize({ width, height });
        await page.goto(`/?screen=tracker&scenario=long&appearance=${appearance}&delay=20`);
        await reach(page);
        const found = await page.evaluate(() => {
          const win = document.documentElement;
          // Nothing spills sideways. Text that ends in an ellipsis or a clamp is cut on purpose.
          const spills = [...document.querySelectorAll(".sidebar *, section *, .activity *")].filter((el) => {
            const s = getComputedStyle(el);
            if (el.classList.contains("sr-only") || s.textOverflow === "ellipsis" || s.webkitLineClamp !== "none") return false;
            return el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 1 && s.overflowX !== "auto" && s.overflowX !== "scroll";
          }).map((el) => `${el.tagName}.${el.className}`);
          // Each sidebar row and each control label stays on one line.
          const wrapped = [...document.querySelectorAll(".sidebar .entry, .sidebar .disconnect, [role=radiogroup] label, h1, .compose button")]
            .filter((el) => { const r = el.getBoundingClientRect(); const line = parseFloat(getComputedStyle(el).lineHeight) || 18; return r.height > Math.max(line * 1.6, 40); })
            .map((el) => el.textContent?.trim());
          const status = document.querySelector(".sidebar .status")!.getBoundingClientRect();
          return { spills, wrapped, page: win.scrollWidth > win.clientWidth, statusInside: status.bottom <= win.clientHeight + 0.5 };
        });
        expect(found.spills).toEqual([]);
        expect(found.wrapped).toEqual([]);
        expect(found.page).toBe(false);
        expect(found.statusInside).toBe(true);
      });
    }
  }
}

/** Counts every particle element ever added to the page. */
const countParticles = (page: Page) => page.evaluate(() => {
  (globalThis as any).particlesSeen = 0;
  new MutationObserver((records) => {
    for (const r of records) for (const n of r.addedNodes) if (n instanceof Element && n.classList.contains("particle")) (globalThis as any).particlesSeen++;
  }).observe(document.body, { childList: true, subtree: true });
});
const seen = (page: Page) => page.evaluate(() => (globalThis as any).particlesSeen as number);

const openPetalburg = async (page: Page) => {
  await page.goto("/?screen=tracker&delay=20");
  await page.getByRole("button", { name: /^Petalburg City/ }).click();
  await expect(page.locator('[data-region="Petalburg City"] .check')).toHaveCount(3);
};

test("a checked location ticks, sparks and leaves the Available list", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await openPetalburg(page);
  await countParticles(page);
  await fake(page, (f) => f.checkLocations(1));
  await expect(page.locator('[data-region="Petalburg City"] .check.done')).toHaveCount(1);   // kept while it leaves
  await expect(page.getByRole("heading", { name: "62 of 194 checks" })).toBeVisible();
  await expect(page.locator('[data-region="Petalburg City"] .check')).toHaveCount(2);
  expect(await seen(page)).toBe(10);   // one burst: the leaving row sparks once, not again from the in-place pass
});

test("with motion off, a checked location is simply gone and nothing sparks", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await openPetalburg(page);
  await countParticles(page);
  await fake(page, (f) => f.checkLocations(1));
  await expect(page.locator('[data-region="Petalburg City"] .check')).toHaveCount(2);
  expect(await seen(page)).toBe(0);
});

test("more than five checks at once move only the counts and bars", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await openPetalburg(page);
  await countParticles(page);
  await fake(page, (f) => f.checkLocations(6));
  await expect(page.getByRole("heading", { name: "67 of 194 checks" })).toBeVisible();
  await expect(page.locator(".check.done")).toHaveCount(0);
  expect(await seen(page)).toBe(0);
});

test("a key item from the room arrives highlighted in the activity", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.goto("/?screen=tracker&delay=20");
  await expect(page.locator(".activity li")).toHaveCount(5);
  // The first screen fades out after the tracker shows; its own banner must not match the locator below.
  await expect(page.getByRole("heading", { name: "Your games" })).toHaveCount(0);
  await fake(page, (f) => f.receiveItem("Surf", "Mara", "progression"));
  await expect(page.locator(".activity li").first()).toHaveClass(/key/);
  await expect(page.locator(".activity li").first()).toHaveClass(/arrived/);
  await expect(page.locator(".banner")).toContainText("Surf");
  await expect(page.locator(".activity li.arrived")).toHaveCount(1);   // the entries already there stay as they were
});
