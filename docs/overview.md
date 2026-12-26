# I-Ligpit — Complete Overview

**Updated:** 2026-12-25 · **Platform:** Windows 10/11 desktop · **Integration branch:** `staging` · **Version:** `0.1.0`

## 1. What Is I-Ligpit?

I-Ligpit (with its 3D desktop companion **Iggy**) is a 100% on-device Windows desktop utility built for students and young professionals who live out of their `Downloads` and `Screenshots` folders.

When a file finishes saving or is manually scanned/dropped, I-Ligpit inspects the filename, PDF text, or on-device screenshot text (Windows native OCR), moves matching files into subject folders inside `Documents\I-Ligpit Library`, isolates duplicates in `_Duplicates/`, routes uncertain or tied matches to `Not sure/`, and records an atomic history log for 1-click Undo.

### Core Guarantees (Non-Negotiable)

- **100% on-device & zero network:** No cloud OCR, no LLM APIs, no telemetry, no accounts, and no outbound HTTP client crates in `src-tauri/Cargo.toml`. Webview CSP blocks remote `connect-src`.
- **OCR text stays in RAM only:** Extracted PDF/screenshot text is discarded right after rule matching. It is never logged or written to `history.json` or disk.
- **Never auto-delete user files:** Exact SHA-256 duplicates go to `_Duplicates/` for human review. Manual deletion is Recycle-Bin-only (`FOF_ALLOWUNDO`) after 2-step confirmation.
- **Safe uncertainty over reckless guessing:** Low-confidence, unreadable, or tied matches go to `Not sure/` instead of a guessed subject folder.
- **Dry-run first:** First launch defaults to dry-run preview mode so proposed moves are logged without moving files on disk.

### Explicit v1 Non-Goals

- Cloud OCR, remote LLM categorization, or usage telemetry.
- Automatic deletion of files or silent overwrites.
- macOS / Linux builds in v1 (Windows 10/11 WebView2 + `Windows.Media.Ocr` only).
- User accounts, cloud sync, or mobile companion apps.

---

## 2. Features We Already Have

### Auto-Watching & Low-Load Scanning
- **Live folder watcher:** Monitors configured watched folders (default: `Downloads` and detected local/OneDrive `Pictures\Screenshots`) with hot-reload when folders change.
- **Incomplete-download & lock filter:** Ignores `.crdownload`, `.part`, `.tmp`, `.opdownload`, `.partial`, `.download`, `.aria2`, Office `~$` temp files, dotfiles, `desktop.ini`, `Thumbs.db`, and `.DS_Store`. Waits for file size and read handles to stabilize before sorting.
- **Selectable scan source & Settings CRUD:** Choose a specific watched folder or `All watched` from the top bar; add, replace, remove, or reset watched folders to default `Downloads` in Settings.
- **Async background scanner:** Runs `Scan now` and `Not sure/` `Re-scan` on a below-normal priority background thread in batches of `50` files with `45 ms` pacing, Pause/Resume, Stop/Cancel, optional `Scan until done`, live progress modal, and atomic checkpoints every `5` files.

### Strengthened On-Device Classification & OCR
- **Tiered content inspection with shared gate:** Uses `classifier::needs_content_extraction` across live watch, manual scans, re-scans, and drag-and-drop so generic catch-all names (`Screenshot 2026-*.png`, `Lecture_04.pdf`) still run OCR/PDF extraction when a more specific rule can match, while skipping extraction for non-extractable types or already-specific user-rule filename matches.
- **Windows OCR preprocessing:** Respects EXIF orientation, upscales small snips up to `2x` (`<1200 px`), proportionally downscales oversized/tall scrolling screenshots (up to `4096 px` for tall strips, `2600 px` normally), composites transparent pixels over white, detects dark-mode screenshots (`avg_luma < 110`) and inverts colors in RAM (with one alternate-polarity retry if `<15` alphanumeric chars are found), and joins output line by line.
- **PDF normalization & scanned-PDF fallback:** Extracts up to `3` pages via `lopdf`, normalizes ligatures (`fi`/`fl`/`ff`/`ffi`/`ffl`), soft hyphens, and wrapped lowercase hyphenations, and falls back to pure-CPU embedded image OCR (`lopdf::Document::get_page_images`) for image-only scanned PDFs (`DCTDecode`/`JPXDecode` and `FlateDecode` with a `32 MB` decompression cap).
- **Scored, boundary-aware rule engine:**
  - Splits CamelCase (`MidtermNotes`) and normalizes separators (`IT-301`, `IT_301`, `IT 301`, `IT301`).
  - Enforces word boundaries (`exam` does not match `example`; `lab` does not match `available`, `label`, or `gitlab`; allows plural `s` and trailing digits for alphabetic keywords of length `>= 3`).
  - Precedence hierarchy: **specific user rule** > **`preset-school`** > **`preset-screenshots`** > **extension-only rule**.
  - Scores distinct keyword matches (capped at `3` occurrences per keyword so repeated footer noise cannot steal a file).
  - Routes exact top-score ties safely to `Not sure/` with `reason` like `"matched multiple rules equally ('Biology', 'Chemistry')"` and populates `suggested_folders` with only validated folder names (never raw OCR words).

