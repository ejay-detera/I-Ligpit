import { test, expect } from "@playwright/test";
import { launchQaApp, QaSession, resetQaEnvironment } from "./helpers";

test.describe("Collapsible panels and Iggy fit", () => {
  let app: QaSession | null = null;

  test.afterEach(async () => {
    await app?.close();
    app = null;
  });

  test("Iggy fits inside right rail and collapsed states persist across relaunch", async () => {
    resetQaEnvironment({ tutorial_completed: true, first_run_completed: true, dry_run: false });
    app = await launchQaApp();
    let page = app.mainPage;
    await page.setViewportSize({ width: 1160, height: 640 });
    await page.waitForTimeout(200);
    await expect(page.locator(".hero-dest")).toContainText(/Sorting into:\s*library/i);
    await expect(page.locator(".hero-dest").getByRole("button", { name: "Change" })).toBeVisible();

    const railBox = await page.locator(".rail").boundingBox();
    const iggyBox = await page.locator(".rail-iggy-wrap").boundingBox();
    expect(railBox).not.toBeNull();
    expect(iggyBox).not.toBeNull();
    expect(iggyBox!.x).toBeGreaterThanOrEqual(railBox!.x);
    expect(iggyBox!.y).toBeGreaterThanOrEqual(railBox!.y);
    expect(iggyBox!.x + iggyBox!.width).toBeLessThanOrEqual(railBox!.x + railBox!.width);
    expect(iggyBox!.y + iggyBox!.height).toBeLessThanOrEqual(railBox!.y + railBox!.height);

    const brandCheck = await page.evaluate(() => {
      const text = document.querySelector(".brand-text");
      const pill = document.querySelector(".beta-pill");
      const toggle = document.querySelector(".sidebar-toggle");
      if (!text || !pill || !toggle) return null;
      const range = document.createRange();
      range.selectNodeContents(text);
      return {
        lines: range.getClientRects().length,
        pillRight: pill.getBoundingClientRect().right,
        toggleLeft: toggle.getBoundingClientRect().left,
      };
    });
    expect(brandCheck).not.toBeNull();
    expect(brandCheck!.lines).toBe(1);
    expect(brandCheck!.pillRight).toBeLessThanOrEqual(brandCheck!.toggleLeft);

    await page.getByRole("button", { name: "Collapse navigation sidebar" }).click();
    await page.getByRole("button", { name: "Collapse status panel" }).click();
    await expect(page.locator(".app-shell")).toHaveClass(/sidebar-collapsed/);
    await expect(page.locator(".app-shell")).toHaveClass(/rail-collapsed/);

    await app.close();
    app = await launchQaApp();
    page = app.mainPage;
    await expect(page.locator(".app-shell")).toHaveClass(/sidebar-collapsed/);
    await expect(page.locator(".app-shell")).toHaveClass(/rail-collapsed/);

    await page.getByRole("button", { name: "Expand navigation sidebar" }).click();
    await page.getByRole("button", { name: "Expand status panel" }).click();
    await expect(page.locator(".app-shell")).not.toHaveClass(/sidebar-collapsed/);
    await expect(page.locator(".app-shell")).not.toHaveClass(/rail-collapsed/);

    await page.setViewportSize({ width: 960, height: 640 });
    const narrowRailDisplay = await page.locator(".rail").evaluate((el) => getComputedStyle(el).display);
    expect(narrowRailDisplay).toBe("none");
  });
});
