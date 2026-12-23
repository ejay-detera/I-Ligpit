---
id: ADR-0000
status: proposed # proposed | accepted | rejected | deprecated | superseded
date: 2026-01-01
deciders: [OWNER_NAME]
scope: [src/, docs/] # directory paths or subsystem tags this decision governs
supersedes: null
---

# ADR-0000: [Short decision title]

## Context & Problem Statement

[2–4 sentences: what forces this decision, key constraints, and what is unknown. Mark unknowns as `TBD`.]

## Decision

[Chosen option and concise rationale. State the concrete boundary or invariant this establishes.]

## Options Considered & Rejected

- **[Option A — chosen]:** [Key pro / trade-off accepted].
- **[Option B — rejected]:** [Why rejected — prevents agents from re-proposing it].
- **[Option C — do nothing]:** [Why rejected or deferred].

## Consequences & Verification

- **Positive:** [Expected benefit]
- **Accepted trade-off:** [Cost or limit we accept]
- **Mechanical check (Trust Pyramid):** [Lint rule / type boundary / CI check / test that enforces this, or `none — judgment call`]
- **Revisit trigger:** [Metric or event that justifies superseding this ADR]
