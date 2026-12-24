---
id: ADR-0004
status: accepted
date: 2026-12-24
deciders: ejay-detera
scope: [src-tauri/src/mascot.rs, src-tauri/src/config.rs, src-tauri/src/mover.rs, src-tauri/src/history.rs, src-tauri/src/lib.rs, src-tauri/tauri.conf.json, src-tauri/capabilities/, src/mascot/, src/popover/, src/assets/, src/components/Icons.tsx, src/App.css]
supersedes: null
---

# ADR-0004: Add Snappy 3D Desktop Mascot, Quick Helper Popover, Batch Drop-to-Sort, and Brand Refresh

## Context & Problem Statement

SnapShelf currently operates through a Windows system tray icon and a single `960×640` management window (`main`). Students working across browsers, slides, and Desktop want a calm, glanceable desktop companion ("Snappy") that sits unobtrusively above the taskbar, responds to real sorting events, lets them open a compact helper popover or drop stray files directly onto it without leaving their workflow, and serves as SnapShelf's visual identity (face logo, Windows icons, and harmonized UI accent).

This introduces new trust boundaries and UX trade-offs: always-on-top transparent rendering on Windows, an extra `popover` window, OS drag-and-drop of files located outside configured `watched_dirs`, a third-party 3D library (`three`), and subtle character motion alongside `docs/dsd.md` §2's ban on decorative looping animations.

## Decision

1. **Three least-privilege windows (`main`, `mascot`, `popover`):**
   - `main` (`index.html`, `960×640`) remains the full management interface. After first run (`first_run_completed: true`), SnapShelf launches Snappy-first with `main` hidden until requested.
   - `mascot` (`mascot.html`, `124×144`) is a transparent, frameless, shadowless, always-on-top, non-taskbar window hosting a bracket-free procedural Three.js Snappy figurine (`low-power` GPU, adaptive `0/24/60 FPS`, automatic 2D SVG fallback on WebGL failure or `prefers-reduced-motion`). Scoped capability `capabilities/mascot.json` grants only `core:default` and `core:window:allow-start-dragging`.
   - `popover` (`popover.html`, `336×390`) is a lightweight non-3D helper card anchored near Snappy with a prominent **Open full app** action, quick toggles, last 3 moves + Undo, and batch drop feedback. Scoped capability `capabilities/popover.json` grants only `core:default`.
2. **Rust-only OS Batch Drop-to-Sort (`MAX_DROP_BATCH = 10`):**
   - Webview JS receives zero filesystem-path commands. File drops are handled exclusively via Tauri's native OS `WindowEvent::DragDrop` on the `mascot` window inside a background worker capped at 10 files per drop (`max 4` scoped extraction threads after lock-free filename matching).
   - Drops reject directories, incomplete downloads, protected Windows system roots (`C:\Windows`, `Program Files`, `Program Files (x86)`, `ProgramData`, `AppData`), and paths already inside `destination_root`.
   - Intentional drops proceed even when automatic watching is paused, still respect `dry_run`, drop extracted text from RAM immediately, and stamp `user_dropped: true` so `undo_entry` can safely restore them to their recorded original path without weakening automatic watcher root enforcement.
3. **Snappy's face brand identity & harmonized WCAG Snappy Blue tokens:**
   - Replace `BrandMark`, HTML favicons, and `src-tauri/icons/*` with Snappy's face (static high-contrast tray icon in v1), omitting the outer orange corner brackets from the concept sketch.
   - Shift `--accent` in `src/App.css` from forest green to WCAG-passing Snappy Blue (`#245FBD` light / `#6BA5F7` dark) so UI controls match the mascot and logo.
4. **Scoped exception to `docs/dsd.md` §2 motion rule:**
   - Permit calm ambient idle breathing and brief event-driven reactions exclusively inside the `mascot` companion window, strictly gated by `prefers-reduced-motion`, fullscreen auto-tuck (`SHQueryUserNotificationState`), `0 FPS` sleep when paused/hidden, and a 1-click Hide/Disable control.
5. **100% offline & zero OCR text leakage preserved:**
   - `three` is bundled locally by Vite; `tauri.conf.json` offline CSP remains unchanged. `mascot` and `popover` subscribe only to metadata events and never receive or persist PDF/OCR text.

## Options Considered & Rejected

- **Single resizable transparent window combining Snappy + popover (rejected):** Causes DWM flicker/layout jumps on Windows and forces Three.js to stay loaded for popover-only interactions.
- **`@react-three/fiber` + `@react-three/drei` (rejected):** Unnecessary React 19 / Vite 8 / TypeScript 6 peer-dependency churn and larger bundle versus a focused vanilla `three` rig controller.
- **Accepting arbitrary file paths via JS `invoke` command for Drop-to-Sort (rejected):** Widens the untrusted webview IPC surface; native Rust `WindowEvent::DragDrop` guarantees drops originate from an OS drag gesture.
- **Allowing outer orange viewfinder brackets around Snappy (rejected):** Removed per owner direction for a cleaner silhouette on the Windows desktop and icons.

## Consequences & Verification

- **Positive:** Cohesive desktop companion and brand identity, low idle GPU/RAM footprint, zero extra Rust crates for batch extraction or fullscreen detection, and preserved privacy/safety invariants from `ADR-0002`.
- **Accepted trade-off:** Slightly more window-management code across 3 windows and a human security review gate on `staging` PRs touching `tauri.conf.json`, `capabilities/`, and `mover.rs`.
- **Mechanical check (Trust Pyramid):** `capabilities/mascot.json` & `popover.json` allowlists, offline CSP check, `cargo test` negative tests (batch cap, system-path rejection, `user_dropped` overwrite protection, outer-edge clamp vs inter-monitor seam), `cargo clippy -- -D warnings`, `pnpm build`, and `node scripts/check-docs.mjs --mode=project`.
- **Revisit trigger:** If Windows WebView2 memory/GPU overhead exceeds expectations, if a custom Blender `.glb` asset replaces the procedural rig, or if `MAX_DROP_BATCH = 10` proves too restrictive after dogfooding.