### Safe Moving, Undo, Folder Management & Reverse-All
- **Path-safe atomic mover:** Canonicalizes paths, blocks escapes outside configured roots and protected Windows folders (`C:\Windows`, `Program Files`, `AppData`), uses collision-safe naming (`quiz (1).pdf`), retries transient Windows file locks, and falls back to copy -> byte-length verify -> remove source across volumes.
- **1-click Undo & `Ctrl+Z`:** Restores moved files without silently overwriting anything occupying the original path.
- **Folder inspect, restore & delete:** Create subject folders inside `I-Ligpit Library`, inspect file/subfolder counts before deletion, send folders to the Windows Recycle Bin, or move a folder's files back to `Downloads` (auto-pausing sorting so they stay there).
- **Reverse all moves:** Safety action in Settings that moves every file in `I-Ligpit Library` back to `Downloads` with collision numbering and automatic pause.
- **Disk reconciliation:** Lightweight listing reconciles untracked files placed directly inside `Not sure/` and `_Duplicates/` into Activity/Review/Duplicates without hashing or running OCR on startup.

### SHA-256 Duplicate Detection
- **Bounded hashing:** Streams SHA-256 in `64 KB` chunks with a `100 MB` size cap (`sha256_file_bounded`) so multi-GB videos never stall scans. Files over `100 MB` still sort normally.
- **Stale-index recovery:** Checks whether the indexed original still exists before flagging a new file as a duplicate.
- **Manual duplicate actions:** Side-by-side `Keep` vs `Copy` view with `Show`, `Move` to a subject folder, `Undo`, and 2-step confirmed `Recycle copy` (Windows Recycle Bin only, strictly canonicalized inside `_Duplicates/`).

### Smart Needs Review Grouping & Fast Folder Creation
- **Course-code-aware grouping:** Groups `Not sure/` files by smart filename keyword, preserving hyphenated and spaced course codes (`IT-301`, `CS 204` -> `it-301`, `cs-204`).
- **Ranked folder suggestions (up to 3 per group):** Combines privacy-safe Rust `suggested_folders` (tied rules or existing folders matched in content), normalized matches against existing folders/rules, formatted new folder names (`IT-301`, `Biology`), and filename/extension topic fallbacks (`Receipts`, `Certificates`, `Resumes`, `Slides`, `Spreadsheets`).
- **1-click move vs Create-Folder modal:**
  - Existing folder suggestion buttons move the group (or checked subset) immediately in one click (reversible via Undo).
  - New folder suggestion buttons (or typing a new name anywhere) open a pre-filled **Create folder & move files** modal with editable name, preview of up to 3 target filenames, optional `Also save rule for "<keyword>"` checkbox, and inline validation errors.
- **No `New folder...` dropdown hunting:** Single `<input list="subject-folders-list">` + `Move` (`Enter` submits) across Needs review groups, Activity bulk-move bar, and Duplicates move drawer.
- **Activity explainability:** Hovering any status destination in Activity shows `entry.reason` (matched rule or why it landed in `Not sure/`).

