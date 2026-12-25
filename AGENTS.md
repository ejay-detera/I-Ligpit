# I-Ligpit — Agent Map

On-device Windows desktop app that watches Downloads and Screenshots, classifies files locally (filename rules, PDF text, Windows native OCR), moves them into subject folders, flags duplicates without deleting, and supports 1-click Undo. Stack: Tauri v2 (Rust) + React 19 + TypeScript + Vite. Default integration branch: `staging`.

Optional active skills: none required (all rules below apply directly).

## Directory Map

| Path | Purpose |
|---|---|
| `src/` | React + TypeScript UI (`src/App.tsx` shell, `src/views/` view modules; calls typed Tauri commands only) |
| `src/App.css` | Design tokens and styling authority |
| `src-tauri/src/` | Rust backend: watcher, classifier, OCR, safe mover, undo log |
| `src-tauri/tauri.conf.json` | Tauri window, bundle, and strict offline CSP authority |
| `src-tauri/capabilities/` | Least-privilege Tauri v2 IPC capability allowlists |
| `docs/foundation.md` | Purpose, lifecycle stage, non-goals, open questions |
| `docs/prd.md` | Features, user stories, error states, runtime verification map |
| `docs/adr/README.md` | Path-scoped architecture and product decision records |
| `docs/architecture.md` | Trust boundaries, layer rules, code pointers |
| `docs/runbook.md` | Setup, commands, deploy/rollback, known issues |
| `docs/security.md` | On-device privacy guarantees, path safety, review status |
| `docs/git-workflow.md` | Branching, PR-to-`staging` automation, `staging` → `main` gate |
| `docs/dsd.md` | UI surface brief and anti-slop craft floor |

## Commands

```bash
pnpm install                                  # Install frontend deps
pnpm tauri dev                                # Launch Tauri desktop app in dev mode
pnpm build                                    # TypeScript check (tsc) + Vite production build
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings
node scripts/check-docs.mjs --mode=project
```

## Repo-Specific Gotchas

- **Zero network / 100% on-device:** Never add HTTP client crates (`reqwest`, `ureq`, etc.), telemetry, cloud OCR SDKs, or remote URLs in `connect-src`. Screenshot OCR text stays in memory only — never write extracted text to logs or disk.
- **Rust path on Windows:** If a shell was opened before Rust was installed, prepend `$env:USERPROFILE\.cargo\bin` to `PATH`.
- **Tauri v2 capability boundary:** Add only the exact plugin permissions required in `src-tauri/capabilities/default.json`. Never grant broad shell/fs access to the webview.
- **Never delete user files automatically:** Duplicates move to `_Duplicates/` or stay flagged for review. Low-confidence files move to `Not sure/`.

## Context Router (load only what the task touches)

| Task | Load |
|---|---|
| Feature / behavior change | `docs/prd.md`, matching `docs/adr/` entries |
| Rust backend / watcher / OCR / IPC | `docs/architecture.md`, `docs/adr/ADR-0001-*.md`, `docs/adr/ADR-0002-*.md` |
| Privacy / filesystem / CSP / permissions | `docs/security.md`, `docs/adr/ADR-0002-*.md` |
| Setup / build / incident | `docs/runbook.md` |
| Git / PR / release | `docs/git-workflow.md` |
| UI / styling | `docs/dsd.md` + `src/App.css` |

## Core Invariants (Don't → Do)

1. **No routine comments or unsolicited Markdown.** Don't write inline comments explaining what code does or create unrequested `.md` files → use clear names, types, and tests; put durable *why* only in `docs/adr/`.
2. **Error handling on every new feature.** Don't swallow errors (`unwrap()`, empty `catch {}`, silent empty success) → return typed Rust errors (`Result<T, AppError>`) to the UI, show visible loading/error/retry states, and write ≥ 1 negative/failure test per feature.
3. **Creative freedom above the hard floor.** Don't settle for generic boilerplate → keep bugfixes surgical, but on new features and UI, freely propose cleaner UX and smarter classification inside non-goals, accepted ADRs, privacy, trust, and anti-slop floors.
4. **Trust Pyramid (enforce mechanically first).** Don't pile prose into `AGENTS.md` for recurring mistakes → fix via types/boundaries → `clippy`/lint/CSP → automated/runtime test → prose (last).
5. **Code economy.** Don't add speculative wrappers, native DB deps, or duplicate helpers → reuse Rust/Node stdlib first; ship the smallest complete diff.
6. **Evidence over guesses.** Don't guess pinned crate/npm APIs, invent `TBD` facts, or report unrun checks as passing → inspect `Cargo.lock`/`pnpm-lock.yaml`/types, stop on blocking `TBD`s, and report exact exit statuses.
7. **Immutable ADR history.** Don't edit accepted ADRs or re-propose rejected options without new evidence → add a new ADR with `supersedes: ADR-NNNN`.
8. **Trust, privacy & release safety.** Don't auto-delete user files, log OCR text, add outbound network calls, or promote `staging` → `main` unapproved → route uncertain files to `Not sure/`, keep Undo atomic, and ask before `staging` → `main`.

## Git & Action Authority

| Action | Policy |
|---|---|
| Read-only inspection, single-file requested edit, non-destructive checks | Run directly |
| Multi-file feature work | Cut `<type>/<slug>` from `origin/staging` (never commit directly to `staging` or `main`). Run local checks + secret guard, commit, push, open PR to `staging`. |
| Merge PR into `staging` | Auto-squash-merge **only when CI exists and passes**. Pause for human review if PR touches CSP, capabilities, file deletion/move safety, or secrets. |
| Promote `staging` → `main`, direct push to `main`/`staging`, force push, history rewrite, irreversible changes | **HARD STOP — ask the user first** with commit log, diff stat, and CI status. |

## Completion Report

Report concisely: **Changed** (files), **Verified** (exact commands + exit status, or `Not run` / `Blocked`), **Risks / untested** (1–2 lines).
