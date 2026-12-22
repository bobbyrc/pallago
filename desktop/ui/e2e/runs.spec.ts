// The Runs page and the first screen's header at the smallest window sizes: nothing spills sideways, no action or switch
// label wraps, and the header's buttons keep apart when the title bar is off (Windows and Linux).
import { expect, test, type Locator, type Page } from "@playwright/test";

for (const [width, height] of [[860, 560], [900, 588]]) {
  for (const appearance of ["light", "dark"] as const) {
    for (const scenario of ["runsAll", "runsLong", "runsMany", "runsLive", "runsLiveLong", "runsBig", "runsPlaying"]) {
      for (const details of [false, true]) {
        const name = `${scenario} fits at ${width}x${height} (${appearance}${details ? ", details open" : ""})`;
        test(name, async ({ page }) => {
          await page.emulateMedia({ reducedMotion: "reduce", colorScheme: appearance });
          await page.setViewportSize({ width, height });
          await page.goto(`/?screen=runs&scenario=${scenario}&appearance=${appearance}&delay=20`);
          const first = page.locator(".run").first();
          await expect(first).toBeVisible();
          if (details) {
            await first.getByRole("button", { name: /^Details for / }).click();
            await expect(page.getByRole("dialog")).toBeVisible();
          }
          const found = await page.evaluate(() => {
            // Text that ends in an ellipsis or a clamp is cut on purpose; anything else that overflows is a bug.
            const over = (el: Element) => {
              const s = getComputedStyle(el);
              if (el.classList.contains("sr-only") || s.textOverflow === "ellipsis" || s.webkitLineClamp !== "none") return false;
              if (s.overflowX === "auto" || s.overflowX === "scroll") return false;
              return el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 1;
            };
            // A control label that takes more than one line.
            const wrapped = (el: Element) => {
              const line = parseFloat(getComputedStyle(el).lineHeight) || 18;
              return el.getBoundingClientRect().height > Math.max(line * 1.6, 40);
            };
            const sideways = [document.documentElement, document.querySelector(".page"), document.querySelector(".drawer")]
              .filter((el): el is Element => el !== null && el.scrollWidth > el.clientWidth + 1)
              .map((el) => `${el.tagName}.${el.className}`);
            const spills = [...document.querySelectorAll(".run *, .drawer *")].filter(over).map((el) => `${el.tagName}.${el.className}`);
            const wraps = [...document.querySelectorAll(".act, .pages button, [role=radiogroup] label")]
              .filter(wrapped).map((el) => el.textContent?.trim());
            // Each action button stays inside its own row.
            const actsOut = [...document.querySelectorAll(".run .act")].filter((act) => {
              const row = act.closest(".run")!.getBoundingClientRect();
              return act.getBoundingClientRect().right > row.right + 0.5 || over(act);
            }).map((el) => el.textContent?.trim());
            return { sideways, spills, wraps, actsOut };
          });
          expect(found.sideways).toEqual([]);
          expect(found.spills).toEqual([]);
          expect(found.wraps).toEqual([]);
          expect(found.actsOut).toEqual([]);
        });
      }
    }
  }
}

type Box = { x: number; y: number; width: number; height: number };
const apart = (a: Box, b: Box) =>
  a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y;

// With no title bar the Advanced button floats over the header, so it must not sit on top of the header's other controls.
test("with no title bar, Advanced and I was invited stay apart on Runs", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.setViewportSize({ width: 860, height: 560 });
  await page.goto("/?screen=runs&scenario=runsAll&titleBar=off&delay=20");
  await expect(page.locator(".run").first()).toBeVisible();
  const advanced = await page.getByRole("button", { name: "Advanced" }).boundingBox();
  const invited = await page.getByRole("button", { name: "I was invited" }).boundingBox();
  expect(advanced).not.toBeNull();
  expect(invited).not.toBeNull();
  expect(apart(advanced!, invited!)).toBe(true);
});

test("with no title bar, Advanced, the search, ROM folders and I was invited stay apart on Games", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.setViewportSize({ width: 860, height: 560 });
  await page.goto("/?screen=games&titleBar=off&delay=20");
  await expect(page.getByRole("heading", { name: "Your games" })).toBeVisible();
  const boxes = [
    await page.getByRole("button", { name: "Advanced" }).boundingBox(),
    await page.getByRole("searchbox", { name: "Search games" }).boundingBox(),
    await page.getByRole("button", { name: /ROM folders/ }).boundingBox(),
    await page.getByRole("button", { name: "I was invited" }).boundingBox(),
  ];
  for (const box of boxes) expect(box).not.toBeNull();
  for (let i = 0; i < boxes.length; i++) {
    for (let j = i + 1; j < boxes.length; j++) expect(apart(boxes[i]!, boxes[j]!)).toBe(true);
  }
});

