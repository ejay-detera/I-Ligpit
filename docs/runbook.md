# Runbook: I-Ligpit

**Updated:** 2026-12-23 · **Owner:** ejay-detera · **Source of truth:** [`foundation.md`](foundation.md)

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
pnpm build
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings
node scripts/check-docs.mjs --mode=project
pnpm tauri build
```

## 4. Environments, Distribution & Rollback

| Environment | Exists? | Trigger / target | Notes |
|---|:---:|---|---|
| Local dev | yes | `pnpm tauri dev` | Scaffolded (Phase 0) |
| CI | yes (workflow file) | `.github/workflows/ci.yml` on `staging` / `main` | Needs remote GitHub repo to execute remotely |
| Packaged Windows release | no (Phase 4) | `main` (human-gated) → `pnpm tauri build` | Code-signing cert `TBD` (`foundation.md` Q3) |

- **Rollback:** revert commit via PR on `staging`/`main`; user-level file moves revert immediately via in-app **Undo** (`ADR-0002`).
- **Irreversible commands:** never run destructive cleanup against real user `Downloads/` or `Screenshots/` during tests — always use isolated temp directories.

## 5. Known Issues, Doc Drift & Shortcuts

| # | Item | Impact | Owner | Status |
|---|---|---|---|---|
| 1 | Core engine, Iggy 3D companion (`PR #4`), Daily-Driver Power Pack (`PR #5`–`PR #7`), Low-Load Async Scan / Disk Sync / Re-Scan / Duplicate Recycle Bin (`PR #8`), and I-Ligpit/Iggy rebrand complete | Live Windows soak + code-signing cert (`foundation.md` Q3) remaining | ejay-detera | Open |
| 2 | `src-tauri/tauri.conf.json` narrowed to Windows targets `["nsis", "msi"]` | Verified via `pnpm tauri build` | ejay-detera | Resolved |
| 3 | GitHub remote connected (`https://github.com/ejay-detera/I-Ligpit.git`) | Active PR workflow targeting `staging` | ejay-detera | Resolved |
