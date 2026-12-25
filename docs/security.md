# Security & Privacy: I-Ligpit

**Updated:** 2026-12-25 · **Risk tier:** `Medium` (local filesystem access + sensitive screenshot OCR) · **Owner:** ejay-detera · **Source of truth:** [`foundation.md`](foundation.md)

> Concrete controls and verification status. Never claim the app "is secure". **Zero outbound network calls, zero telemetry, zero OCR text stored on disk.**

## 1. Trust Boundaries & Enforcement

| Boundary | Enforcement mechanism | Verified by |
|---|---|---|
| React webview → Rust core | Typed Tauri `invoke` commands + scoped allowlists (`default.json` grants `opener:allow-reveal-item-in-dir` and `dialog:allow-open` on `main` only; destructive/admin commands reject non-`main` window labels; `mascot.json` & `popover.json` stay locked) | PR #4, PR #5, `ADR-0007` |
| Webview → Network | Production CSP in `src-tauri/tauri.conf.json`: `connect-src 'self' ipc: http://ipc.localhost` | Config set (Phase 0); runtime check pending Phase 3 |
| Rust backend → Network | **No HTTP client crates** permitted in `src-tauri/Cargo.toml` | PR review / `Cargo.lock` inspection |
| Rust backend → Filesystem | Canonicalize paths; restrict moves strictly to configured source & destination roots; reject `..`/symlink escapes; never auto-delete | Negative tests planned (Phase 1) |
| OCR / PDF pipeline → Logs / Disk | Extracted text lives in RAM only during rule matching, then drops; history JSON stores metadata + SHA-256 only | Unit test planned (Phase 1–2) |

## 2. Assets & Data Classification

| Asset | Class | Stored in | Retention |
|---|---|---|---|
| Student files (PDFs, images, docs) | Restricted (user-owned) | User's watched/subject folders | Never auto-deleted by I-Ligpit |
| Extracted screenshot/PDF text | Secret / Restricted | RAM only (ephemeral) | Dropped immediately after matching |
| Rules, SHA-256 hash index, Undo move log | Internal (local paths + hashes) | OS app data dir (`userData`) | User-controlled; clearable from UI |

## 3. Authorization Matrix

Local single-user desktop app (no remote accounts, no multi-tenant backend).

| Action | Local User (UI) | Webview (untrusted JS) | Remote / Network | Scope |
|---|:---:|:---:|:---:|---|
| Trigger move / undo / edit rules | Allow | Conditional (typed IPC only) | Deny | Configured roots only |
| Delete user file or subject folder | Manual Recycle-Bin only for `_Duplicates/` files and confirmed `main`-window subject folders (excluding `Not sure` & `_Duplicates`) | Deny (path-locked + `main`-window ACL) | Deny | Never auto-deleted (`ADR-0002`, `ADR-0006`, `ADR-0007`) |
| Send outbound HTTP request | Deny | Deny (CSP) | Deny | Hard invariant (`ADR-0002`) |

## 4. Supply Chain & Input Safety

- **Untrusted file content:** filenames, PDF text, and OCR text may contain arbitrary strings (including HTML/script payloads). Render strictly as escaped text in React — never `dangerouslySetInnerHTML`.
- **Untrusted files:** guard against huge files (size/page cap for PDFs & OCR timeout) and corrupt image/PDF headers so malformed downloads cannot hang the watcher or exhaust RAM.
- **Dependencies:** commit `pnpm-lock.yaml` and `src-tauri/Cargo.lock`; review every new crate for network or telemetry capabilities before adding.

## 5. High-Risk Change Gate & Review Status

PRs touching **CSP, `capabilities/`, path-validation/mover logic, duplicate handling, or new crates with network/fs rights** always pause for human review—even when targeting `staging`.

| Review | Status | Date / Evidence |
|---|---|---|
| Initial privacy & CSP baseline | Set (unverified at runtime) | 2026-12-23 (`src-tauri/tauri.conf.json`) |
| Path-escape & no-OCR-leak tests | Passed (Phase 1–2 engine) | 2026-12-24 (`cargo test`: `rejects_source_outside_configured_roots`, `rejects_invalid_and_reserved_folder_names`, `ocr_text_is_never_persisted_in_history_json`, `returns_error_on_corrupt_pdf_and_none_from_wrapper`, `ocr_returns_error_on_corrupt_image_and_none_from_wrapper`) |
| OS Drop-to-Sort (`mascot`) → Filesystem | Native Rust `WindowEvent::DragDrop` only (no arbitrary-path JS IPC); caps at 10 files; blocks folders, partials, protected Windows system roots, and `I-Ligpit/` self-drops; `user_dropped` Undo refuses silent overwrite | Unit tests (`mover::tests::drop_batch_caps_at_ten_skips_folders_partials_and_system_paths`, `user_dropped_file_sorts_and_undoes_safely_without_overwriting`) |
| Daily-driver plugins (`dialog`, `global-shortcut`, `autostart`) | Zero new HTTP/telemetry crates in `Cargo.lock`; `autostart` defaults to `false`; learning-loop suggestions read filename stems only (zero OCR text) | Unit tests (`config::tests::watched_dir_validation_*`, `classifier::tests::suggest_keyword_*`) |
| Manual Recycle-Bin actions & per-window IPC ACLs | `SHFileOperationW` (`FOF_ALLOWUNDO \| FOF_WANTNUKEWARNING`, Recycle Bin only) strictly canonicalized inside `_Duplicates/` or validated subject folders; rejects `..`, reserved folders, symlinks, and non-`main` callers; zero automatic deletion | Unit & negative tests (`duplicates::tests::bounded_hash_skips_files_exceeding_byte_limit`, `mover::tests::duplicate_move_and_recycle_delete_enforce_duplicates_boundary`, `mover::tests::inspect_delete_restore_folder_and_reverse_all_stay_safe`, `tests::require_main_label_rejects_companion_windows`) |
| Dependency audit (`pnpm audit` / `cargo audit`) | Not run | — |
