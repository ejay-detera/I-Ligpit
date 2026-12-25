# Architecture: I-Ligpit

**Updated:** 2026-12-25 · **Source of truth:** [`foundation.md`](foundation.md) · **Decisions:** [`adr/README.md`](adr/README.md)

> **Map, not encyclopedia.** Point to real manifests, configs, and code—never duplicate crate/npm version tables here.

## 1. Inverse Trust Pyramid

1. **Architecture & Types:** Rust `Result<T, AppError>` + strict TypeScript + Tauri capability allowlist + offline CSP.
2. **Static Checks:** `tsc`, `cargo clippy -- -D warnings`, `scripts/check-docs.mjs --mode=project`.
3. **Automated & Runtime Tests:** Rust unit/temp-dir tests for watcher, mover, duplicates, undo, and classifier + live Windows tray checks.
4. **Prose:** `AGENTS.md` and `docs/adr/` only for durable judgment calls.

## 2. System Topology

```mermaid
flowchart LR
  FS["Watched Folders\n(Downloads + Screenshots)"] --> W["watcher.rs\n(stability + ignore partials)"]
  W --> D["duplicates.rs\n(SHA-256 index)"]
  W --> C["classifier.rs + extractor.rs\n(filename -> PDF -> WinOCR in-RAM)"]
  D --> M["mover.rs\n(atomic move / collision / Not sure / Dry-run)"]
  C --> M
  M --> H["history.rs\n(atomic JSON undo log, no OCR text)"]
  UI["React UI (src/)\nstrict offline CSP"] <-->|"typed Tauri invoke / events"| H
```

- **Load-bearing trust decision:** All filesystem access, hashing, OCR, rule evaluation, and moves run in the Rust core (`src-tauri/src/`). The React webview never gets raw filesystem/shell permissions.
- **Privacy boundary:** Zero outbound network crates or HTTP calls; OCR text is dropped right after rule matching.

## 3. Code & Contract Pointers

| Concern | Authoritative location |
|---|---|
| Frontend manifest & lockfile | `package.json`, `pnpm-lock.yaml` (created on `pnpm install`) |
| Rust manifest & lockfile | `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` (created on `cargo check`) |
| Window, bundle & offline CSP | `src-tauri/tauri.conf.json` |
| Webview IPC capability allowlist | `src-tauri/capabilities/default.json` |
| Rust entry point & commands | `src-tauri/src/lib.rs`, `src-tauri/src/main.rs` |
| React entry point, views & styles | `src/App.tsx`, `src/views/`, `src/App.css` |
| Feature map & planned modules | [`prd.md`](prd.md) §1 |

## 4. Error Handling Standard

- **Rust backend:** return typed `Result<T, AppError>` serialized cleanly to IPC callers; never `unwrap()` or panic on user files, locked handles (`EBUSY` / `ERROR_SHARING_VIOLATION`), corrupt PDFs, or missing OCR packs.
- **Filesystem safety:** bounded retry on Windows file locks; cross-volume fallback (copy → verify byte length → remove source); never overwrite existing files; refuse any path escaping configured roots.
- **React UI:** explicit loading, empty, error, and retry/Undo states.
- **Tests:** ≥ 1 negative/failure test per new feature in `src-tauri/`.

## 5. Key Constraints & Debt

- Target **Windows 10/11** only in v1 (`ADR-0001`).
- Native `Windows.Media.Ocr` depends on at least one installed Windows OCR language pack (`en-US` verified on dev machine); gracefully fall back to `Not sure/` when missing.
- Plain JSON state in app data dir (`ADR-0002`); upgrade trigger: >100 ms load/save latency.
