# Git Workflow & CI/CD: SnapShelf

**Updated:** 2026-12-23 · **Integration branch:** `staging` · **Release branch:** `main` · **Source of truth:** [`foundation.md`](foundation.md)

```mermaid
flowchart LR
  S0["origin/staging"] -->|"1. Fresh branch per feature"| FB["feat/slug or fix/slug"]
  FB -->|"2. Checks + commit + push"| PR1["PR -> staging"]
  PR1 -->|"3. CI green + squash merge"| S1["staging"]
  S1 -->|"4. HARD STOP: Ask human first"| G{"Explicit approval?"}
  G -->|"No / wait"| S1
  G -->|"Yes"| PR2["PR staging -> main (merge commit)"]
  PR2 -->|"5. CI green + human merge"| M["main (release)"]
```

## 1. Branch Topology

| Branch | Purpose | Merge rule |
|---|---|---|
| `feat/*`, `fix/*`, `chore/*`, `docs/*` | Short-lived work branch cut from `staging` | Squash-merge into `staging` via PR; delete branch on merge |
| `staging` | Integration branch | PR + CI required; no direct commits after initial bootstrap |
| `main` | Protected release branch | PR + CI + **explicit human approval**; merge commit (never squash) |

## 2. Feature Workflow (One Branch Per Feature → PR to `staging`)

1. Cut branch from `origin/staging` (or local `staging` before a remote is linked): `git checkout -b feat/<slug> staging`.
2. Run local checks before committing:
   - `pnpm build`
   - `cargo check --manifest-path src-tauri/Cargo.toml`
   - `cargo test --manifest-path src-tauri/Cargo.toml`
   - `cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings`
   - `node scripts/check-docs.mjs --mode=project`
3. Verify no `.env*`, keys, real user files, or OCR test dumps containing private data are staged (`git diff --cached --name-only`).
4. Push and open PR targeting `staging` (`gh pr create --base staging --head feat/<slug>`).
5. Auto-squash-merge (`gh pr merge --squash --delete-branch`) **only when** CI passes and the PR does not touch CSP, `capabilities/`, mover/deletion safety, or new network-capable crates.

## 3. Promotion: `staging` → `main` (ALWAYS ASK FIRST)

Never open a PR to `main`, push to `main`, or merge `staging` → `main` without explicit user approval in the current session. Show `git log --oneline origin/main..origin/staging`, `git diff --stat origin/main..origin/staging`, and CI status first. Merge with `--merge` (never `--squash`) after final approval.

## 4. Connect Remote (When Ready)

1. Create a GitHub repo and add `origin`.
2. Push both `main` and `staging` (`git push -u origin main staging`).
3. Confirm `.github/workflows/ci.yml` passes on GitHub Actions; protect `main` if public or on GitHub Pro.
