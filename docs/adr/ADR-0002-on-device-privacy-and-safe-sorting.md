---
id: ADR-0002
status: accepted
date: 2026-12-23
deciders: ejay-detera
scope: [src-tauri/, docs/security.md, docs/prd.md]
supersedes: null
---

# ADR-0002: Enforce 100% On-Device Privacy and Non-Destructive File Sorting

## Context & Problem Statement

Screenshots routinely contain passwords, exam keys, bank/receipt info, and private chats. Moving a single file incorrectly or deleting a false-positive duplicate permanently destroys user trust and triggers immediate uninstalls.

## Decision

1. **100% on-device processing:** No cloud OCR, no LLM APIs, no telemetry, no accounts, and no outbound HTTP client crates in `src-tauri/Cargo.toml`. Lock webview CSP in `src-tauri/tauri.conf.json` to block remote `connect-src`.
2. **In-memory OCR text only:** Extracted screenshot OCR text and PDF body text are inspected in memory during rule matching and dropped immediately — never persisted to logs, history JSON, or disk.
3. **Never auto-delete files:** SHA-256 duplicates are flagged and/or moved to `_Duplicates/` for human review. Low-confidence or unreadable files route to `Not sure/` rather than guessed folders.
4. **Dry-run default + 1-click Undo:** First launch starts in dry-run preview mode; every real move writes an atomic JSON history entry (source, destination, timestamp, hash) enabling 1-click Undo without overwriting existing files.
5. **Plain JSON state for MVP:** Store rules, hash index, and undo log as atomic JSON files in the app data directory (no embedded SQLite dependency until scale requires it).

## Options Considered & Rejected

- **Cloud OCR / LLM API (rejected):** Violates privacy selling point and adds recurring cost/API-key friction for students.
- **Auto-delete duplicate files (rejected):** Unacceptable data-loss risk; one bug or user edge case destroys irreplaceable files.
- **Best-guess move when uncertain (rejected):** Hides files in wrong subject folders right before deadlines; `Not sure/` keeps trust intact.
- **SQLite / ORM for MVP (rejected):** Unnecessary complexity and schema migration overhead for local rules and hundreds/thousands of history rows.

## Consequences & Verification

- **Positive:** Verifiable privacy guarantee (marketable differentiator), zero cloud hosting cost, zero data-loss paths by construction.
- **Accepted trade-off:** Lower sorting recall on messy/handwritten screenshots compared to cloud vision models; some files intentionally land in `Not sure/`.
- **Mechanical check (Trust Pyramid):** CSP check in `src-tauri/tauri.conf.json`, zero network crate rule in `AGENTS.md`/review, unit tests for `Not sure/`, collision naming, no-delete duplicates, undo overwrite refusal, and no OCR text persisted.
- **Revisit trigger:** If history size degrades JSON load/write latency (>100 ms) or users explicitly request an opt-in offline local model later.
