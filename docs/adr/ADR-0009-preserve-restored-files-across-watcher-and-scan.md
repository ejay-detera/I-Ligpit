---
id: ADR-0009
status: accepted
date: 2026-12-28
deciders: [ejay-detera]
scope: [src-tauri/src/lib.rs, src/views/viewUtils.tsx]
supersedes: ADR-0008
---

# ADR-0009: Preserve Restored Files Across Live Watcher and Scan Now

## Context & Problem Statement

Beta testing showed two regressions beyond ADR-0008: cutting and pasting a sorted file back into a watched folder caused the live watcher to re-sort it (because it had no `undone` record), and clicking **Scan now** bypassed `should_skip_undone_for_watcher` so Undo and Reverse all files were re-sorted on scan. Users expect any restored file to stay put until they explicitly drop it onto Iggy or modify/re-download it.

## Decision

Both `spawn_file_processor` and `start_background_scan` (for watched-folder scans, excluding `Not sure/` rescans) call the single shared helper `check_or_record_restored_file` in `src-tauri/src/lib.rs`:

- Skip already-undone entries (excluding Recycle Bin deletions) matching either normalized `source_path` or `returned_to` (so numbered Reverse all restores stay put). Hash matches skip; unhashed (>100 MB) matches skip when `modified_ms <= entry.timestamp_ms`.
- Treat a file matching a non-undone `Moved`, `Duplicate`, or `NeedsReview` entry with `modified_ms <= entry.timestamp_ms` as manually restored (by SHA-256 hash when hashed, or case-insensitive filename against `file_name`/`destination_path` when unhashed). When `entry.destination_path` still exists on disk, only match `source_path` so distinct duplicate files in the same scan still quarantine to `_Duplicates/`.
- When `record_manual_restore` is true (not in `dry_run`) and `entry.destination_path` no longer exists on disk, mark that entry `undone: true`, `status: undone`, `returned_to: Some(path)`, `reason: "you moved it back"`, and remove it from `hash_index`. Prefer a gone entry whose filename matches.
- Drag-and-drop onto Iggy (`process_dropped_prepared_with`) does not call this check, so users can always explicitly re-sort a restored file. The Activity tooltip for restored rows directs users to drop it on Iggy.

## Options Considered & Rejected

- **Keep Scan now bypassing restored-file checks (ADR-0008):** rejected based on beta feedback — testers read Scan now re-sorting undone/restored files as the same bug.
- **Ignore files by content hash forever without mtime check:** rejected because freshly downloaded files with identical content must still be sorted normally.
- **Auto-mark manual restore even when library copy still exists:** rejected because a copy pasted back is not a cut-and-paste move; the library entry remains intact.

## Consequences & Verification

- **Positive:** Undo, Reverse all (including numbered names), and manual cut-and-paste back all stay put under both live watching and Scan now; manual moves back update Activity and clean `hash_index`.
- **Accepted trade-off:** Editing a file before moving it back treats it as new. On a cross-drive move, if the library copy still exists when the watcher fires, the file stays put while Activity may still show it as sorted until the move finishes.
- **Mechanical check (Trust Pyramid):** Rust unit tests (`watcher_skips_undone_file_and_processes_changed_or_newer_replacement`, `restored_check_skips_returned_to_numbered_copy`, `manual_restore_marks_undone_leaves_copy_and_sorts_fresh_download`, `manual_restore_matches_large_unhashed_file_by_name_and_mtime`), Vitest (`undoneDestinationInfo`), and Playwright `e2e/restore.spec.ts`.
- **Revisit trigger:** If users request an in-app button to re-sort a restored file without dragging onto Iggy.
