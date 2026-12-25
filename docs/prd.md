# PRD & Verifiable Feature Map: I-Ligpit

**Updated:** 2026-12-25 · **Owner:** ejay-detera · **Source of truth:** [`foundation.md`](foundation.md)

> **Two jobs, one lean file:** defines *what* I-Ligpit does and maps each feature to its entry point and runtime verification check. Status marks: `verified`, `partial`, `planned`, `unassessed`, `cut`.

## 1. Feature Map

| ID | Feature | Priority | Status | Entry Point (IPC / module / screen) | Runtime Verification (test / check) |
|---|---|---|---|---|---|
| F-01 | Folder Watcher & Incomplete-Download Filter | Must | partial | `src-tauri/src/watcher.rs` (Downloads + Screenshots) | Unit tests passing (`watcher::tests`); live OS event soak pending |
| F-02 | Tiered On-Device Classifier (filename → PDF text → Windows OCR) | Must | verified | `src-tauri/src/classifier.rs`, `src-tauri/src/extractor.rs` | `cargo test` (`classifier::tests`, `extractor::tests`) — real PDF + `Windows.Media.Ocr` PNG, encrypted PDF & corrupt fallback, bounded WinRT OCR timeout, top-4 embedded PDF image cap, UTF-8 cap, no sensitive echo |
| F-03 | Safe Mover, Collision Naming, `Not sure/` Folder & Dry-Run Mode | Must | verified | `src-tauri/src/mover.rs`, `src-tauri/src/config.rs` | `cargo test` (`mover::tests`, `config::tests`) — collision `(1)`, cross-device overwrite prevention, path escape, dry-run no-op, `Not sure/` + reassign |
| F-04 | SHA-256 Duplicate Detection (flag / `_Duplicates/`, never delete) | Must | verified | `src-tauri/src/duplicates.rs`, `src-tauri/src/mover.rs` | `cargo test` (`duplicates::tests`, `mover::tests::duplicates_never_delete_and_move_copy_to_duplicates_folder`) |
| F-05 | 1-Click Undo & Activity History (no OCR text persisted) | Must | partial | `src-tauri/src/history.rs`, `src-tauri/src/mover.rs`, `src/App.tsx`, `src/views/ActivityView.tsx`, `src/views/SettingsView.tsx` | Rust engine + Undo conflict/reverse-all/clearable logs tests passing (`history::tests`, `mover::tests`); frontend unit tests (`pnpm test`) + `pnpm build` clean; live Tauri click check pending |
| F-06 | Subject Rules Manager & Tray-First UI (Pause/Resume, Dry-Run, Autostart) | Must | partial | `src-tauri/src/lib.rs`, `src/App.tsx`, `src/views/RulesView.tsx`, `src/views/SettingsView.tsx`, `src/App.css` | Rule/preset CRUD & missing watched folder warnings verified (`config::tests`, `watcher::tests`); React Operate UI + Windows system tray built (`pnpm build` + `pnpm test`); live visual & autostart toggle check pending |
| F-07 | Cloud AI / LLM Categorization | — | cut | — | Excluded for v1 privacy boundary (`ADR-0002`) |
| F-08 | Iggy 3D Desktop Mascot, Quick Helper Popover, Batch Drop-to-Sort (max 10) & Brand Refresh | Should | partial | `src-tauri/src/mascot.rs`, `src-tauri/src/mover.rs`, `src/mascot/`, `src/popover/`, `src/assets/snappy-face.svg` | `cargo test` (`mascot::tests`, `mover::tests`, `config::tests`) + `pnpm build` clean (`snappy` symbol/asset rename in backlog); live Windows drag/physics/DPI soak pending |
| F-09 | Daily-Driver Power Pack (`Settings` tab, Watched Folders + OneDrive + Hot-Reload, `Not sure/` Learning Loop, Rule Sandbox, `Alt+Shift+S` + `Ctrl+Z`, Autostart, Windows NSIS/MSI) | Should | partial | `src-tauri/src/config.rs`, `src-tauri/src/classifier.rs`, `src-tauri/src/lib.rs`, `src/App.tsx`, `src/views/`, `src/popover/PopoverApp.tsx` | `cargo test`, `pnpm test`, `pnpm build`, `cargo clippy` clean; live Windows autostart & multi-monitor QA pending |
| F-10 | Low-Load Async Background Scanner, Disk Reconciliation, `Not sure/` Re-Scan & Recycle-Bin Duplicate Cleanup | Must | partial | `src-tauri/src/lib.rs`, `src-tauri/src/mover.rs`, `src-tauri/src/duplicates.rs`, `src-tauri/src/config.rs`, `src/App.tsx`, `src/views/ReviewView.tsx`, `src/views/DuplicatesView.tsx`, `src/popover/PopoverApp.tsx` | `cargo test` (`duplicates::tests`, `mover::tests`, `tests::reconcile_disk_entries_*`, `tests::dir_is_still_watched_*`), `pnpm test`, `pnpm build`, `cargo clippy` clean; live USB/removable-drive Recycle Bin prompt check pending |
| F-11 | First-run spotlight tutorial (required once, replay from `Settings`) | Should | partial | `src/components/SpotlightTour.tsx`, `src/components/tour.ts`, `src-tauri/src/config.rs`, `src-tauri/src/lib.rs` (`complete_tutorial`) | `cargo test` (`config::tests::tutorial_flag_*`), `pnpm test` (`tour.test.ts`); live GUI walkthrough pending |

