# Architecture & Decision Records: I-Ligpit

Primary decision memory for humans and AI agents. Before editing a subsystem, check the **Scoped Index** below for ADRs matching that path. Follow `accepted` ADRs; do not re-propose rejected options without new evidence.

## 1. Where Should This Rule or Rationale Live?

| Situation | Put it here |
|---|---|
| Invalid state or bad boundary | Rust/TS types, `tauri.conf.json` CSP, or `capabilities/` |
| Recurring review catch | `clippy` rule, static check, or automated test |
| Durable or cross-cutting choice | **New ADR here** (`ADR-NNNN-short-title.md`) |
| Small, reversible implementation choice | PR description |
| Temporary workaround | `shortcut: <limit>, <upgrade trigger>` |
| Explaining *what* a line does | Nowhere — delete the comment and name clearly |

## 2. Rules

1. One decision per file: `ADR-NNNN-short-title.md` copied from [`ADR-0000-template.md`](ADR-0000-template.md).
2. Required YAML frontmatter: `id`, `status`, `date`, `scope`, `supersedes`.
3. Never edit an `accepted` ADR body; write a new ADR with `supersedes: ADR-NNNN` and change only the old ADR's `status` to `superseded`.
4. Add every new ADR to the Scoped Index below (`scripts/check-docs.mjs` enforces sync).

## 3. Scoped Index

| ID | Title | Status | Scope | Date | Supersedes |
|---|---|---|---|---|---|
| `ADR-0001` | [Use Tauri v2 (Rust + React/TS) for SnapShelf MVP](ADR-0001-tauri-v2-desktop-stack.md) | accepted | `src-tauri/`, `src/`, `package.json` | 2026-12-23 | — |
| `ADR-0002` | [Enforce 100% On-Device Privacy and Non-Destructive File Sorting](ADR-0002-on-device-privacy-and-safe-sorting.md) | accepted | `src-tauri/`, `docs/security.md`, `docs/prd.md` | 2026-12-23 | — |
| `ADR-0003` | [Separate `SnapShelf/` Root, Review Notifications, and Deletable Starter Presets](ADR-0003-snapshelf-root-and-starter-presets.md) | accepted | `src-tauri/src/config.rs`, `src-tauri/src/mover.rs`, `docs/foundation.md`, `docs/prd.md` | 2026-12-24 | — |
| `ADR-0004` | [Add Snappy 3D Desktop Mascot, Quick Helper Popover, Batch Drop-to-Sort, and Brand Refresh](ADR-0004-snappy-mascot-and-brand-refresh.md) | accepted | `src-tauri/src/mascot.rs`, `src-tauri/src/mover.rs`, `src-tauri/capabilities/`, `src/mascot/`, `src/popover/`, `src/App.css` | 2026-12-24 | — |
| `ADR-0005` | [Add Daily-Driver Tauri Plugins, Watched Folder Hot-Reload, Opt-In Keyword Learning, and Windows-Only Installer Targets](ADR-0005-daily-driver-plugins-and-watched-folders.md) | accepted | `src-tauri/src/config.rs`, `src-tauri/src/classifier.rs`, `src-tauri/src/lib.rs`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `src-tauri/capabilities/default.json`, `src/App.tsx` | 2026-12-24 | — |
| `ADR-0006` | [Low-Load Async Scanning, Disk Sync, `Not sure/` Re-Scan, Recycle-Bin Duplicate Cleanup, and Rebrand to I-Ligpit (Iggy)](ADR-0006-async-scan-rescan-duplicate-actions-and-iligpit-brand.md) | accepted | `src-tauri/src/duplicates.rs`, `src-tauri/src/mover.rs`, `src-tauri/src/config.rs`, `src-tauri/src/lib.rs`, `src/App.tsx`, `docs/` | 2026-12-24 | — |
| `ADR-0007` | [Confirmed Recycle-Bin Subject-Folder Deletion and Main-Window IPC ACLs](ADR-0007-subject-folder-recycle-and-window-ipc-acl.md) | accepted | `src-tauri/src/lib.rs`, `src-tauri/src/mover.rs`, `src-tauri/src/duplicates.rs`, `src-tauri/capabilities/default.json`, `docs/security.md` | 2026-12-25 | — |
| `ADR-0008` | [Skip Undone Files in the Live Watcher Without Blocking Explicit Scans](ADR-0008-skip-undone-files-in-watcher.md) | superseded | `src-tauri/src/lib.rs`, `src-tauri/src/mover.rs` | 2026-12-26 | — |
| `ADR-0009` | [Preserve Restored Files Across Live Watcher and Scan Now](ADR-0009-preserve-restored-files-across-watcher-and-scan.md) | accepted | `src-tauri/src/lib.rs`, `src/views/viewUtils.tsx` | 2026-12-28 | `ADR-0008` |
