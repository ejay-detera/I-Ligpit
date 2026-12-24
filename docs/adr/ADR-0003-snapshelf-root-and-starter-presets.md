---
id: ADR-0003
status: accepted
date: 2026-12-24
deciders: ejay-detera
scope: [src-tauri/src/config.rs, src-tauri/src/mover.rs, docs/foundation.md, docs/prd.md]
supersedes: null
---

# ADR-0003: Separate `SnapShelf/` Root, Review Notifications, and Deletable Starter Presets

## Context & Problem Statement

Phase 1 needed two defaults resolved from `foundation.md` §4: where `Not sure/` and `_Duplicates/` live, and whether first launch includes starter subject rules. Putting quarantine folders inside `Downloads/` mixes managed items back into the messy folder, while rigid hidden rules frustrate users who want full control.

## Decision

1. **Separate `SnapShelf/` destination root:** Default to `Documents/SnapShelf/` containing user subject folders plus `Not sure/` and `_Duplicates/`.
2. **Notify on `Not sure/` + in-app folder creation:** When low-confidence items move to `Not sure/`, emit a `snapshelf://needs-review` event (no OCR text included) and let users create new subject folders directly inside `SnapShelf/` and reassign uncertain items into them.
3. **Starter presets = `School` and `Screenshots` only (deletable):** Seed these two transparent filename-keyword rules on first run so users immediately see value, while allowing full edit and deletion (including deleting both presets).

## Options Considered & Rejected

- **`Not sure/` and `_Duplicates/` inside `Downloads/` (rejected):** Keeps `Downloads/` cluttered and blurs what SnapShelf manages versus untouched downloads.
- **Empty rules on first launch (rejected):** Forces manual setup before users see any sorting value.
- **Locked/non-deletable presets or `Receipts` preset by default (rejected):** User explicitly chose `School` and `Screenshots` only and full deletability.

## Consequences & Verification

- **Positive:** Clean separation between raw `Downloads/` and organized `SnapShelf/`, fast onboarding, and zero surprise files disappearing into guessed folders.
- **Accepted trade-off:** Users check `SnapShelf/Not sure/` (guided by in-app notification) instead of looking only in `Downloads/`.
- **Mechanical check (Trust Pyramid):** Unit tests in `src-tauri/src/config.rs` and `src-tauri/src/mover.rs` (`starter_presets_include_only_school_and_screenshots_and_are_deletable`, `routes_unsure_to_snapshelf_not_sure_and_allows_reassign_to_new_folder`).
- **Revisit trigger:** If dogfooding shows users prefer reviewing `Not sure/` inside `Downloads/` or want additional starter templates.
