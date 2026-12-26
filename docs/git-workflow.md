# Git Workflow & CI/CD: I-Ligpit

**Updated:** 2026-12-25 · **Integration branch:** `staging` · **Release branch:** `main` · **Source of truth:** [`foundation.md`](foundation.md)

```mermaid
flowchart LR
  S0["origin/staging"] -->|"1. Fresh branch per feature"| FB["feat/slug or fix/slug"]
  FB -->|"2. Checks + commit + push"| PR1["Auto PR -> staging"]
  PR1 -->|"3. CI green -> auto squash merge"| S1["staging"]
  S1 -->|"4. HARD STOP: Ask human first"| G{"Explicit approval?"}
  G -->|"No / wait"| S1
  G -->|"Yes"| PR2["PR staging -> main (merge commit)"]
  PR2 -->|"5. CI green + human merge"| M["main (release)"]
```

## 1. Branch Topology

| Branch | Purpose | Merge rule |
|---|---|---|
| `feat/*`, `fix/*`, `chore/*`, `docs/*` | Short-lived work branch cut from `origin/staging` | Always pushed; auto PR + CI green + auto squash-merge into `staging`; delete branch on merge |
| `staging` | Integration branch | PR + CI required; no direct commits after initial bootstrap |
| `main` | Protected release branch | PR + CI + **explicit human approval**; merge commit (never squash) |

## 2. Automated Feature Workflow (Branch -> Push -> PR -> Merge to `staging`)

Every completed change on a feature/fix/chore/docs branch runs this sequence end to end without leaving unpushed local branches:

1. Sync and cut a fresh branch from `origin/staging`:
   - `git fetch origin staging`
   - `git checkout -b <type>/<slug> origin/staging`
2. Run local checks before committing:
   - `pnpm build`
   - `cargo check --manifest-path src-tauri/Cargo.toml`
   - `cargo test --manifest-path src-tauri/Cargo.toml`
   - `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
   - `node scripts/check-docs.mjs --mode=project`
3. Verify no `.env*`, keys, real user files, or OCR test dumps containing private data are staged (`git diff --cached --name-only`).
4. Commit and **always push the branch** to `origin`:
   - `git push -u origin <type>/<slug>`
5. Automatically open a PR targeting `staging`:
   - `gh pr create --base staging --head <type>/<slug> --title "<title>" --body "<body>"`
6. Wait for GitHub Actions CI to pass:
   - Check `gh pr checks <pr> --watch --fail-fast`.
   - If GitHub does not attach a `pull_request` run on `staging`, dispatch it explicitly with `gh workflow run ci.yml --ref <type>/<slug>` and watch with `gh run watch <run-id> --exit-status`.
7. Once CI is green, automatically squash-merge into `staging` and delete the branch:
   - `gh pr merge <pr> --squash --delete-branch`
   - `git checkout staging && git pull --ff-only origin staging`
   - Never merge if CI fails or conflicts exist; stop and fix on the branch first.

## 3. Promotion: `staging` -> `main` (ALWAYS ASK FIRST)

Never open a PR to `main`, push to `main`, or merge `staging` -> `main` without explicit user approval in the current session. Show `git log --oneline origin/main..origin/staging`, `git diff --stat origin/main..origin/staging`, and CI status first. Merge with `--merge` (never `--squash`) after final approval.

## 4. Connect Remote (When Ready)

1. Create a GitHub repo and add `origin`.
2. Push both `main` and `staging` (`git push -u origin main staging`).
3. Confirm `.github/workflows/ci.yml` passes on GitHub Actions; protect `main` if public or on GitHub Pro.
