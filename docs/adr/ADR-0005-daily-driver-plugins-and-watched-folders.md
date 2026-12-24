---
id: ADR-0005
status: accepted
date: 2026-12-24
deciders: ejay-detera
scope: [src-tauri/src/config.rs, src-tauri/src/classifier.rs, src-tauri/src/lib.rs, src-tauri/Cargo.toml, src-tauri/tauri.conf.json, src-tauri/capabilities/default.json, src/App.tsx]
supersedes: null
---

# ADR-0005: Add Daily-Driver Tauri Plugins, Watched Folder Hot-Reload, Opt-In Keyword Learning, and Windows-Only Installer Targets

## Context & Problem Statement

With Snappy (`ADR-0004`) merged into `staging`, students need daily-driver ergonomics to use SnapShelf comfortably without editing JSON files: adding custom watched folders (including OneDrive-redirected Screenshots), testing rules safely before moving files, teaching SnapShelf a keyword when reassigning a `Not sure/` file, summoning Snappy with a keyboard shortcut (`Alt+Shift+S`), undoing via `Ctrl+Z`, opting into Windows login autostart, and packaging clean Windows installers (`nsis`/`msi`).

Adding Tauri v2 plugins touches `Cargo.toml`, `capabilities/default.json`, and `tauri.conf.json`, so the trust boundary must stay minimal and strictly offline (`ADR-0002`).

## Decision

1. **Three official zero-network Tauri v2 plugins:**
   - `tauri-plugin-dialog`: grants only `"dialog:allow-open"` on the `main` window (`capabilities/default.json`) for native Windows directory picking; `mascot` and `popover` receive zero dialog permissions.
   - `tauri-plugin-global-shortcut`: driven strictly in Rust for the fixed default hotkey `Alt+Shift+S` (toggleable in Settings). Registration conflicts degrade gracefully into a visible status notice without failing startup.
   - `tauri-plugin-autostart`: driven strictly in Rust and **disabled by default** (`false`) until the user explicitly opts in from **Settings**.
2. **Safe custom watched folders + hot-reload watcher:**
   - First-run detection checks `Downloads`, `Pictures\Screenshots`, and `%OneDrive%\Pictures\Screenshots` (deduplicated via canonical path).
   - Runtime additions reject drive roots, protected Windows system roots, `destination_root` or any subdirectory inside `SnapShelf/`, nonexistent directories, and duplicates, then rebuild the `notify` watcher immediately.
3. **Deterministic, privacy-safe learning loop & Rule Test Sandbox:**
   - Keyword suggestions inspect **filename stems only** (never OCR/PDF text) and default to an **unchecked opt-in** checkbox when reassigning `Not sure/` items. Accepted keywords append deduplicated to an existing folder rule or create a new enabled rule targeting that folder.
   - `preview_rule_match` evaluates `classify_file` directly in memory with zero disk I/O.
4. **Windows-only installer bundling:**
   - Narrow `bundle.targets` in `src-tauri/tauri.conf.json` from `"all"` to `["nsis", "msi"]` matching v1's Windows 10/11 target (`ADR-0001`).

## Options Considered & Rejected

- **Custom live keyboard-shortcut recorder in v1 (rejected):** Adds OS key-capture edge cases (accidentally binding `Ctrl+C`/`Win+L`); fixed `Alt+Shift+S` with a clean enable/disable toggle avoids lockouts.
- **Pre-checking the keyword-learning box (rejected):** Risk of creating overly broad rules from accidental clicks on one-off filenames like `document_final.pdf`.
- **Enabling Windows autostart by default (rejected):** Surprising behavior for a local student utility; explicit opt-in builds trust.
- **Using OCR text for keyword suggestions (rejected):** Violates `ADR-0002` privacy guarantee keeping extracted text ephemeral in RAM only.

## Consequences & Verification

- **Positive:** Smooth everyday usability, zero config-file editing, clean Windows installers, and preserved on-device privacy/security invariants.
- **Accepted trade-off:** Three new official Tauri plugin crates (audited for zero new outbound HTTP dependencies) and a human security review gate on `staging` PRs.
- **Mechanical check (Trust Pyramid):** `capabilities/default.json` allowlist, `cargo test` negative tests (watched-folder safety rejections, OneDrive dedup, noise-only filename suggestions, duplicate keyword dedup, zero-I/O rule preview), `cargo clippy -- -D warnings`, `pnpm build`, `pnpm tauri build`, and `node scripts/check-docs.mjs --mode=project`.
- **Revisit trigger:** If users request customizable global shortcut chords or macOS/Linux installer targets.
