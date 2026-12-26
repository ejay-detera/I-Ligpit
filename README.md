# I-Ligpit

I-Ligpit (with desktop companion **Iggy**) is an on-device Windows desktop app that watches your Downloads and Screenshots folders, reads filenames/PDF text/screenshot text locally, moves files into subject folders, flags duplicates without auto-deleting, and provides 1-click Undo.

**Privacy guarantee:** 100% on-device processing. No cloud OCR, no LLM APIs, no telemetry, and screenshot OCR text is never written to logs or disk.

## Status

Active build on `staging` (`Tauri v2` + `React 19` + `TypeScript` + `Vite`). See [`docs/prd.md`](docs/prd.md) for the feature map and [`docs/runbook.md`](docs/runbook.md) for setup and commands.

## Quick Start

```powershell
pnpm install
pnpm tauri dev
```

## Checks

```bash
pnpm build
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings
node scripts/check-docs.mjs --mode=project
```

Agent rules and documentation map: [`AGENTS.md`](AGENTS.md).