// The header at the smallest window with a live connection: each control stays in the window and apart from the others,
// the live button's text is not cut, and nothing spills sideways.
async function headerFits(page: Page, controls: Locator[]) {
  const boxes = await Promise.all(controls.map((c) => c.boundingBox()));
  for (const box of boxes) expect(box).not.toBeNull();
  for (const box of boxes) {
    expect(box!.x >= 0 && box!.y >= 0 && box!.x + box!.width <= 860 && box!.y + box!.height <= 560).toBe(true);
  }
  for (let i = 0; i < boxes.length; i++) {
    for (let j = i + 1; j < boxes.length; j++) expect(apart(boxes[i]!, boxes[j]!)).toBe(true);
  }
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);
  const live = page.locator("header .live");
  const name = await live.locator(".live-name").boundingBox();
  expect(name!.width).toBeGreaterThanOrEqual(40);
  expect(await live.locator(".live-act").evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  expect(await live.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  expect(await live.locator(".live-act").evaluate((el) => el.getBoundingClientRect().height)).toBeLessThan(30);
}

for (const titleBar of ["on", "off"] as const) {
  const bar = titleBar === "off" ? "&titleBar=off" : "";
  test(`on Games, the live button, search, ROM folders, I was invited and the switch fit at 860x560 (title bar ${titleBar})`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.setViewportSize({ width: 860, height: 560 });
    await page.goto(`/?screen=games&scenario=runsLiveLong${bar}&delay=20`);
    await expect(page.getByRole("heading", { name: "Your games" })).toBeVisible();
    const controls = [
      page.locator("header .live"),
      page.getByRole("searchbox", { name: "Search games" }),
      page.getByRole("button", { name: /ROM folders/ }),
      page.getByRole("button", { name: "I was invited" }),
      page.getByRole("button", { name: "Runs", exact: true }),
      page.getByRole("button", { name: "Games", exact: true }),
    ];
    if (titleBar === "off") controls.push(page.getByRole("button", { name: "Advanced" }));
    await headerFits(page, controls);
  });

  test(`on Runs, the live button, the switch and I was invited fit at 860x560 (title bar ${titleBar})`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.setViewportSize({ width: 860, height: 560 });
    await page.goto(`/?screen=runs&scenario=runsUnsaved${bar}&delay=20`);
    await expect(page.locator("header .live")).toBeVisible();
    const controls = [
      page.locator("header .live"),
      page.getByRole("button", { name: "Runs", exact: true }),
      page.getByRole("button", { name: "Games", exact: true }),
      page.getByRole("button", { name: "I was invited" }),
    ];
    if (titleBar === "off") controls.push(page.getByRole("button", { name: "Advanced" }));
    await headerFits(page, controls);
  });
}

// runs-sort: "Active 10, Finished 9" and "Active 9, Finished 10" are equally wide in all, so only the counts say to measure again.
test("on Runs, the tabs' highlight fits its tab when a search swaps the counts' widths", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?screen=runs&scenario=runsBig&delay=20");
  const search = page.getByRole("searchbox", { name: "Search runs" });
  await expect(search).toBeVisible();
  await page.evaluate(() => {
    const fake = (globalThis as any).pallagoFake;
    fake.savedGames = fake.savedGames.slice(0, 38).map((g: any, i: number) => ({ ...g, live: false, title: i < 19 ? `Alpha ${i}` : `Beta ${i}`, finished: i < 19 ? i >= 10 : i >= 28 }));
  });
  await page.getByRole("button", { name: "Games", exact: true }).click();
  await page.getByRole("button", { name: "Runs", exact: true }).click();
  const spare = () => page.evaluate(() => {
    const [thumb, on] = [".thumb", "label.on"].map((s) => document.querySelector(`[role=radiogroup] ${s}`)!.getBoundingClientRect().width);
    return Math.abs(thumb - on);
  });
  await search.fill("alpha");
  await expect(page.getByText("Active 10", { exact: true })).toBeVisible();
  await expect.poll(spare).toBeLessThan(1);
  await page.waitForTimeout(100);   // let the control's own resize callback pass, or it would measure for the counts below
  await search.fill("beta");
  await expect(page.getByText("Active 9", { exact: true })).toBeVisible();
  await expect(page.getByText("Finished 10", { exact: true })).toBeVisible();
  await expect.poll(spare).toBeLessThan(1);
});

