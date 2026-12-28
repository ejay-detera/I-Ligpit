import fs from "node:fs";
import path from "node:path";
import { test, expect, Page } from "@playwright/test";
import {
  launchQaApp,
  makeMinimalPdf,
  QA_LIBRARY,
  QA_WATCHED,
  QaSession,
  resetQaEnvironment,
  shot,
} from "./helpers";

const NAME = "IT-301_lecture.pdf";
const original = path.join(QA_WATCHED, NAME);
const sorted = path.join(QA_LIBRARY, "School", NAME);

async function dropAndWaitForSort() {
  fs.writeFileSync(original, makeMinimalPdf("IT-301 lecture syllabus restore check"));
  await expect.poll(() => fs.existsSync(sorted), { timeout: 20_000 }).toBe(true);
}

async function scanNow(page: Page) {
  await page.getByRole("button", { name: "Activity", exact: true }).click();
  await page.getByRole("button", { name: "Scan now" }).click();
  await expect(page.locator("#scan-modal-title")).toContainText(/Scan finished/i, { timeout: 25_000 });
  await page.keyboard.press("Escape");
}

async function expectStaysPut(page: Page, label: string) {
  await page.waitForTimeout(5_000);
  expect.soft(fs.existsSync(original), `${label}: live watcher leaves file in place`).toBe(true);
  await scanNow(page);
  expect.soft(fs.existsSync(original), `${label}: Scan now leaves file in place`).toBe(true);
}

test.describe("Restored files stay where the user put them", () => {
  let app: QaSession;

  test.beforeEach(async () => {
    resetQaEnvironment({ tutorial_completed: true, first_run_completed: true, dry_run: false });
    app = await launchQaApp();
    await dropAndWaitForSort();
  });

  test.afterEach(async () => {
    await app?.close();
  });

  test("Undo", async () => {
    const page = app.mainPage;
    await page.locator(".activity-row", { hasText: NAME }).getByRole("button", { name: "Undo" }).click();
    await expect.poll(() => fs.existsSync(original)).toBe(true);
    await expect.soft(
      page.locator(".activity-row.is-undo-event", { hasText: `Undid: ${NAME}` }),
    ).toBeVisible();
    await expectStaysPut(page, "Undo");
  });

  test("manual cut and paste back", async () => {
    fs.renameSync(sorted, original);
    await shot(app.mainPage, "40-manual-restore");
    await expectStaysPut(app.mainPage, "Manual restore");
    await expect.soft(
      app.mainPage.locator(".activity-row:not(.is-undo-event)", { hasText: NAME }).locator(".is-undone"),
    ).toBeVisible();
    await expect.soft(
      app.mainPage.locator(".activity-row.is-undo-event", { hasText: `Undid: ${NAME}` }),
    ).toBeVisible();
  });

  test("Reverse all", async () => {
    const page = app.mainPage;
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await page.getByRole("button", { name: "Restore all files" }).click();
    await expect(page.locator("#reverse-all-title")).toBeVisible();
    await page.locator(".scan-modal-actions button").last().click();
    await expect.poll(() => fs.existsSync(original)).toBe(true);
    await page.getByRole("button", { name: "Activity", exact: true }).click();
    await page.getByRole("button", { name: "Resume sorting" }).first().click();
    await expect.soft(
      page.locator(".activity-row.is-undo-event", { hasText: `Undid: ${NAME}` }),
    ).toBeVisible();
    await expectStaysPut(page, "Reverse all");
  });
});
