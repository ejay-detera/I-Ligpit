# Security & Privacy: I-Ligpit

**Updated:** 2026-12-25 · **Risk tier:** `Medium` (local filesystem access + sensitive screenshot OCR) · **Owner:** ejay-detera · **Source of truth:** [`foundation.md`](foundation.md)

> Concrete controls and verification status. Never claim the app "is secure". **Zero outbound network calls, zero telemetry, zero OCR text stored on disk.**

## 1. Trust Boundaries & Enforcement

| Boundary | Enforcement mechanism | Verified by |
|---|---|---|
| React webview → Rust core | Typed Tauri `invoke` commands + scoped allowlists (`default.json` grants `opener:allow-reveal-item-in-dir` and `dialog:allow-open` on `main` only; destructive/admin commands reject non-`main` window labels; `mascot.json` & `popover.json` stay locked) | PR #4, PR #5, `ADR-0007` |
| Webview → Network | Production CSP in `src-tauri/tauri.conf.json`: `connect-src 'self' ipc: http://ipc.localhost` | Config set (Phase 0); runtime check pending Phase 3 |
| Rust backend → Network | **No HTTP client crates** permitted in `src-tauri/Cargo.toml` | PR review / `Cargo.lock` inspection |
| Rust backend → Filesystem | Canonicalize paths; restrict moves strictly to configured source & destination roots (and explicitly allowlisted dropped files); block env-derived Windows protected paths, `.git` ancestors, `.ssh`/`.aws` segments, and symlinks; never auto-delete | Unit & negative tests (`mover::tests::rejects_source_outside_configured_roots`, `mover::tests::cross_device_move_refuses_overwrite_and_cleans_dest_on_locked_source`, `config::tests::set_destination_root_rejects_git_repo_watched_overlap_and_system_paths`, `config::tests::watched_dir_validation_rejects_system_dest_missing_and_duplicates`) |
| OCR / PDF pipeline → Logs / Disk | Extracted text lives in RAM only during rule matching, then drops; history JSON stores metadata + typed extraction failure notes only; WinRT async ops use bounded timeouts (`10s` per image, `20s` per PDF) | Unit & negative tests (`mover::tests::ocr_text_is_never_persisted_in_history_json`, `classifier::tests::content_match_does_not_echo_sensitive_text_in_reason`, `extractor::tests::encrypted_pdf_reports_encrypted_note_without_panicking`) |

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
| Corrupt startup state & single-instance recovery | `tauri-plugin-single-instance`; corrupt config/history/hash JSON backed up to `*.corrupt-<ts>.bak`; `fs::rename` retries; monotonic `snapshot_seq` guards stale state snapshots | Unit tests (`config::tests::read_json_or_recover_backs_up_corrupt_file_and_returns_defaults`, `config::tests::write_json_atomic_retries_lock_errors_and_cleans_up_on_persistent_failure`) |
| Bounded OCR & watcher concurrency safety | `InFlightSet` RAII path leases, 400 ms debounce, exponential backoff `RetryQueue`, cancellable hashing, `10s`/`20s` WinRT OCR timeout with `Cancel()`, top-4 PDF image cap, and typed `ExtractionNote` without leaking text | Unit tests (`watcher::tests::*`, `duplicates::tests::cancellable_hash_stops_on_signal_and_matches_when_uncancelled`, `extractor::tests::select_top_pdf_image_indices_prefers_largest_and_filters_small_icons`, `mover::tests::extraction_note_appears_in_not_sure_reason_without_leaking_text`) |
| Dependency audit (`pnpm audit` / `cargo audit`) | Not run | — |