// runs-sort: the tabs row at the smallest window, with big counts: in one line, in order, apart, and inside the page. Then a
// search hides the live row, so the header's button appears: the row does not move and the box keeps focus.
for (const titleBar of ["on", "off"] as const) {
  test(`the tabs, search, sort and New run fit on one row at 860x560, and stay put when the live button appears (title bar ${titleBar})`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.setViewportSize({ width: 860, height: 560 });
    await page.goto(`/?screen=runs&scenario=runsBig${titleBar === "off" ? "&titleBar=off" : ""}&delay=20`);
    const search = page.getByRole("searchbox", { name: "Search runs" });
    await expect(search).toBeVisible();
    const row = [page.getByRole("radiogroup", { name: "Show" }), search, page.locator("label.sort"), page.getByRole("button", { name: "New run" })];
    const measure = () => Promise.all(row.map(async (c) => (await c.boundingBox())!));
    const oneLine = (boxes: Box[], right = 840) => {
      const middle = (b: Box) => b.y + b.height / 2;
      for (const [i, b] of boxes.entries()) {
        expect(Math.abs(middle(b) - middle(boxes[0]))).toBeLessThan(2);
        if (i > 0) expect(b.x).toBeGreaterThanOrEqual(boxes[i - 1].x + boxes[i - 1].width + 8);
      }
      expect(boxes[3].x + boxes[3].width).toBeLessThanOrEqual(right + 0.5);
    };
    const before = await measure();
    oneLine(before);

    // The live run's row is on screen, so the header has no button; the search then hides the row.
    await expect(page.locator("header .live")).toHaveCount(0);
    await search.focus();
    await page.keyboard.type("number 1");
    await expect(page.locator("header .live")).toBeVisible();
    await expect(search).toBeFocused();
    expect(await search.boundingBox()).toEqual(before[1]);   // the counts changed too
    await search.fill("");

    // A row 60px too narrow for everything, whatever the system's fonts: the search box gives way, and nothing else does.
    const spare = before[1].x - (before[0].x + before[0].width) - 10;
    const width = 820 - spare - 60;
    await page.addStyleTag({ content: `.tabs-row { width: ${width}px; }` });
    const narrow = await measure();
    oneLine(narrow, 20 + width);
    expect(Math.abs(before[1].width - 60 - narrow[1].width)).toBeLessThan(1);
    for (const k of [0, 2, 3]) expect(narrow[k].width).toBe(before[k].width);
    expect(await page.locator(".page").evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  });
}

test("on Runs with a live connection, the header button shows only when its row is off screen", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?screen=runs&scenario=runsLive&delay=20");
  await expect(page.locator(".run").first()).toBeVisible();
  await expect(page.locator("header .live")).toHaveCount(0);
  await page.getByText("Finished 1", { exact: true }).click();
  await expect(page.locator("header .live")).toBeVisible();
  await page.getByText("Active 6", { exact: true }).click();
  await expect(page.locator("header .live")).toHaveCount(0);
});

test("on Runs with a live connection, its row is first with the session's counts", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?screen=runs&scenario=runsLive&delay=20");
  const first = page.locator(".run").first();
  await expect(first).toHaveAttribute("data-run", "r1");
  const { doneCount, totalCount } = await page.evaluate(() => (globalThis as any).pallagoFake.session);
  await expect(first).toContainText(`${doneCount} of ${totalCount}`);
});

// The press-and-drag tests: a row's progress bar and the Delete link, at the smallest window.
test.describe("runs at 860x560", () => {
  test.beforeEach(async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.setViewportSize({ width: 860, height: 560 });
    await page.goto("/?screen=runs&scenario=runsAll&delay=20");
    await expect(page.locator(".run").first()).toBeVisible();
  });

  test("a click on a row's progress bar opens that run's details", async ({ page }) => {
    const row = page.locator(".run", { hasText: "Rainy Day Run" });
    const bar = row.locator(".fill").first();
    await expect(bar).toBeVisible();
    const box = await bar.boundingBox();
    expect(box).not.toBeNull();
    await page.mouse.click(box!.x + box!.width / 2, box!.y + box!.height / 2);
    await expect(page.getByRole("dialog", { name: "Rainy Day Run" })).toBeVisible();
  });

  test("a press on Delete run… after Rename still opens the confirmation box", async ({ page }) => {
    await page.getByRole("button", { name: "Details for Rainy Day Run" }).click();
    await expect(page.getByRole("dialog", { name: "Rainy Day Run" })).toBeVisible();
    await page.getByRole("button", { name: "Rename" }).click();
    await expect(page.getByRole("textbox", { name: "Name for Rainy Day Run" })).toBeFocused();
    const del = await page.getByRole("button", { name: "Delete run…" }).boundingBox();
    expect(del).not.toBeNull();
    const x = del!.x + del!.width / 2;
    const y = del!.y + del!.height / 2;
    // The press moves focus off the name field, which saves and closes it; the release then lands on Delete run….
    await page.mouse.move(x, y);
    await page.mouse.down();
    await expect(page.getByRole("textbox", { name: "Name for Rainy Day Run" })).toBeHidden();
    await page.mouse.up();
    await expect(page.getByRole("alertdialog")).toBeVisible();
  });
});

// A run made from Games: the file dropped on the page starts a run, Stop ends its start, and Home shows the run on Runs.
// The delay keeps the start running long enough for Stop to be clicked.
test("a run made from Games lands on Runs", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?screen=games&delay=1000");
  const region = page.getByRole("region", { name: "Your games" });
  await expect(region).toBeVisible();
  const files = await page.evaluateHandle(() => {
    const data = new DataTransfer();
    data.items.add(new File(["x"], "AP_1_P1_Bridge.apemerald"));
    return data;
  });
  await region.dispatchEvent("drop", { dataTransfer: files });
  await page.getByRole("button", { name: "Stop", exact: true }).click();
  await page.getByRole("button", { name: "Home" }).click();
  await expect(page.getByRole("heading", { name: "Your runs" })).toBeVisible();
  await expect(page.getByRole("button", { name: /^Start / }).first()).toBeVisible();
});
