---
id: ADR-0008
status: superseded
date: 2026-12-26
deciders: [ejay-detera]
scope: [src-tauri/src/lib.rs, src-tauri/src/mover.rs]
supersedes: null
---

# ADR-0008: Skip Undone Files in the Live Watcher Without Blocking Explicit Scans

## Context & Problem Statement

When auto-move is enabled and a user presses **Undo**, `mover::undo_entry` moves the file back to its original watched directory. The filesystem watcher immediately receives a create/modify event and previously re-sorted the exact same file back into its target folder within a second, breaking 1-click Undo.

## Decision

The live watcher worker (`spawn_file_processor` in `src-tauri/src/lib.rs`) skips any file that matches an existing `undone: true` entry in `HistoryStore` at the same normalized `source_path`:

- When both the history entry and the file on disk have a SHA-256 hash, skip only when the hashes match (so modifying or replacing the file sorts normally).
- When both are unhashed (for example, files exceeding the 100 MB hash limit), skip only when the file's modified timestamp is less than or equal to `entry.timestamp_ms`.
- If one has a hash and the other does not, do not skip.

Explicit user-triggered **Scan now** still sorts restored files because the user asked for a scan. No new persisted state is required because `history.json` already stores undone entries, so suppression survives restarts.

## Options Considered & Rejected

- **Skip undone files using `history.json` in the watcher only (chosen):** zero new state, survives restarts, preserves Undo semantics while letting changed files and explicit **Scan now** work as expected.
- **Pause sorting after every single Undo:** rejected because it silently disables background watching for unrelated incoming downloads.
- **In-memory timed cooldown map:** rejected because it loses suppression on restart and can expire too early if a user reviews files for several minutes.

## Consequences & Verification

- **Positive:** Single-file Undo keeps the restored file in its original folder even with live auto-move enabled.
- **Accepted trade-off:** Restored files remain untouched by the watcher until their content changes (or modified time advances for >100 MB files) or the user runs **Scan now**. Clearing activity history removes suppression records.
- **Mechanical check (Trust Pyramid):** `tests::watcher_skips_undone_file_and_processes_changed_or_newer_replacement` in `src-tauri/src/lib.rs`, plus Playwright Test E (`same_name.pdf` double Undo check).
- **Revisit trigger:** If users report wanting **Scan now** to also remember undone files, add an explicit opt-in ignore list instead of changing this default silently.
