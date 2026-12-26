# Runbook: I-Ligpit

**Updated:** 2026-12-25 · **Owner:** ejay-detera · **Source of truth:** [`foundation.md`](foundation.md)

> Operational reality only. I-Ligpit is a local-first desktop app with no backend server, no production cloud, and no telemetry.

## 1. Local Setup & Fast Feedback

Verified dev prerequisites: Node `v22.14.0`, `pnpm`, Rust `1.100.1` (`stable-x86_64-pc-windows-msvc`), VS 2022 Community MSVC (`14.44.35207`), Windows SDK `10.0.26100.0`, WebView2 `159.0.4402.72`, Windows OCR language pack `en-US`.

```powershell
# If cargo is not yet on PATH in an older shell:
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
pnpm install
pnpm tauri dev
```

- **Observable dev feedback:** Vite HMR serves the UI on `http://localhost:1420`; Rust logs print to the terminal running `pnpm tauri dev` (never log OCR text or screenshot content).

## 2. Environment Variable Names

None required — I-Ligpit runs 100% offline with zero API keys or secrets.

## 3. Verification & Build Commands

```bash
pnpm test
pnpm build
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings
node scripts/check-docs.mjs --mode=project
pnpm tauri build
```

- **Windows `link.exe` / DLL-lock troubleshooting:** If Git/Laragon (`usr\bin\link.exe`) appears ahead of MSVC Build Tools on `PATH`, `cargo test` picks GNU `link.exe` and fails to link. Run Cargo from **Developer PowerShell for VS**, or initialize `vcvars64.bat` and prepend MSVC `VC\Tools\MSVC\<ver>\bin\Hostx64\x64` to `PATH`. If `pnpm tauri dev` or `rust-analyzer` holds proc-macro DLL locks (`LNK1104`) in `src-tauri/target`, pass `--target-dir src-tauri/target/verify` (gitignored).

## 4. Environments, Distribution & Rollback

| Environment | Exists? | Trigger / target | Notes |
|---|:---:|---|---|
| Local dev | yes | `pnpm tauri dev` | Scaffolded (Phase 0) |
| CI | yes | `.github/workflows/ci.yml` on PR / push to `staging` & `main` | Runs `docs-and-frontend` (`check-docs`, `pnpm test`, `pnpm build`) + `rust-windows` (`clippy`, `cargo test`) |
| Packaged Windows release | no (Phase 4) | `main` (human-gated) → `pnpm tauri build` | Code-signing cert `TBD` (`foundation.md` Q3) |

- **Rollback:** revert commit via PR on `staging`/`main`; user-level file moves revert immediately via in-app **Undo** (`ADR-0002`).
- **Irreversible commands:** never run destructive cleanup against real user `Downloads/` or `Screenshots/` during tests — always use isolated temp directories.

## 5. Known Issues, Doc Drift & Shortcuts

| # | Item | Impact | Owner | Status |
|---|---|---|---|---|
| 1 | Core engine, Iggy 3D companion (`PR #4`), Daily-Driver Power Pack (`PR #5`–`PR #7`), Low-Load Async Scan / Re-Scan (`PR #8`), and QA hardening slices (`PR #16`–`PR #25`) complete | Live Windows soak (drag reliability, multi-monitor DPI, removable-drive Recycle Bin prompt) + code-signing cert (`foundation.md` Q3) remaining | ejay-detera | Open |
| 2 | Remaining `snappy` identifiers/asset filenames (`src/mascot/`, `src/assets/snappy-face.svg`) | Cosmetic internal naming only; user-visible copy uses I-Ligpit / Iggy | ejay-detera | Backlog |
| 3 | `src-tauri/tauri.conf.json` narrowed to Windows targets `["nsis", "msi"]` | Verified via `pnpm tauri build` | ejay-detera | Resolved |
| 4 | GitHub remote connected (`https://github.com/ejay-detera/I-Ligpit.git`) | Active PR workflow targeting `staging` | ejay-detera | Resolved |
