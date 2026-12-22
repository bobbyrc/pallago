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

// Opened from a live run's row at the smallest window: the status card stays in the window, the back button stays on
// one line, and no part of the sidebar sits on another.
for (const titleBar of ["on", "off"] as const) {
  test(`the tracker opened from a live row fits at 860x560 (title bar ${titleBar})`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.setViewportSize({ width: 860, height: 560 });
    await page.goto(`/?screen=runs&scenario=runsLiveLong${titleBar === "off" ? "&titleBar=off" : ""}&delay=20`);
    await page.getByRole("button", { name: /^Open tracker for W/ }).click();
    await expect(page.locator(".sidebar .status")).toBeVisible();
    const found = await page.evaluate(() => {
      const kids = [...document.querySelectorAll(".sidebar > *")].map((el) => ({ name: el.className, box: el.getBoundingClientRect() }));
      const apart = (a: DOMRect, b: DOMRect) => a.right <= b.left || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top;
      const overlaps = kids.flatMap((a, i) => kids.slice(i + 1).filter((b) => !apart(a.box, b.box)).map((b) => `${a.name} / ${b.name}`));
      const home = document.querySelector(".sidebar .home")!;
      const line = parseFloat(getComputedStyle(home).lineHeight) || 18;
      return {
        overlaps,
        statusInside: document.querySelector(".sidebar .status")!.getBoundingClientRect().bottom <= window.innerHeight + 0.5,
        homeOneLine: home.getBoundingClientRect().height <= Math.max(line * 1.6, 40),
      };
    });
    expect(found.overlaps).toEqual([]);
    expect(found.statusInside).toBe(true);
    expect(found.homeOneLine).toBe(true);
  });
}

// With a live run whose game is closed, the sidebar also holds Launch game: its status card still fits the window, and
// Launch game and Disconnect each sit on one line inside it, apart from each other.
for (const scenario of ["runsLive", "runsLiveLong"] as const) {
  test(`the sidebar's Launch game fits at 860x560 (${scenario}, title bar on)`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.setViewportSize({ width: 860, height: 560 });
    await page.goto(`/?screen=runs&scenario=${scenario}&delay=20`);
    const name = scenario === "runsLive" ? "Open tracker for Sleepy Lantern" : /^Open tracker for W/;
    await page.getByRole("button", { name }).click();
    await expect(page.locator(".sidebar .launch")).toBeVisible();
    const found = await page.evaluate(() => {
      const kids = [...document.querySelectorAll(".sidebar > *")].map((el) => ({ name: el.className, box: el.getBoundingClientRect() }));
      const apart = (a: DOMRect, b: DOMRect) => a.right <= b.left || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top;
      const overlaps = kids.flatMap((a, i) => kids.slice(i + 1).filter((b) => !apart(a.box, b.box)).map((b) => `${a.name} / ${b.name}`));
      const status = document.querySelector(".sidebar .status")!.getBoundingClientRect();
      const inside = (el: Element) => {
        const r = el.getBoundingClientRect();
        return r.left >= status.left - 0.5 && r.right <= status.right + 0.5 && r.top >= status.top - 0.5 && r.bottom <= status.bottom + 0.5;
      };
      const oneLine = (el: Element) => {
        const line = parseFloat(getComputedStyle(el).lineHeight) || 18;
        return el.getBoundingClientRect().height <= Math.max(line * 1.6, 40);
      };
      const launch = document.querySelector(".sidebar .launch")!;
      const disconnect = document.querySelector(".sidebar .disconnect")!;
      return {
        overlaps,
        statusInside: status.bottom <= window.innerHeight + 0.5,
        launchOneLine: oneLine(launch),
        disconnectOneLine: oneLine(disconnect),
        launchInStatus: inside(launch),
        disconnectInStatus: inside(disconnect),
        launchApart: apart(launch.getBoundingClientRect(), disconnect.getBoundingClientRect()),
        launchHeight: launch.getBoundingClientRect().height,
        spacer: document.querySelector(".sidebar .spacer")!.getBoundingClientRect().height,
        statusBottomInSidebar: status.bottom <= document.querySelector(".sidebar")!.getBoundingClientRect().bottom,
      };
    });
    expect(found.overlaps).toEqual([]);
    expect(found.statusInside).toBe(true);
    expect(found.launchOneLine).toBe(true);
    expect(found.disconnectOneLine).toBe(true);
    expect(found.launchInStatus).toBe(true);
    expect(found.disconnectInStatus).toBe(true);
    expect(found.launchApart).toBe(true);
    expect(found.launchHeight).toBeGreaterThanOrEqual(24);
    expect(found.spacer).toBeGreaterThanOrEqual(16);
    expect(found.statusBottomInSidebar).toBe(true);
  });
}
