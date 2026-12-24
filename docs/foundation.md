# Foundation: I-Ligpit

**Lifecycle:** `Build` (Phase 0 scaffold) · **Owner:** ejay-detera · **Updated:** 2026-12-23

> Brief product identity and boundaries only. Durable decisions live in [`adr/README.md`](adr/README.md); features and runtime verification live in [`prd.md`](prd.md). Leave undecided facts as `TBD`.

## 1. Purpose

I-Ligpit is a lightweight Windows background desktop app (with companion mascot **Iggy**) that watches a student's Downloads and Screenshots folders. Whenever a file finishes saving or a screenshot appears, I-Ligpit reads the filename, PDF text, or on-device screenshot text (OCR) and moves it into the right subject folder (e.g., `IT-301`, `Math`, `Receipts`) while flagging duplicates—all 100% on the device with a `Not sure/` safety net and 1-click Undo.

- **Primary users:** College students and young professionals who live out of their laptops and hate manual file management.
- **System context:** Local-first Windows desktop utility (no backend, no accounts).
- **Core surfaces:** System tray background watcher + compact desktop management window.

## 2. Explicit Non-Goals (v1)

- **Cloud OCR, remote LLM APIs, or telemetry** — screenshots can contain passwords and private chats; all processing stays on-device.
- **Automatic deletion of duplicates** — never destroy a user file; flag or move duplicates to `_Duplicates/` for manual review.
- **Reckless guessing** — low-confidence or unreadable files go to `Not sure/`, never into a guessed subject folder.
- **macOS / Linux builds in v1** — target Windows 10/11 first using WebView2 and native Windows OCR.
- **User accounts, cloud sync, or mobile companion app** — unnecessary for core local sorting value.

## 3. Active Optional Packs

| Pack | Active? | Location when active |
|---|:---:|---|
| UI Design System & Anti-Slop | Y | [`dsd.md`](dsd.md) |
| Business Brief (merged BRD + BPD) | N | — |
| Per-feature Spec template | N | — |
| Payments and Ledger module | N | — |
| Mobile Client module | N | — |
| AI Component module | N | — (no cloud/LLM runtime in v1; native OS OCR only) |

## 4. Open Blocking Questions

Resolve each question by writing an accepted ADR in [`adr/`](adr/README.md).

| ID | Question | Why it blocks | Status |
|---|---|---|---|
| Q1 | Where should `Not sure/` and `_Duplicates/` live by default? | Resolved: separate `Documents/SnapShelf/` root + notify on `Not sure/` + in-app folder creation | Resolved ([`ADR-0003`](adr/ADR-0003-snapshelf-root-and-starter-presets.md)) |
| Q2 | Default starter subject rules? | Resolved: `School` and `Screenshots` only (editable and deletable) | Resolved ([`ADR-0003`](adr/ADR-0003-snapshelf-root-and-starter-presets.md)) |
| Q3 | License & code-signing certificate for public Windows installer distribution? | Required before public SmartScreen-clean releases (Phase 4) | Open (`TBD`) |