## 2. User Stories & Acceptance Criteria

Every story requires at least one **happy-path** criterion and one **error/failure-path** criterion.

### F-01 — Folder Watcher & Incomplete-Download Filter

> As a **student**, I want I-Ligpit to watch my Downloads and Screenshots folders automatically so that I never have to sort files manually mid-class.

- **Happy path:** Given a finished file saved in a watched folder, when file size/lock stabilizes, then I-Ligpit queues it for classification.
- **Error / edge path:** Given an active browser download (`.crdownload`, `.part`, `.tmp`) or a Windows-locked file, when watch events fire, then I-Ligpit skips or retries with backoff without crashing or corrupting the download.
- **Error states required:** watched folder missing/deleted warning in UI; bounded retry error logged (path + error code only).
- **Negative test:** `watcher_ignores_partial_and_locked_files` (planned, Phase 1).

### F-02 — Tiered On-Device Classifier

> As a **student**, I want unnamed PDFs (`document(3).pdf`) and screenshots sorted by what they contain without sending private images off my laptop.

- **Happy path:** Given a file matching a filename rule, PDF text keyword, or Windows OCR keyword above confidence threshold, then I-Ligpit assigns that subject folder and drops OCR text from memory immediately.
- **Error / edge path:** Given a corrupt PDF, dark/unreadable screenshot, or missing Windows OCR language pack, then I-Ligpit returns a safe low-confidence outcome and routes to `Not sure/` (never logs OCR text or panics).
- **Negative test:** `classifier_routes_unreadable_and_low_confidence_to_not_sure` (planned, Phase 2).

### F-03 — Safe Mover, `Not sure/` Folder & Dry-Run Mode

> As a **student**, I want zero lost files and safe handling when I-Ligpit isn't sure where something belongs.

- **Happy path:** Given dry-run is off and confidence passes threshold, then the file moves atomically to the target subject folder, appending ` (1)` on name collisions. Given dry-run is on (first-run default), I-Ligpit records the *proposed* move without touching disk.
- **Error / edge path:** Given a destination outside configured roots, a read-only target, or disk-full error, then I-Ligpit refuses the move and displays an actionable error banner while leaving the source file untouched.
- **Negative test:** `mover_rejects_path_escape_and_preserves_collisions` (planned, Phase 1).

### F-04 — SHA-256 Duplicate Detection

> As a **student**, I want duplicate downloads caught without ever deleting a file automatically.

- **Happy path:** Given a newly saved file whose SHA-256 matches an indexed file, then I-Ligpit flags it and moves the copy to `_Duplicates/` (or keeps it flagged for review) referencing the original path.
- **Error / edge path:** Given the previously indexed original was moved/deleted externally, then I-Ligpit detects the stale index entry and classifies the new file normally instead of falsely calling it a duplicate.
- **Negative test:** `duplicates_never_deletes_and_handles_stale_index` (planned, Phase 1).

### F-05 — 1-Click Undo & Activity History

> As a **student**, I want to undo any misplaced file with one click so that I trust the app running in the background.

- **Happy path:** Given a recorded move in Activity History, when the user clicks **Undo**, then I-Ligpit moves the file back to its original path and marks the entry reverted.
- **Error / edge path:** Given the original filename is now occupied or the moved file was manually renamed/deleted, then Undo reports an explicit conflict error (or restores with collision suffix on confirmation) without overwriting either file.
- **Negative test:** `undo_refuses_silent_overwrite_and_persists_no_ocr_text` (planned, Phase 1).

### F-06 — Subject Rules Manager & Tray-First UI

> As a **student**, I want to add/edit subject folders (like `IT-301`, `Math`, `Receipts`), pause sorting during exams, and see every move at a glance.

- **Happy path:** User adds/edits/deletes rules, toggles Pause/Resume or Dry-Run from the tray or window, and sees live Activity updates + Undo button.
- **Error / edge path:** Given an invalid/non-existent folder path or duplicate rule name, the UI shows inline validation error and preserves input.
- **Negative test:** Rule-validation unit test + IPC error-state test (planned, Phase 3).

## 3. Personas & Roles

| Role | Job to be done | Access summary (canonical: [`security.md`](security.md)) |
|---|---|---|
| Local Windows User | Configure watched folders, rules, review `Not sure/` and `_Duplicates/`, Undo moves | Full local app control; zero remote accounts |

## 4. Creative Scope & Non-Goals

- **Explore freely:** smart onboarding, crisp live Activity feed, batch "Preview existing Downloads" cleanup, subject-rule keyword suggestions (on-device only), instant keyboard Undo, and refined Operate-mode UI inside [`dsd.md`](dsd.md).
- **Explicit v1 non-goals:** [`foundation.md`](foundation.md) §2.
