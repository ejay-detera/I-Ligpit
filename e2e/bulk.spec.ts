import fs from "node:fs";
import path from "node:path";
import { test, expect } from "@playwright/test";
import {
  launchQaApp,
  makeMinimalPdf,
  QA_LIBRARY,
  QA_WATCHED,
  QaSession,
  resetQaEnvironment,
} from "./helpers";

test.describe("Select all and bulk Undo", () => {
  let app: QaSession;

  test.beforeEach(async () => {
    resetQaEnvironment({ tutorial_completed: true, first_run_completed: true, dry_run: false });
    fs.writeFileSync(path.join(QA_WATCHED, "alpha_random.txt"), "alpha notes");
    fs.writeFileSync(path.join(QA_WATCHED, "beta_other.txt"), "beta notes");
    const dup1 = makeMinimalPdf("Lecture syllabus duplicate group one");
    const dup2 = makeMinimalPdf("Lecture syllabus duplicate group two");
    fs.writeFileSync(path.join(QA_WATCHED, "dup_1a.pdf"), dup1);
    fs.writeFileSync(path.join(QA_WATCHED, "dup_1b.pdf"), dup1);
    fs.writeFileSync(path.join(QA_WATCHED, "dup_2a.pdf"), dup2);
    fs.writeFileSync(path.join(QA_WATCHED, "dup_2b.pdf"), dup2);

    app = await launchQaApp();
    const page = app.mainPage;
    await page.getByRole("button", { name: "Scan now" }).click();
    await expect(page.locator("#scan-modal-title")).toContainText(/Scan finished/i, { timeout: 25_000 });
    await page.keyboard.press("Escape");
  });

  test.afterEach(async () => {
    await app?.close();
  });

  test("Needs review Select all moves across groups and toast Undo restores", async () => {
    const page = app.mainPage;
    await page.getByRole("button", { name: /Needs review/i }).click();
    await page.getByRole("checkbox", { name: /Select all 2 files needing review/i }).check();
    await page.locator(".bulk-bar").getByRole("button", { name: "Move to..." }).click();
    await page.locator(".bulk-input").fill("School");
    await page.getByRole("button", { name: "Confirm move" }).click();

    await expect.poll(() => fs.existsSync(path.join(QA_LIBRARY, "School", "alpha_random.txt"))).toBe(true);
    await expect.poll(() => fs.existsSync(path.join(QA_LIBRARY, "School", "beta_other.txt"))).toBe(true);

    const toast = page.locator(".toast-success", { hasText: /Moved 2 files to School\//i });
    await expect(toast).toBeVisible();
    await toast.getByRole("button", { name: "Undo" }).click();

    await expect.poll(() => fs.existsSync(path.join(QA_WATCHED, "alpha_random.txt"))).toBe(true);
    await expect.poll(() => fs.existsSync(path.join(QA_WATCHED, "beta_other.txt"))).toBe(true);
  });

  test("Duplicates Select all and Undo selected restores copies", async () => {
    const page = app.mainPage;
    await page.getByRole("button", { name: /Duplicates/i }).click();
    await page.getByRole("checkbox", { name: /Select all 2 duplicate copies/i }).check();
    await page.getByRole("button", { name: "Undo selected (2)" }).click();

    await expect.poll(() => fs.readdirSync(path.join(QA_LIBRARY, "_Duplicates")).length).toBe(0);
    await expect(page.locator(".toast-success", { hasText: /Undid 2 files\./i })).toBeVisible();
    expect(
      fs.existsSync(path.join(QA_WATCHED, "dup_1b.pdf")) || fs.existsSync(path.join(QA_WATCHED, "dup_1a.pdf")),
    ).toBe(true);
    expect(
      fs.existsSync(path.join(QA_WATCHED, "dup_2b.pdf")) || fs.existsSync(path.join(QA_WATCHED, "dup_2a.pdf")),
    ).toBe(true);
  });
});
