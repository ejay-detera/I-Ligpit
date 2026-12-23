---
id: ADR-0001
status: accepted
date: 2026-12-23
deciders: ejay-detera
scope: [src-tauri/, src/, package.json]
supersedes: null
---

# ADR-0001: Use Tauri v2 (Rust + React/TS) for SnapShelf MVP

## Context & Problem Statement

SnapShelf is a background Windows desktop utility that watches Downloads and Screenshots, hashes files, reads PDFs, and runs screenshot OCR continuously while students study. Electron is familiar JS/TS end to end, but bundles Chromium and has higher idle RAM and installer size. Locally, Node `v22.14.0`, `pnpm`, WebView2 `159.0.4402.72`, Rust `1.100.1` (`x86_64-pc-windows-msvc`), MSVC `14.44`, Windows SDK `10.0.26100.0`, and `Windows.Media.Ocr` (`en-US`) are all installed and verified.

## Decision

Build SnapShelf MVP with **Tauri v2** (Rust backend in `src-tauri/` + React 19 / TypeScript / Vite UI in `src/`). Target Windows 10/11 only for v1.

## Options Considered & Rejected

- **Tauri v2 (chosen):** Smaller binary and lower idle RAM using system WebView2, direct access to Windows native offline OCR (`Windows.Media.Ocr`), strong compile-time error handling (`Result`), and clean CSP/capability sandboxing.
- **Electron + `electron-vite` (rejected):** Faster initial JS-only start, but ships bundled Chromium (heavier idle footprint for a background student utility) and relies on CPU-heavy `tesseract.js` traineddata or native Node addon rebuilds on Windows.
- **Python desktop wrapper (rejected):** Poorer standalone Windows packaging, weaker UI story, and less alignment with the owner's React/TS workflow.

## Consequences & Verification

- **Positive:** Lighter background resource usage, zero external OCR model downloads, strict Rust type safety, React/TS UI familiarity retained.
- **Accepted trade-off:** Backend logic (watcher, mover, PDF, OCR) is written in Rust, with slightly steeper initial iteration speed than pure JS.
- **Mechanical check (Trust Pyramid):** `pnpm build`, `cargo check`, `cargo test`, `cargo clippy -- -D warnings`, and `.github/workflows/ci.yml`.
- **Revisit trigger:** If Windows OCR accuracy proves unacceptable on student screenshots or macOS/Linux parity becomes urgent.
