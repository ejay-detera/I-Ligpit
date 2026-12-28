import fs from "node:fs";
import path from "node:path";
import { test, expect, Page } from "@playwright/test";
import {
  holdExclusiveLock,
  launchQaApp,
  makeMinimalPdf,
  makeTinyPng,
  QA_LIBRARY,
  QA_WATCHED,
  QA_WATCHED_2,
  qaAppDataDir,
  QaSession,
  resetQaEnvironment,
  shot,
  waitForConfig,
  waitForLockReady,
} from "./helpers";

async function dismissToasts(page: Page) {
  const buttons = page.locator('.toast button[aria-label="Dismiss message"]');
  const count = await buttons.count();
  for (let i = 0; i < count; i++) {
    await buttons.first().click().catch(() => {});
  }
}

test.describe("I-Ligpit QA (real isolated Tauri WebView2)", () => {
  test("A. First-run spotlight tutorial, required guard, persistence, and Settings replay", async () => {
    resetQaEnvironment({ tutorial_completed: false, first_run_completed: false, dry_run: true });
    const app = await launchQaApp();
    try {
      const page = app.mainPage;
      await expect(page.locator("#tour-title")).toHaveText("Meet Iggy");
      await shot(page, "01-tour-welcome-dark");

      // Required tutorial has no close button and resists Esc + backdrop click
      await expect(page.locator('button[aria-label="Close tutorial"]')).toHaveCount(0);
      await page.keyboard.press("Escape");
      await expect(page.locator("#tour-title")).toHaveText("Meet Iggy");
      await page.mouse.click(10, 10);
      await expect(page.locator("#tour-title")).toHaveText("Meet Iggy");

      // Walk forward and back
      const expectedTitles = [
        "Meet Iggy",
        "What Iggy is doing",
        "Your folders",
        "Every move is listed",
        "Files that need you",
        "Add your classes",
        "Pause any time",
      ];
      for (let i = 0; i < expectedTitles.length - 1; i++) {
        await expect(page.locator("#tour-title")).toHaveText(expectedTitles[i]);
        await page.getByRole("button", { name: "Next" }).click();
      }
      await expect(page.locator("#tour-title")).toHaveText("Pause any time");
      await shot(page, "02-tour-last-wide");

      await page.getByRole("button", { name: "Back" }).click();
      await expect(page.locator("#tour-title")).toHaveText("Add your classes");
      await page.getByRole("button", { name: "Next" }).click();
      await expect(page.locator("#tour-title")).toHaveText("Pause any time");

      // Narrow viewport tour step 7 should switch target to sidebar-status
      await page.setViewportSize({ width: 960, height: 640 });
      await page.waitForTimeout(200);
      await shot(page, "03-tour-last-narrow");
      const narrowSpotBox = await page.locator(".tour-spot").boundingBox();
      expect.soft(narrowSpotBox && narrowSpotBox.x < 100, "Narrow tour targets sidebar").toBeTruthy();

      await page.setViewportSize({ width: 1160, height: 640 });
      await page.waitForTimeout(150);

      // Finish persists tutorial_completed
      await page.getByRole("button", { name: "Finish" }).click();
      await expect(page.locator("#tour-title")).toHaveCount(0);
      const saved = await waitForConfig((cfg) => cfg.tutorial_completed === true);
      expect(saved.tutorial_completed).toBe(true);

      // Replay from Settings has Close button and closes on Esc
      await page.getByRole("button", { name: "Settings" }).click();
      await expect(page.getByRole("button", { name: "View tutorial" })).toBeVisible();
      await shot(page, "04-settings-dark");
      await page.getByRole("button", { name: "View tutorial" }).click();
      await expect(page.locator("#tour-title")).toHaveText("Meet Iggy");
      await expect(page.locator('button[aria-label="Close tutorial"]')).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(page.locator("#tour-title")).toHaveCount(0);

      expect.soft(app.consoleErrors, `Console errors: ${app.consoleErrors.join("; ")}`).toEqual([]);
      expect.soft(app.pageErrors, `Page errors: ${app.pageErrors.join("; ")}`).toEqual([]);
    } finally {
      await app.close();
    }

    // Restart with tutorial_completed=true -> must NOT reopen
    const app2 = await launchQaApp();
    try {
      await expect(app2.mainPage.locator(".hero-title")).toBeVisible();
      await expect(app2.mainPage.locator("#tour-title")).toHaveCount(0);
    } finally {
      await app2.close();
    }
  });

  test("B. Happy path + edge files: dry-run, live move, Undo/conflict, bulk bar, Review, Duplicates, Rules, missing folder, popover, light/narrow", async () => {
    resetQaEnvironment({ tutorial_completed: true, first_run_completed: true, dry_run: true });

    const schoolPdf = makeMinimalPdf("IT-301 Lecture 1 algorithms and trees");
    const contentOnlyPdf = makeMinimalPdf("Midterm syllabus review notes");
    const resumePdf = makeMinimalPdf("Generic career history profile");
    const uniPdf = makeMinimalPdf("Plain document content no keywords");
    const dupContent = makeMinimalPdf("Unique duplicate test lecture handout");
    const longBase = "Lecture_Long_" + "a".repeat(120) + ".pdf";

    fs.writeFileSync(path.join(QA_WATCHED, "IT-301_Lecture1.pdf"), schoolPdf);
    fs.writeFileSync(path.join(QA_WATCHED, "document(3).pdf"), contentOnlyPdf);
    fs.writeFileSync(path.join(QA_WATCHED, "E-jay-Detera-Resume.pdf"), resumePdf);
    fs.writeFileSync(path.join(QA_WATCHED, "DEC 2026 Payout_Allowance.xlsx"), "not-real-xlsx");
    fs.writeFileSync(path.join(QA_WATCHED, "Gemini_Generated_Gif_4eu6764eu6764eu6.gif"), "GIF89a");
    fs.writeFileSync(path.join(QA_WATCHED, "Screenshot 2026-12-26 001000.png"), makeTinyPng());
    fs.writeFileSync(path.join(QA_WATCHED, "Résumé_2026.pdf"), uniPdf);
    fs.writeFileSync(path.join(QA_WATCHED, "日本語ファイル.txt"), "hello unicode");
    fs.writeFileSync(path.join(QA_WATCHED, "corrupt.pdf"), "NOT A REAL PDF %%%");
    fs.writeFileSync(path.join(QA_WATCHED, "corrupt.png"), "NOT A REAL PNG $$$");
    fs.writeFileSync(path.join(QA_WATCHED, "empty_zero.pdf"), "");
    fs.writeFileSync(path.join(QA_WATCHED, longBase), makeMinimalPdf("Long file lecture syllabus"));
    fs.writeFileSync(path.join(QA_WATCHED, "dup_lecture_A.pdf"), dupContent);
    fs.writeFileSync(path.join(QA_WATCHED, "dup_lecture_B.pdf"), dupContent);
    fs.writeFileSync(path.join(QA_WATCHED, "report.pdf"), makeMinimalPdf("Report lecture syllabus v1"));

    // Incomplete downloads must be ignored
    for (const ext of ["crdownload", "part", "tmp", "filepart", "fdmdownload"]) {
      fs.writeFileSync(path.join(QA_WATCHED, `downloading.${ext}`), "partial bytes");
    }

    // Locked file held exclusively during dry-run scan
    const lockedPath = path.join(QA_WATCHED, "locked_lecture.pdf");
    fs.writeFileSync(lockedPath, makeMinimalPdf("Locked lecture syllabus pdf"));
    const lockProc = holdExclusiveLock(lockedPath);
    await waitForLockReady(lockProc);

    let app: QaSession | null = null;
    try {
      app = await launchQaApp();
      const page = app.mainPage;

      // 1. Dry-run scan
      await expect(page.locator(".hero-title")).toHaveText("Preview mode is on");
      await shot(page, "05-activity-empty-dryrun-dark");
      await page.getByRole("button", { name: "Scan now" }).click();
      await expect(page.getByRole("heading", { name: /Scan finished/i })).toBeVisible({ timeout: 25_000 });
      await shot(page, "06-scan-summary-dryrun");
      await page.getByRole("button", { name: "Close" }).first().click().catch(() => {});
      await page.keyboard.press("Escape");

      // Nothing should have moved during dry-run
      expect(fs.existsSync(path.join(QA_WATCHED, "IT-301_Lecture1.pdf"))).toBe(true);
      expect(fs.existsSync(path.join(QA_WATCHED, "downloading.crdownload"))).toBe(true);
      expect(fs.existsSync(path.join(QA_LIBRARY, "School"))).toBe(false);
      await shot(page, "07-activity-after-dryrun");

      // Clear dry-run logs via Settings
      await page.getByRole("button", { name: "Settings", exact: true }).click();
      await page.getByRole("button", { name: "Clear dry-run logs" }).click();
      await expect(page.getByText(/Cleared dry-run preview logs/i)).toBeVisible();
      await dismissToasts(page);

      // 2. Disable dry-run and run real move scan
      await page.getByRole("button", { name: "Activity", exact: true }).click();
      await page.getByRole("button", { name: "Enable auto-move" }).click();
      await expect(page.locator(".hero-title")).toContainText("Iggy is watching");
      const heroYBeforeScan = (await page.locator(".hero").boundingBox())?.y ?? 0;
      await page.getByRole("button", { name: "Scan now" }).click();
      await expect(page.getByRole("heading", { name: /Scan finished/i })).toBeVisible({ timeout: 30_000 });
      await page.keyboard.press("Escape");
      await shot(page, "08-activity-after-real-move");
      const heroYAfterToasts = (await page.locator(".hero").boundingBox())?.y ?? 0;
      console.log(`[QA CHECK] Hero Y before toasts = ${heroYBeforeScan}, after toasts = ${heroYAfterToasts}`);
      expect(heroYAfterToasts, "Fixed toast overlay must not push hero down").toBeCloseTo(heroYBeforeScan, 0);
      const reviewToastCount = await page.locator(".toast", { hasText: /to Not sure/i }).count();
      expect(reviewToastCount, "Multiple Not sure notices merge into one toast").toBeLessThanOrEqual(1);

      // Check real disk outcomes
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "School", "IT-301_Lecture1.pdf")), "School filename match").toBe(true);
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "School", "document(3).pdf")), "School PDF-text match").toBe(true);
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "Screenshots", "Screenshot 2026-12-26 001000.png")), "Screenshot match").toBe(true);
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "Not sure", "E-jay-Detera-Resume.pdf")), "Resume -> Not sure").toBe(true);
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "Not sure", "corrupt.pdf")), "corrupt.pdf -> Not sure").toBe(true);
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "Not sure", "corrupt.png")), "corrupt.png -> Not sure").toBe(true);
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "Not sure", "empty_zero.pdf")), "empty_zero.pdf -> Not sure").toBe(true);
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "Not sure", "Résumé_2026.pdf")), "Unicode accented -> Not sure").toBe(true);
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "Not sure", "日本語ファイル.txt")), "CJK unicode -> Not sure").toBe(true);

      const dupFiles = fs.existsSync(path.join(QA_LIBRARY, "_Duplicates"))
        ? fs.readdirSync(path.join(QA_LIBRARY, "_Duplicates"))
        : [];
      expect.soft(dupFiles.length, "Duplicate quarantined to _Duplicates").toBe(1);

      // Partial downloads untouched
      for (const ext of ["crdownload", "part", "tmp", "filepart", "fdmdownload"]) {
        expect.soft(fs.existsSync(path.join(QA_WATCHED, `downloading.${ext}`)), `partial .${ext} ignored`).toBe(true);
      }

      // Locked file untouched while locked
      expect.soft(fs.existsSync(lockedPath), "locked file not corrupted or prematurely moved").toBe(true);
      lockProc.kill();

      // 3. Collision naming (report.pdf already moved to School/report.pdf)
      fs.writeFileSync(path.join(QA_WATCHED, "report.pdf"), makeMinimalPdf("Report lecture syllabus v2 different bytes"));
      await page.getByRole("button", { name: "Scan now" }).click();
      await expect(page.getByRole("heading", { name: /Scan finished/i })).toBeVisible({ timeout: 25_000 });
      await page.keyboard.press("Escape");
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "School", "report.pdf")), "Original report.pdf kept").toBe(true);
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "School", "report (1).pdf")), "Collision renamed to report (1).pdf").toBe(true);

      // Check Undo row badge duplication bug (status === moved AND undone === true)
      await page.locator("#activity-search").fill("report (1).pdf");
      const reportRow = page.locator(".activity-row:not(.is-undo-event)").first();
      await expect(reportRow).toBeVisible();
      const reportRowName = await reportRow.locator(".activity-name").innerText();
      console.log(`[QA CHECK] Collision row displayed name = "${reportRowName}" (expected "report (1).pdf" or collision indicator)`);
      expect.soft(reportRowName, "Collision row should clearly indicate report (1).pdf").toContain("(1)");
      const schoolCountBeforeUndo = await page.locator(".folder-card", { hasText: "School" }).locator(".folder-count").innerText();
      await reportRow.getByRole("button", { name: "Undo" }).click();
      await expect(reportRow.locator(".is-undone")).toBeVisible();
      await expect(reportRow.locator(".is-undone")).toContainText("Back in watched");
      const infoIcon = reportRow.locator(".info-tip-wrap");
      await infoIcon.hover();
      await expect(reportRow.locator(".info-tip")).toBeVisible();
      await expect(reportRow.locator(".info-tip")).toContainText(
        "This went back to watched. To sort it again, drop it on Iggy.",
      );
      await page.waitForTimeout(400);
      const schoolCountAfterUndo = await page.locator(".folder-card", { hasText: "School" }).locator(".folder-count").innerText();
      console.log(`[QA CHECK] School folder count before Undo = "${schoolCountBeforeUndo}", after Undo = "${schoolCountAfterUndo}"`);
      expect.soft(schoolCountAfterUndo, "School folder count refreshes immediately after Undo").not.toBe(schoolCountBeforeUndo);
      const badgeCountAfterUndo = await reportRow.locator(".activity-dest").count();
      console.log(`[QA CHECK] Undo row .activity-dest badge count = ${badgeCountAfterUndo} (text: "${await reportRow.locator(".activity-right").innerText()}")`);
      expect.soft(badgeCountAfterUndo, "Undone row should not show both folder badge and Undone badge").toBe(1);
      await shot(page, "09-bug-undo-double-badge");
      await page.locator("#activity-search").fill("");

      // 4. Undo conflict: pause watching so the dummy blocker stays put while Undo runs
      await page.locator(".rail").getByRole("button", { name: "Pause sorting" }).click();
      await expect(page.locator(".hero-title")).toHaveText("Sorting is paused");
      await dismissToasts(page);
      const conflictOriginal = path.join(QA_WATCHED, "IT-301_Lecture1.pdf");
      fs.writeFileSync(conflictOriginal, "BLOCKER CONTENT DO NOT OVERWRITE");
      await page.locator("#activity-search").fill("IT-301_Lecture1.pdf");
      const conflictRow = page.locator(".activity-row", { hasText: "IT-301_Lecture1.pdf" }).first();
      await conflictRow.getByRole("button", { name: "Undo" }).click();
      await expect(
        page.locator(".toast-error", { hasText: /Cannot restore/i }).first(),
      ).toBeVisible();
      expect(fs.readFileSync(conflictOriginal, "utf8"), "Undo conflict must not overwrite blocker").toBe(
        "BLOCKER CONTENT DO NOT OVERWRITE",
      );
      await shot(page, "10-undo-conflict-error");
      fs.rmSync(conflictOriginal);
      await page.locator("#activity-search").fill("");
      await dismissToasts(page);
      await page.locator(".hero").getByRole("button", { name: "Resume sorting" }).click();
      await expect(page.locator(".hero-title")).toContainText("Iggy is watching");

      // 4b. Fuzzy search on Activity (typo + punctuation + empty state)
      await page.locator("#activity-search").fill("resme");
      await expect(page.locator(".activity-row", { hasText: "E-jay-Detera-Resume.pdf" })).toBeVisible();
      await page.locator("#activity-search").fill("it301");
      await expect(page.locator(".activity-row", { hasText: "IT-301_Lecture1.pdf" })).toBeVisible();
      await page.locator("#activity-search").fill("zzzznomatch");
      await expect(page.getByText("No files match this filter")).toBeVisible();
      await page.locator("#activity-search").fill("");

      // 5. Activity filter Not sure, hidden-selection guard, floating bulk bar, keyword suggestion, Create-folder modal validation & Ctrl+Z guard
      await page.getByRole("button", { name: "Not sure", exact: true }).click();
      await expect(page.getByText("E-jay-Detera-Resume.pdf")).toBeVisible();
      await page.locator('input[aria-label="Select E-jay-Detera-Resume.pdf for bulk action"]').check();
      await expect(page.locator(".bulk-bar")).toBeVisible();
      await expect(page.locator(".bulk-bar")).toContainText("1 file selected");

      // Hidden ticked file must not appear in bulk count or stay actionable
      await page.locator("#activity-search").fill("corrupt.pdf");
      await expect(page.locator(".bulk-bar")).toHaveCount(0);
      await page.locator('input[aria-label="Select corrupt.pdf for bulk action"]').check();
      await expect(page.locator(".bulk-bar")).toContainText("1 file selected");
      await page.locator('input[aria-label="Select corrupt.pdf for bulk action"]').uncheck();
      await page.locator("#activity-search").fill("");
      await expect(page.locator(".bulk-bar")).toContainText("1 file selected");

      await page.getByRole("button", { name: "Move to..." }).click();
      await shot(page, "11-bulk-bar-floating");

      // Check datalist input starts blank
      const bulkInput = page.locator(".bulk-input");
      await expect(bulkInput).toHaveValue("");

      // Test Ctrl+Z while Create-folder modal is open (must NOT undo behind modal!)
      await bulkInput.fill("CON");
      await page.getByRole("button", { name: "Confirm move" }).click();
      await expect(page.locator("#create-folder-modal-title")).toBeVisible();
      await page.getByRole("button", { name: "Create & move" }).click();
      await expect(page.locator(".scan-modal .inline-error")).toContainText(/Invalid folder name/i);

      for (const badName of ["..", "Foo.", "a/b", "<bad>"]) {
        await page.locator("#create-folder-modal-input").fill(badName);
        await page.getByRole("button", { name: "Create & move" }).click();
        const errVisible = await page.locator(".scan-modal .inline-error").isVisible();
        console.log(`[QA CHECK] Create folder "${badName}" rejected = ${errVisible}`);
        expect.soft(errVisible, `Invalid folder name "${badName}" rejected`).toBe(true);
      }

      // Now type "Resume" and check keyword suggestion is "resume" (NOT "jay"!)
      await page.locator("#create-folder-modal-input").fill("Resume");
      const learnLabelText = await page.locator(".scan-modal-option").innerText();
      console.log(`[QA CHECK] Create folder Resume learn label = "${learnLabelText}"`);
      expect.soft(learnLabelText.toLowerCase(), "Suggests resume not jay").toContain("resume");
      expect.soft(learnLabelText.toLowerCase(), "Does not suggest jay").not.toContain('"jay"');
      await page.locator(".scan-modal-option input[type='checkbox']").check();
      await expect(page.locator("#create-folder-keyword-input")).toHaveValue("resume");
      await shot(page, "12-create-folder-modal-resume");

      // Test 1-char rule keyword validation
      await page.locator("#create-folder-keyword-input").fill("x");
      await page.getByRole("button", { name: "Create & move" }).click();
      await expect(page.locator(".scan-modal .inline-error")).toContainText(/at least 2 characters/i);

      // Ctrl+Z while modal is open must NOT trigger undo behind modal
      await page.locator("#create-folder-modal-title").click();
      await page.keyboard.press("Control+z");
      await page.waitForTimeout(300);
      await expect(page.locator("#create-folder-modal-title")).toBeVisible();

      // Valid submit creates folder and saves rule
      await page.locator("#create-folder-keyword-input").fill("resume");
      await page.getByRole("button", { name: "Create & move" }).click();
      await expect(page.locator("#create-folder-modal-title")).toHaveCount(0);
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "Resume", "E-jay-Detera-Resume.pdf")), "Resume moved").toBe(true);

      // 6. Duplicates view: fuzzy search, empty state, Move drawer blank input & Recycle copy
      await page.getByRole("button", { name: /Duplicates/i }).click();
      await expect(page.locator(".dup-card").first()).toBeVisible();
      await shot(page, "13-duplicates-dark");
      await page.locator("#dup-search").fill("lectrue");
      await expect(page.locator(".dup-card").first()).toBeVisible();
      await page.locator("#dup-search").fill("zzzznomatch");
      await expect(page.getByText("No duplicates match this search")).toBeVisible();
      await page.locator("#dup-search").fill("");
      await expect(page.locator(".dup-card").first()).toBeVisible();
      await page.locator(".dup-card").first().getByRole("button", { name: "Move" }).click();
      const dupInputVal = await page.locator('.dup-move-drawer input').first().inputValue();
      console.log(`[QA CHECK] Duplicates Move input initial value = "${dupInputVal}"`);
      expect(dupInputVal, "Duplicates Move input should start blank so datalist shows all folders").toBe("");
      await page.locator(".dup-card").first().getByRole("button", { name: "Move here" }).click();
      await expect(page.locator(".dup-card .inline-error").first()).toContainText(/pick a folder/i);
      await shot(page, "14-duplicates-move-drawer");

      // Recycle the duplicate copy (tiny QA file)
      await page.locator(".dup-card").first().getByRole("button", { name: "Recycle copy" }).click();
      await page.locator(".dup-card").first().getByRole("button", { name: "Confirm" }).click();
      await expect(page.getByText(/Moved .* to Windows Recycle Bin/i)).toBeVisible();
      expect.soft(fs.readdirSync(path.join(QA_LIBRARY, "_Duplicates")).length, "Duplicate recycled").toBe(0);
      await dismissToasts(page);

      // 7. Subject rules view: sandbox, validation, rule CRUD, delete folder modal
      await page.getByRole("button", { name: "Subject rules" }).click();
      await page.locator("#rule-sandbox-input").fill("DEC 2026 Payout_Allowance.xlsx");
      await expect(page.locator(".sandbox-result")).toBeVisible();
      await page.getByRole("button", { name: "Add rule" }).click();
      // Empty rule rejected
      await page.getByRole("button", { name: "Create rule" }).click();
      await expect(page.locator("form .inline-error")).toBeVisible();
      // Invalid folder rejected
      await page.locator("#rule-name").fill("Bad");
      await page.locator("#rule-folder").fill("CON");
      await page.locator("#rule-keywords").fill("payout");
      await page.getByRole("button", { name: "Create rule" }).click();
      await expect(page.locator("form .inline-error")).toBeVisible();
      // Valid rule created
      await page.locator("#rule-name").fill("Payroll");
      await page.locator("#rule-folder").fill("Payroll");
      await page.locator("#rule-keywords").fill("payout, allowance");
      await page.getByRole("button", { name: "Create rule" }).click();
      await expect(page.getByText("Payroll — Payroll/")).toBeVisible();
      // #14: wait past the 100ms debounce and confirm sandbox updates to Payroll
      await expect(page.locator(".sandbox-result")).toContainText("Payroll", { timeout: 5_000 });
      // Re-scan prompt banner appears when rules saved with pending review items
      await shot(page, "15-rules-dark");
      await page.getByRole("button", { name: "Re-scan" }).first().click();
      await expect(page.getByRole("heading", { name: /Re-scan finished/i })).toBeVisible({ timeout: 25_000 });
      await page.keyboard.press("Escape");
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "Payroll", "DEC 2026 Payout_Allowance.xlsx")), "Rescan moved payout file").toBe(true);

      // Delete folder modal check: Cancel focused initially
      await page.locator('button[aria-label="Delete folder Payroll"]').click();
      await expect(page.locator("#delete-folder-title")).toBeVisible();
      const focusedText = await page.evaluate(() => document.activeElement?.textContent?.trim() ?? "");
      console.log(`[QA CHECK] Delete folder modal initial focus = "${focusedText}"`);
      expect.soft(focusedText, "Cancel focused first in delete folder modal").toBe("Cancel");
      await shot(page, "16-delete-folder-modal");
      await page.keyboard.press("Escape");
      await expect(page.locator("#delete-folder-title")).toHaveCount(0);

      // Reserved Windows device name CONIN$ check (should be rejected)
      await page.locator("#standalone-new-folder").fill("CONIN$");
      await page.getByRole("button", { name: "Create", exact: true }).click();
      await page.waitForTimeout(300);
      const coninCreated = fs.existsSync(path.join(QA_LIBRARY, "CONIN$"));
      console.log(`[QA CHECK] Standalone create folder "CONIN$" created on disk = ${coninCreated}`);
      expect.soft(coninCreated, "Reserved Windows name CONIN$ should be rejected").toBe(false);

      // 8. Check Reviews view + fuzzy search + pagination/suggestions
      await page.getByRole("button", { name: /Needs review/i }).click();
      await expect(page.locator("#review-search")).toBeVisible();
      await page.locator("#review-search").fill("corupt");
      await expect(page.locator(".review-file-name", { hasText: "corrupt.pdf" })).toBeVisible();
      await page.locator("#review-search").fill("zzzznomatch");
      await expect(page.getByText("No files match this search")).toBeVisible();
      await page.locator("#review-search").fill("");
      await expect(page.locator(".review-group").first()).toBeVisible();
      await shot(page, "17-review-dark");

      // 9. Missing watched folder warning test (safe: add QA_WATCHED_2 directly via config? restart? no, delete dir after launch!)
      // Check Light mode + Narrow mode + Reduced motion across views
      await page.getByRole("button", { name: "Activity", exact: true }).click();
      await page.getByRole("button", { name: "All", exact: true }).click();
      await page.emulateMedia({ colorScheme: "dark", reducedMotion: "no-preference" });
      await page.waitForTimeout(200);
      await shot(page, "17b-activity-dark-wide");
      await page.emulateMedia({ colorScheme: "light", reducedMotion: "reduce" });
      await page.waitForTimeout(200);
      await shot(page, "18-activity-light-wide");
      await page.setViewportSize({ width: 960, height: 640 });
      await page.waitForTimeout(200);
      await shot(page, "19-activity-light-narrow");
      const railDisplay = await page.locator(".rail").evaluate((el) => getComputedStyle(el).display);
      expect.soft(railDisplay, "Right rail hides at 960px").toBe("none");

      await page.getByRole("button", { name: "Settings", exact: true }).click();
      await page.setViewportSize({ width: 1160, height: 640 });
      await page.waitForTimeout(200);
      await shot(page, "20-settings-light");

      // 10. Check Popover webview page
      const pop = await app.popoverPage();
      if (pop) {
        await pop.setViewportSize({ width: 320, height: 420 });
        await pop.emulateMedia({ colorScheme: "dark" });
        await pop.waitForTimeout(200);
        await shot(pop, "21-popover-dark");
        await pop.emulateMedia({ colorScheme: "light" });
        await pop.waitForTimeout(200);
        await shot(pop, "22-popover-light");
        await expect(pop.locator('button[aria-label="Pause sorting"]')).toBeVisible();
      } else {
        console.log("[QA CHECK] popover.html target not exposed via CDP");
      }

      // Check zero runtime console/page errors
      expect.soft(app.consoleErrors, `Console errors: ${app.consoleErrors.join("; ")}`).toEqual([]);
      expect.soft(app.pageErrors, `Page errors: ${app.pageErrors.join("; ")}`).toEqual([]);
    } finally {
      lockProc.kill();
      await app?.close();
    }
  });

  test("C. Missing watched folder warning + 120-file multi-batch scan & pagination", async () => {
    const missingDir = path.join(QA_WATCHED_2, "deleted-in-explorer");
    resetQaEnvironment({
      tutorial_completed: true,
      first_run_completed: true,
      dry_run: true,
      watched_dirs: [QA_WATCHED, missingDir],
    });
    for (let i = 1; i <= 120; i++) {
      fs.writeFileSync(
        path.join(QA_WATCHED, `batch_file_${String(i).padStart(3, "0")}.txt`),
        `sample content ${i}`,
      );
    }

    const app = await launchQaApp();
    try {
      const page = app.mainPage;
      await expect(page.locator(".hero-title")).toContainText("watched folder is missing");
      await expect(page.locator(".rail-warn-btn")).toContainText("1 watched folder missing");
      await shot(page, "23-missing-watched-dir");

      // Remove the missing dir via Settings
      await page.getByRole("button", { name: "Settings", exact: true }).click();
      const missingRow = page.locator(".settings-path-item", { hasText: "deleted-in-explorer" });
      await expect(missingRow).toContainText("Folder missing on disk");
      await missingRow.getByRole("button", { name: "Remove" }).click();
      await expect(page.locator(".settings-path-item", { hasText: "deleted-in-explorer" })).toHaveCount(0);

      // Scan 120 files (batch of 50 -> 70 remaining)
      await page.getByRole("button", { name: "Activity", exact: true }).click();
      await expect(page.locator(".hero-title")).toHaveText("Preview mode is on");
      const scanStart = Date.now();
      await page.getByRole("button", { name: "Scan now" }).click();
      await expect(page.locator("#scan-modal-title")).toContainText(/Scan finished/i, { timeout: 30_000 });
      await expect(page.locator(".scan-modal-stats")).toContainText(/70 left/i, { timeout: 10_000 });
      console.log(`[QA PERF] First 50-file dry-run batch finished in ${Date.now() - scanStart}ms`);
      await shot(page, "24-batch-scan-remaining");

      // Check history.json persisted 50 dry-run entries
      const histPath = path.join(qaAppDataDir(), "history.json");
      const hist = JSON.parse(fs.readFileSync(histPath, "utf8")) as { entries: unknown[] };
      console.log(`[QA CHECK] history.json entries after 50-file batch = ${hist.entries.length}`);

      // Close scan modal and test pagination Go to jump
      await page.keyboard.press("Escape");
      const firstPageFile = await page.locator(".activity-name").first().innerText();
      const jumpInput = page.locator(".pagination-jump-input");
      await expect(jumpInput).toBeVisible();
      await jumpInput.fill("5");
      await page.getByRole("button", { name: "Go", exact: true }).click();
      await expect(page.locator(".pagination-summary").first()).toContainText("Showing 29–35");
      await shot(page, "25-pagination-page5");

      // Edge test: Go to out-of-range page (999) and negative (-2)
      await page.locator(".pagination-jump-input").fill("999");
      await page.getByRole("button", { name: "Go", exact: true }).click();
      const summaryAfter999 = await page.locator(".pagination-summary").first().innerText();
      console.log(`[QA CHECK] Pagination jump 999 -> "${summaryAfter999}"`);

      // Searching resets pagination back to page 1
      await page.locator("#activity-search").fill(firstPageFile);
      await expect(page.locator(".activity-row", { hasText: firstPageFile }).first()).toBeVisible();
      await page.locator("#activity-search").fill("");
      await expect(page.locator(".pagination-summary").first()).toContainText("Showing 1–7");

      // Test Pause sorting blocks Scan now cleanly and shows Resume
      await page.getByRole("button", { name: "Pause sorting" }).click();
      await expect(page.locator(".hero-title")).toHaveText("Sorting is paused");
      await shot(page, "26-paused-state");

      expect.soft(app.consoleErrors, `Console errors: ${app.consoleErrors.join("; ")}`).toEqual([]);
      expect.soft(app.pageErrors, `Page errors: ${app.pageErrors.join("; ")}`).toEqual([]);
    } finally {
      await app.close();
    }
  });

  test("D. Stale duplicate index + live watcher missing-dir deletion + live drop sorting", async () => {
    resetQaEnvironment({ tutorial_completed: true, first_run_completed: true, dry_run: false });
    const app = await launchQaApp();
    try {
      const page = app.mainPage;
      const origContent = makeMinimalPdf("Stale duplicate test lecture handout");
      // 10 empty-folder scans must never stick on "Scanning..."
      for (let i = 1; i <= 10; i++) {
        await page.getByRole("button", { name: "Scan now" }).click();
        await expect(page.locator("#scan-modal-title")).toContainText(/Scan finished/i, { timeout: 10_000 });
        await page.keyboard.press("Escape");
        await expect(page.getByRole("button", { name: "Scan now" })).toBeEnabled({ timeout: 5_000 });
      }
      // 10 rapid one-file scans must never stick on "Scanning..."
      for (let i = 1; i <= 10; i++) {
        fs.writeFileSync(path.join(QA_WATCHED, `fast_one_${i}.pdf`), makeMinimalPdf(`Fast lecture syllabus ${i}`));
        await page.getByRole("button", { name: "Scan now" }).click();
        await expect(page.locator("#scan-modal-title")).toContainText(/Scan finished/i, { timeout: 10_000 });
        await page.keyboard.press("Escape");
        await expect(page.getByRole("button", { name: "Scan now" })).toBeEnabled({ timeout: 5_000 });
      }
      fs.writeFileSync(path.join(QA_WATCHED, "stale_orig.pdf"), origContent);

      // Scan once -> moves to School/stale_orig.pdf and hashes it
      await page.getByRole("button", { name: "Scan now" }).click();
      await expect(page.locator("#scan-modal-title")).toContainText(/Scan finished/i, { timeout: 10_000 });
      await page.keyboard.press("Escape");
      const movedOrig = path.join(QA_LIBRARY, "School", "stale_orig.pdf");
      expect(fs.existsSync(movedOrig)).toBe(true);

      // Externally delete original from School/
      fs.rmSync(movedOrig);

      // Drop identical bytes with new name -> watcher/scan must NOT falsely flag duplicate
      fs.writeFileSync(path.join(QA_WATCHED, "stale_copy.pdf"), origContent);
      await page.getByRole("button", { name: "Scan now" }).click();
      const secondScanFinished = await page.locator("#scan-modal-title").waitFor({ state: "visible", timeout: 6_000 })
        .then(() => page.locator("#scan-modal-title").innerText())
        .catch(() => "NOT_SHOWN");
      const heroAfterFastScan = await page.locator(".hero-title").innerText().catch(() => "");
      console.log(`[QA CHECK] Fast second scan: modalTitle="${secondScanFinished}", hero="${heroAfterFastScan}"`);
      expect.soft(heroAfterFastScan, "Fast scan must not stay stuck on 'Scanning files...'").not.toContain("Scanning files");
      await shot(page, "27-fast-scan-race-stuck");
      await page.keyboard.press("Escape");
      await page.waitForTimeout(500);
      const movedCopyToSchool = fs.existsSync(path.join(QA_LIBRARY, "School", "stale_copy.pdf"));
      const movedCopyToDup = fs.existsSync(path.join(QA_LIBRARY, "_Duplicates", "stale_copy.pdf"));
      console.log(`[QA CHECK] Stale hash copy -> School=${movedCopyToSchool}, _Duplicates=${movedCopyToDup}`);
      expect.soft(movedCopyToSchool, "Stale hash original gone -> copy sorted to School").toBe(true);
      expect.soft(movedCopyToDup, "Stale hash copy must NOT go to _Duplicates").toBe(false);

      // Live watcher auto-sort without clicking Scan now
      fs.writeFileSync(path.join(QA_WATCHED, "live_watch_homework.pdf"), makeMinimalPdf("Homework assignment live watcher test"));
      await expect.poll(() => fs.existsSync(path.join(QA_LIBRARY, "School", "live_watch_homework.pdf")), { timeout: 15_000 }).toBe(true);
      console.log("[QA CHECK] Live watcher auto-sorted live_watch_homework.pdf to School/");

      // Popover IPC check
      const pop = await app.popoverPage();
      if (pop) {
        const popText = await pop.locator("body").innerText().catch(() => "");
        console.log(`[QA CHECK] Popover loaded text len = ${popText.length}`);
        await pop.screenshot({ path: path.join(process.env.TEMP ?? ".", "iligpit-qa-screenshots", "27-popover-d.png") }).catch(() => {});
      }

      expect.soft(app.consoleErrors, `Console errors: ${app.consoleErrors.join("; ")}`).toEqual([]);
      expect.soft(app.pageErrors, `Page errors: ${app.pageErrors.join("; ")}`).toEqual([]);
    } finally {
      await app.close();
    }
  });

  test("E. Race & crash safety: delete/rename mid-move, same-name double undo, kill mid-cleanup & reopen, file open in another program", async () => {
    resetQaEnvironment({ tutorial_completed: true, first_run_completed: true, dry_run: false });

    const { spawn } = await import("node:child_process");
    const holdSharedReadLock = (filePath: string) => {
      const escaped = filePath.replace(/'/g, "''");
      const ps = [
        `$fs = [System.IO.File]::Open('${escaped}', 'Open', 'ReadWrite', 'Read')`,
        "Write-Output 'LOCKED'",
        "Start-Sleep -Seconds 30",
        "$fs.Close()",
      ].join("; ");
      return spawn("powershell.exe", ["-NoProfile", "-Command", ps], {
        stdio: ["ignore", "pipe", "pipe"],
      });
    };

    const exclLocked = path.join(QA_WATCHED, "lecture_exclusive_lock.pdf");
    const readLocked = path.join(QA_WATCHED, "lecture_shared_read_lock.pdf");
    fs.writeFileSync(exclLocked, makeMinimalPdf("Lecture syllabus exclusive lock content"));
    fs.writeFileSync(readLocked, makeMinimalPdf("Lecture syllabus shared read lock content"));
    const exclProc = holdExclusiveLock(exclLocked);
    const readProc = holdSharedReadLock(readLocked);
    await waitForLockReady(exclProc);
    await waitForLockReady(readProc);

    let app: QaSession | null = null;
    try {
      app = await launchQaApp();
      const page = app.mainPage;

      await page.getByRole("button", { name: "Scan now" }).click();
      await expect(page.locator("#scan-modal-title")).toContainText(/Scan finished/i, { timeout: 25_000 });
      await page.keyboard.press("Escape");
      const lockToastText = await page.locator(".toast-error").allInnerTexts();
      console.log(`[QA CHECK] Open-in-other-program toasts = ${JSON.stringify(lockToastText)}`);
      await shot(page, "28-open-in-other-program-errors");
      expect.soft(fs.existsSync(exclLocked), "Exclusive-locked file remains intact in watched").toBe(true);
      expect.soft(fs.existsSync(readLocked), "Shared-read-locked file remains intact in watched").toBe(true);
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "School", "lecture_exclusive_lock.pdf")), "Exclusive-locked file not copied/moved").toBe(false);
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "School", "lecture_shared_read_lock.pdf")), "Shared-read-locked file not copied/moved").toBe(false);
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "School")), "Empty School folder must not remain after locked move fails").toBe(false);
      expect.soft(lockToastText.some((t) => /open in another program/i.test(t)), "Locked toast says open in another program").toBe(true);
      expect.soft(lockToastText.some((t) => /os error 32/i.test(t)), "Error toast should not leak raw Rust 'os error 32'").toBe(false);

      exclProc.kill();
      readProc.kill();
      await page.waitForTimeout(400);
      await dismissToasts(page);
      await page.getByRole("button", { name: "Scan now" }).click();
      await expect(page.locator("#scan-modal-title")).toContainText(/Scan finished/i, { timeout: 25_000 });
      await page.keyboard.press("Escape");
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "School", "lecture_exclusive_lock.pdf")), "Exclusive file sorts after close").toBe(true);
      expect.soft(fs.existsSync(path.join(QA_LIBRARY, "School", "lecture_shared_read_lock.pdf")), "Shared-read file sorts after close").toBe(true);

      const v1 = makeMinimalPdf("Lecture homework version ONE unique bytes");
      const v2 = makeMinimalPdf("Lecture homework version TWO different bytes");
      fs.writeFileSync(path.join(QA_WATCHED, "same_name.pdf"), v1);
      await page.getByRole("button", { name: "Scan now" }).click();
      await expect(page.locator("#scan-modal-title")).toContainText(/Scan finished/i, { timeout: 25_000 });
      await page.keyboard.press("Escape");
      expect(fs.existsSync(path.join(QA_LIBRARY, "School", "same_name.pdf"))).toBe(true);

      fs.writeFileSync(path.join(QA_WATCHED, "same_name.pdf"), v2);
      await page.getByRole("button", { name: "Scan now" }).click();
      await expect(page.locator("#scan-modal-title")).toContainText(/Scan finished/i, { timeout: 25_000 });
      await page.keyboard.press("Escape");
      expect(fs.existsSync(path.join(QA_LIBRARY, "School", "same_name (1).pdf"))).toBe(true);

      await page.locator("#activity-search").fill("same_name.pdf");
      const rows = page.locator(".activity-row:not(.is-undo-event)");
      await expect(rows).toHaveCount(2);
      await rows.nth(1).getByRole("button", { name: "Undo" }).click();
      await expect(rows.nth(1).locator(".is-undone")).toBeVisible();
      expect(fs.readFileSync(path.join(QA_WATCHED, "same_name.pdf")).equals(v1)).toBe(true);

      await rows.nth(0).getByRole("button", { name: "Undo" }).click();
      await page.waitForTimeout(5_000);
      const doubleUndoToast = await page.locator(".toast").allInnerTexts();
      console.log(`[QA CHECK] Same-name double undo toasts = ${JSON.stringify(doubleUndoToast)}`);
      await shot(page, "29-same-name-double-undo");
      const v1Path = path.join(QA_WATCHED, "same_name.pdf");
      const v1StillInWatched = fs.existsSync(v1Path) && fs.readFileSync(v1Path).equals(v1);
      const v1ReSortedToSchool = fs.existsSync(path.join(QA_LIBRARY, "School", "same_name.pdf"))
        && fs.readFileSync(path.join(QA_LIBRARY, "School", "same_name.pdf")).equals(v1);
      const v2InSchool = fs.existsSync(path.join(QA_LIBRARY, "School", "same_name (1).pdf"))
        && fs.readFileSync(path.join(QA_LIBRARY, "School", "same_name (1).pdf")).equals(v2);
      console.log(`[QA CHECK] After double undo + 5s: v1InWatched=${v1StillInWatched}, v1ReSortedToSchool=${v1ReSortedToSchool}, v2InSchool=${v2InSchool}`);
      expect(v1StillInWatched, "Undo must keep v1 in watched after 5s (watcher must not re-sort undone file)").toBe(true);
      expect(v1ReSortedToSchool, "v1 must not be re-sorted back into School").toBe(false);
      expect(v2InSchool, "Second file v2 must remain intact in School (refuses silent overwrite)").toBe(true);
      await page.locator("#activity-search").fill("");
      await dismissToasts(page);

      const raceFiles: string[] = [];
      for (let i = 1; i <= 40; i++) {
        const name = `race_lecture_${String(i).padStart(2, "0")}.pdf`;
        raceFiles.push(name);
        fs.writeFileSync(path.join(QA_WATCHED, name), makeMinimalPdf(`Race lecture syllabus payload ${i}`));
      }
      await page.getByRole("button", { name: "Scan now" }).click();
      let deletedCount = 0;
      let renamedCount = 0;
      for (let i = 20; i < 30; i++) {
        const p = path.join(QA_WATCHED, raceFiles[i]);
        if (fs.existsSync(p)) {
          try {
            fs.rmSync(p);
            deletedCount++;
          } catch {
            // already moved or locked during move
          }
        }
      }
      for (let i = 30; i < 40; i++) {
        const p = path.join(QA_WATCHED, raceFiles[i]);
        const dest = path.join(QA_WATCHED, `renamed_${raceFiles[i]}`);
        if (fs.existsSync(p)) {
          try {
            fs.renameSync(p, dest);
            renamedCount++;
          } catch {
            // already moved or locked during move
          }
        }
      }
      await expect(page.locator("#scan-modal-title")).toContainText(/Scan finished/i, { timeout: 30_000 });
      await page.keyboard.press("Escape");
      const raceToasts = await page.locator(".toast").allInnerTexts();
      console.log(`[QA CHECK] Mid-move race: deleted=${deletedCount}, renamed=${renamedCount}, toasts=${JSON.stringify(raceToasts)}`);
      await shot(page, "30-mid-move-delete-rename");
      const schoolAfterRace = fs.readdirSync(path.join(QA_LIBRARY, "School"));
      expect.soft(schoolAfterRace.some((f) => f.startsWith("race_lecture_")), "Surviving race files still moved").toBe(true);
      await app.close();
      app = null;

      resetQaEnvironment({ tutorial_completed: true, first_run_completed: true, dry_run: false });
      const totalCrashFiles = 80;
      const expectedPayloads = new Map<string, string>();
      for (let i = 1; i <= totalCrashFiles; i++) {
        const name = `crash_lecture_${String(i).padStart(3, "0")}.pdf`;
        const body = makeMinimalPdf(`Crash lecture syllabus payload ${i}`).toString("ascii");
        expectedPayloads.set(name, body);
        fs.writeFileSync(path.join(QA_WATCHED, name), body);
      }

      const crashApp = await launchQaApp();
      await crashApp.mainPage.getByRole("button", { name: "Scan now" }).click();
      await crashApp.mainPage.waitForTimeout(350);
      const pid = crashApp.proc.pid;
      await crashApp.browser.close().catch(() => {});
      if (pid) {
        spawn("taskkill", ["/PID", String(pid), "/T", "/F"], { stdio: "ignore" });
      }
      await new Promise((r) => setTimeout(r, 900));

      const dataDir = qaAppDataDir();
      const tmpFiles = fs.readdirSync(dataDir).filter((f) => f.endsWith(".tmp"));
      let jsonErrors = 0;
      for (const jf of ["config.json", "history.json", "hashes.json"]) {
        const full = path.join(dataDir, jf);
        if (!fs.existsSync(full)) continue;
        try {
          JSON.parse(fs.readFileSync(full, "utf8"));
        } catch {
          jsonErrors++;
        }
      }
      const inWatched = new Set(fs.existsSync(QA_WATCHED) ? fs.readdirSync(QA_WATCHED) : []);
      const inSchool = new Set(fs.existsSync(path.join(QA_LIBRARY, "School")) ? fs.readdirSync(path.join(QA_LIBRARY, "School")) : []);
      const inNotSure = new Set(fs.existsSync(path.join(QA_LIBRARY, "Not sure")) ? fs.readdirSync(path.join(QA_LIBRARY, "Not sure")) : []);
      const inDups = new Set(fs.existsSync(path.join(QA_LIBRARY, "_Duplicates")) ? fs.readdirSync(path.join(QA_LIBRARY, "_Duplicates")) : []);
      let missing = 0;
      let corrupted = 0;
      let duplicated = 0;
      for (const [name, expected] of expectedPayloads.entries()) {
        const locations: string[] = [];
        if (inWatched.has(name)) locations.push(path.join(QA_WATCHED, name));
        if (inSchool.has(name)) locations.push(path.join(QA_LIBRARY, "School", name));
        if (inNotSure.has(name)) locations.push(path.join(QA_LIBRARY, "Not sure", name));
        if (inDups.has(name)) locations.push(path.join(QA_LIBRARY, "_Duplicates", name));
        if (locations.length === 0) missing++;
        if (locations.length > 1) duplicated++;
        for (const loc of locations) {
          if (fs.readFileSync(loc, "ascii") !== expected) corrupted++;
        }
      }
      console.log(`[QA CHECK] Kill mid-cleanup: movedSoFar=${inSchool.size}, stillInWatched=${inWatched.size}, missing=${missing}, duplicated=${duplicated}, corrupted=${corrupted}, tmpFiles=${JSON.stringify(tmpFiles)}, jsonErrors=${jsonErrors}`);
      expect.soft(missing, "Zero files lost after kill mid-cleanup").toBe(0);
      expect.soft(corrupted, "Zero files corrupted after kill mid-cleanup").toBe(0);
      expect.soft(duplicated, "Zero partial leftover copies after kill mid-cleanup").toBe(0);
      expect.soft(jsonErrors, "All JSON state files remain valid after kill mid-cleanup").toBe(0);

      const reopened = await launchQaApp();
      try {
        await expect(reopened.mainPage.locator(".hero-title")).toBeVisible();
        const hasStartupWarning = await reopened.mainPage.locator('button[aria-label="Dismiss recovery warning"]').isVisible().catch(() => false);
        console.log(`[QA CHECK] Reopen after kill: startupWarning=${hasStartupWarning}, tmpFilesLeft=${JSON.stringify(fs.readdirSync(dataDir).filter((f) => f.endsWith(".tmp")))}`);
        expect.soft(hasStartupWarning, "No corrupt-state recovery warning on reopen").toBe(false);
        await shot(reopened.mainPage, "31-reopen-after-kill-mid-cleanup");
        expect.soft(reopened.consoleErrors, `Console errors: ${reopened.consoleErrors.join("; ")}`).toEqual([]);
        expect.soft(reopened.pageErrors, `Page errors: ${reopened.pageErrors.join("; ")}`).toEqual([]);
      } finally {
        await reopened.close();
      }
    } finally {
      exclProc.kill();
      readProc.kill();
      await app?.close();
    }
  });
});