### Rules, Sandbox & Settings
- **Deletable starter presets:** Ships with `School` and `Screenshots` only; both can be edited, toggled off, or deleted.
- **Rule sandbox:** Live in-memory filename tester in **Subject rules** showing which rule/folder would match.
- **Keyword learning loop:** Optional checkbox saves a group's keyword as a rule (or creates a new rule for that folder) when moving files out of `Not sure/`, followed by a one-click prompt to re-scan remaining `Not sure/` items.
- **Settings & Windows integration:** Selectable library root (blocks git repos, system folders, and overlaps with watched folders), global shortcut (`Alt+Shift+S`), Start with Windows (`tauri-plugin-autostart`, off by default), Dry-run toggle, Pause/Resume, and one-time legacy data migration from `%APPDATA%\com.snapshelf.app\` to `com.iligpit.app`.

### Iggy 3D Desktop Mascot & Quick Helper Popover
- **Companion window (`mascot`):** Three.js 3D desktop mascot (`SnappyCanvas3D` with SVG fallback) featuring cursor gaze, autonomous taskbar walking/sitting/resting, gravity + bounce drag-and-drop physics, left/right outer-edge side-tab docking, fullscreen auto-hide, reduced-motion support, optional sound effects, and automatic hide while the main window is open.
- **Native drag-and-drop batch sorting:** Dropping up to `10` files onto Iggy runs parallel bounded extraction (`4` workers max) strictly via Rust `WindowEvent::DragDrop` (never exposing arbitrary filesystem access to JS).
- **Quick helper popover (`popover`) & system tray:** `Alt+Shift+S` or clicking Iggy opens a compact popover with Scan now, Pause/Resume, Dry-run, Auto-walk, Needs review jump, and `Ctrl+Z` Undo. Tray menu mirrors Open, Scan now, Show Iggy, Pause, Dry-run, and Quit.

---

## 3. How We Do It (Architecture & Implementation)

```mermaid
flowchart LR
  FS["Watched Folders\n(Downloads / Screenshots)"] --> W["watcher.rs\n(filter partials + stability)"]
  DROP["Iggy DragDrop\n(max 10 files)"] --> M["mover.rs"]
  W --> D["duplicates.rs\n(bounded SHA-256)"]
  W --> G{"classifier.rs\nneeds_content_extraction"}
  G -->|"yes (PDF / image)"| E["extractor.rs\n(lopdf + CPU WinOCR in RAM)"]
  G -->|"no (fast path)"| C["classifier.rs\n(boundary-aware scoring)"]
  E --> C
  D --> M
  C --> M
  M --> H["history.rs\n(atomic JSON, no OCR text)"]
  UI["React 19 UI (src/)\nstrict offline CSP"] <-->|"typed Tauri invoke / events"| L["lib.rs\n(state, tray, async scanner)"]
  L <--> M
```

### Rust Core (`src-tauri/src/`)

| Module | Responsibility |
|---|---|
| `watcher.rs` | `notify` non-recursive folder watching, partial/temp filename filtering, stability/lock polling, candidate file listing. |
| `duplicates.rs` | `64 KB` buffered SHA-256 hashing capped at `100 MB`, stale-entry pruning, atomic `hashes.json` persistence. |
| `extractor.rs` | `lopdf` text extraction (3 pages, `32 KB` cap), ligature/wrap cleanup, Windows WIC image scaling/EXIF/dark-mode inversion, `Windows.Media.Ocr` line joining, and pure-CPU embedded PDF image OCR (`DCTDecode`/`JPXDecode`/`FlateDecode`). |
| `classifier.rs` | Token normalization (CamelCase + separators), word-boundary keyword matching, tiered rule scoring, tie detection, shared `needs_content_extraction` gate, course-code extraction, and existing-folder suggestions. |
| `mover.rs` | Protected-path checks, canonical root enforcement, collision-safe naming, cross-volume copy/verify/remove moves, atomic Undo, `Not sure/` and `_Duplicates/` reassignment, Recycle-Bin-only deletes (`SHFileOperationW`), folder restore/delete, reverse-all, and batch drop preparation. |
| `history.rs` | Atomic `history.json` log storing metadata, SHA-256, `reason`, `suggested_folders`, and Undo status — zero OCR text. |
| `config.rs` | `AppConfig`, starter presets, rule/folder/watched-dir validation, keyword learning, legacy mascot schema migration, atomic temp-file-rename JSON IO with UTF-8 BOM stripping. |
| `mascot.rs` | Pure math for taskbar clamping, side-tab docking, popover anchoring, roam waypoints, drag echo suppression, and air/bounce physics. |
| `error.rs` | Typed `AppError` enum serialized as `{ kind, message }` over Tauri IPC. |
| `lib.rs` | `ManagedState`, system tray, global shortcut, autostart, background scan thread (`THREAD_PRIORITY_BELOW_NORMAL`), disk reconciliation, legacy SnapShelf data migration, and typed IPC command handlers. |

*Note on scanned PDFs:* We replaced `Windows.Data.Pdf` with pure-CPU `lopdf::Document::get_page_images` extraction after discovering that `Windows.Data.Pdf` initialized a hardware D3D11 device whose AMD driver (`atidxx64.dll`) crashed with `0xc0000005` during process teardown.

### Frontend (`src/`)

- **Main window ([`App.tsx`](../src/App.tsx), [`src/views/`](../src/views/), [`App.css`](../src/App.css)):** Operate-mode utility UI with locked sidebar, light/dark tokens, live Scan progress modal, and the **Create folder & move** confirmation modal. Each tab lives in its own module with its local state and handlers: `ActivityView.tsx`, `ReviewView.tsx`, `DuplicatesView.tsx`, `RulesView.tsx` (with delete-folder modal), and `SettingsView.tsx` (with reverse-all modal), sharing pure helpers and pagination in `viewUtils.tsx`.
- **Companion surfaces:** `src/mascot/` (Three.js 3D Iggy + SVG fallback + Web Audio sound cues) and `src/popover/PopoverApp.tsx` (quick helper card).
- **Security boundary:** [`tauri.conf.json`](../src-tauri/tauri.conf.json) enforces `connect-src 'self' ipc: http://ipc.localhost`. Capabilities in `src-tauri/capabilities/` keep `mascot` and `popover` locked down and grant `main` only `dialog:allow-open`.

