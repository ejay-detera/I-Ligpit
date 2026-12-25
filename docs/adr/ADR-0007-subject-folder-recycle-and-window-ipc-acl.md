---
id: ADR-0007
status: accepted
date: 2026-12-25
deciders: ejay-detera
scope: [src-tauri/src/lib.rs, src-tauri/src/mover.rs, src-tauri/src/duplicates.rs, src-tauri/capabilities/default.json, docs/security.md]
supersedes: null
---

# ADR-0007: Confirmed Recycle-Bin Subject-Folder Deletion and Main-Window IPC ACLs

## Context & Problem Statement

`docs/security.md` documented manual Recycle-Bin deletion for `_Duplicates/` only, while the shipped **Subject rules** view also allows users to send a subject folder inside `I-Ligpit Library` to the Windows Recycle Bin (`delete_subject_folder`). In addition, custom Tauri commands registered globally in `generate_handler![]` did not verify the calling webview window label, and `capabilities/default.json` granted broad `opener:default` (including `http:`/`https:`/`mailto:` URL opening) when `main` only uses Explorer reveal.

## Decision

1. **Keep confirmed Recycle-Bin-only subject-folder deletion (`main` window only):**
   - `delete_subject_folder` stays enabled in `RulesView` behind explicit inspection and confirmation, strictly rejects `Not sure`, `_Duplicates`, symlinks, and any path outside `destination_root`, and sends the folder to the Windows Recycle Bin (`FOF_ALLOWUNDO | FOF_WANTNUKEWARNING`).
   - On success, affected `HashIndex` paths under the deleted folder are removed and affected `HistoryEntry` items are marked `undone` with reason `"folder '<name>' moved to Recycle Bin"` so no broken Undo buttons or stale hashes remain.
   - `remove_empty_subdirs` skips symlinks and directory junctions (`file_type.is_symlink()`).
2. **Enforce per-window IPC ACLs and narrow opener permissions:**
   - All destructive or administrative commands (`delete_subject_folder`, `restore_and_delete_subject_folder`, `reverse_all_moves_to_downloads`, `delete_duplicate_file`, `assign_*`, `set_destination_root`, `*_watched_dir*`, `*_rule`, `create_subject_folder`, `set_shortcut_enabled`, `set_autostart`, `inspect_*`) check `window.label() == "main"` before reading or mutating state, isolating `mascot` and `popover` companion windows.
   - Replace `opener:default` in `src-tauri/capabilities/default.json` with `opener:allow-reveal-item-in-dir` (opening the library root continues to run from Rust).

## Options Considered & Rejected

- **Restrict `delete_subject_folder` to empty folders only (rejected):** Duplicates the existing **Move files to Downloads & delete** flow and breaks an already-shipped user workflow documented in `overview.md`.
- **Keep `opener:default` and open IPC commands across all windows (rejected):** Unnecessary blast radius if a companion webview were ever compromised.

## Consequences & Verification

- **Positive:** `docs/security.md` matches shipped behavior, deleted subject folders leave zero stale Undo/hash state, and `mascot`/`popover` cannot invoke destructive admin IPC.
- **Accepted trade-off:** Destructive IPC calls from non-`main` windows return a typed error; adding future admin actions to `popover` requires explicit review here.
- **Mechanical check (Trust Pyramid):** `require_main_label_rejects_companion_windows` unit test, `mover::tests::inspect_delete_restore_folder_and_reverse_all_stay_safe` history/hash cleanup assertions, `cargo clippy -- -D warnings`, `cargo test`, and `node scripts/check-docs.mjs --mode=project`.
- **Revisit trigger:** If companion windows gain rule or folder editing controls.
