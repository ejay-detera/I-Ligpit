---
id: ADR-0006
status: accepted
date: 2026-12-24
deciders: ejay-detera
scope: [src-tauri/src/duplicates.rs, src-tauri/src/mover.rs, src-tauri/src/config.rs, src-tauri/src/lib.rs, src-tauri/Cargo.toml, src/App.tsx, src/popover/PopoverApp.tsx, docs/]
supersedes: null
---

# ADR-0006: Low-Load Async Scanning, Disk Sync, `Not sure/` Re-Scan, Recycle-Bin Duplicate Cleanup, and Rebrand to I-Ligpit (Iggy)

## Context & Problem Statement

Real-world testing on a 682-file `Downloads/` folder revealed two operational gaps and one brand collision:
1. Synchronous `scan_now` blocked the IPC thread while holding `ManagedState` during serial SHA-256 hashing (uncapped on multi-GB files), PDF parsing, and Windows OCR, causing Windows to force-close the app before `history.json` was saved and leaving **Needs Review**, **Duplicates**, and **Activity** blank despite 525 files on disk.
2. Users needed to manually clean up or relocate reviewed files inside `_Duplicates/` and re-scan `Not sure/` after adding new subject rules.
3. "SnapShelf" collides with existing tools; the owner renamed the repository and product to **I-Ligpit** (`https://github.com/ejay-detera/I-Ligpit.git`) and the desktop mascot to **Iggy**.

## Decision

1. **Low-load async background scanner & lock-free live watcher:**
   - Move `scan_now` and `rescan_not_sure` to a single background thread running at Windows `THREAD_PRIORITY_BELOW_NORMAL` (`Win32_System_Threading`), returning immediately to the UI with live `snapshelf://scan-progress` updates and an atomic `cancel_scan` flag.
   - Perform SHA-256, PDF parsing, and Windows OCR strictly outside the `ManagedState` mutex (in both manual scans and the live folder watcher), cap each scan batch at `50` files with `45 ms` breather pacing between heavy extractions, cap full SHA-256 hashing at `100 MB` (`sha256_file_bounded`), and checkpoint `hashes.json` + `history.json` atomically every `5` files plus on cancel/finish.
2. **Disk reconciliation & pagination:**
   - Reconcile lightweight directory listings of `Not sure/` and `_Duplicates/` into `AppSnapshot` (`from_disk: true`, zero hashing/OCR) so existing disk files always appear accurately, paginated at `50` rows per page in the UI.
3. **Manual duplicate cleanup (Recycle-Bin-only) & `Not sure/` re-scan:**
   - Keep `ADR-0002`'s hard ban on **automatic** deletion intact. Allow explicit user-initiated duplicate removal **only** for paths canonicalized strictly inside `_Duplicates/`, gated by 2-step UI confirmation, and sent exclusively to the **Windows Recycle Bin** via Win32 `SHFileOperationW` (`FOF_ALLOWUNDO`) — never permanent unrecoverable deletion.
   - Allow moving reviewed duplicates to any subject folder and async re-scanning of `Not sure/` after adding/editing rules.
4. **Rebrand to I-Ligpit & Iggy:**
   - Rename product to **I-Ligpit** (`identifier: "com.iligpit.app"`, default folder `Documents\I-Ligpit Library`), mascot to **Iggy**, and automatically migrate legacy `%APPDATA%\com.snapshelf.app\` JSON files on first startup if `com.iligpit.app` has no config yet.

## Options Considered & Rejected

- **Multi-threaded full-speed scan across all CPU cores (rejected):** Saturates laptop CPU/fans during class or video playback; a single below-normal-priority paced worker keeps the laptop quiet and responsive.
- **Permanent `fs::remove_file` for manual duplicate deletion (rejected):** Unrecoverable if the user clicks the wrong copy; Recycle Bin (`FOF_ALLOWUNDO`) preserves a safety net.
- **Breaking existing SnapShelf configs on rename (rejected):** One-time migration from `com.snapshelf.app` to `com.iligpit.app` preserves rules, history, and Iggy preferences cleanly.

## Consequences & Verification

- **Positive:** Zero UI freezes on large Downloads folders, crash-safe history persistence, truthful Review/Duplicates counts, manual duplicate ergonomics with Recycle-Bin safety, and a distinctive brand identity (**I-Ligpit** + **Iggy**).
- **Accepted trade-off:** Files larger than `100 MB` skip SHA-256 duplicate indexing (still sorted normally by rules or `Not sure/`).
- **Mechanical check (Trust Pyramid):** Unit and negative tests for `100 MB` hash cap, `_Duplicates/` path-escape rejection on delete/move, `Not sure/` re-scan behavior, disk reconciliation dedup, and legacy config migration; `pnpm build`, `cargo test`, `cargo clippy -- -D warnings`, `scripts/check-docs.mjs --mode=project`, and `impeccable detect --json`.
- **Revisit trigger:** If users request background continuous auto-draining beyond `50` files/click or custom hash size thresholds.