### Persistence & Privacy Layout

All state lives as atomic JSON (write temp file -> `sync_all` -> rename) inside the OS app data directory (`com.iligpit.app`):

- `config.json` — watched folders, destination root, dry-run/paused flags, subject rules, shortcut, and Iggy preferences.
- `hashes.json` — SHA-256 index mapping file hashes to current library paths.
- `history.json` — move/Undo log with metadata, `reason`, and validated `suggested_folders` (no OCR text).

---

## 4. Tech Stack, Verification & Workflow

- **Stack:** Tauri v2 (`2.x` with tray, dialog, opener, global-shortcut, autostart), Rust (`2024` edition: `notify`, `sha2`, `lopdf`, `serde`, `windows` `0.62.2`), React 19, TypeScript 6, Vite 8, Three.js.
- **Local checks (run before every commit):**
  ```bash
  pnpm build
  cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
  cargo test --manifest-path src-tauri/Cargo.toml
  node scripts/check-docs.mjs --mode=project
  ```
- **Automated Git workflow ([`git-workflow.md`](git-workflow.md)):**
  - Cut `<type>/<slug>` from `origin/staging` -> run local checks -> commit -> always push branch -> auto-open PR to `staging` -> verify GitHub Actions CI (`docs-and-frontend` + `rust-windows`, dispatching `ci.yml` if needed) -> auto-squash-merge to `staging` and sync local `staging`.
  - Promoting `staging` -> `main` is always a hard stop requiring explicit human approval and a merge commit (`--merge`).

---

## 5. Current Limits & Open Items

- **Windows 10/11 only:** Native OCR and Recycle Bin deletion rely on WinRT/Win32 APIs.
- **100 MB duplicate hash cap:** Files larger than `100 MB` skip SHA-256 duplicate detection (still sorted normally).
- **Vector-only / rare-filter PDFs:** Scanned PDFs with embedded images outside `DCTDecode`, `JPXDecode`, or `FlateDecode` (or vector-only pages with no selectable text and no raster image) fall back safely to `Not sure/`.
- **Pending live soak & release tasks:** Public installer code-signing certificate (`TBD` in [`foundation.md`](foundation.md)), dependency audit (`pnpm audit` / `cargo audit`), and ongoing live Windows GUI click-through checks across new suggestion/modal flows and tray/mascot edge cases.

For deeper references, see [`foundation.md`](foundation.md), [`prd.md`](prd.md), [`architecture.md`](architecture.md), [`security.md`](security.md), [`dsd.md`](dsd.md), [`runbook.md`](runbook.md), and [`adr/README.md`](adr/README.md).
