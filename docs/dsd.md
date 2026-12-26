# Design System & Anti-Slop Craft: I-Ligpit

**Token authority:** `src/App.css` · **Appearance:** Light & Dark (system-aware, tokens in `src/App.css`) · **Platform:** Windows Desktop (WebView2)

> Point to `src/App.css` instead of duplicating hex tables here—CSS custom properties always win.

## 1. Surface Brief

| Surface | Mode | Audience & primary task | One primary action | Success condition |
|---|---|---|---|---|
| Main Window (Activity / Rules / Review) | `Operate` | Student glancing at sorted files, reviewing `Not sure/` & `_Duplicates/`, editing subject rules | `Undo` (on Activity rows) / `Add rule` (on Rules) | Zero panic; instant confidence what moved and why |
| System Tray Menu | `Operate` | Student mid-class needing fast toggle | `Pause / Resume` or `Open I-Ligpit` | One click, zero focus disruption |
| Iggy Mascot & Quick Helper Popover | `Operate` (companion) | Student working across apps wanting glanceable status, quick Undo, or drag-and-drop sorting | `Open full app` (popover) / drop file onto Iggy | Instant helper access; hides cleanly on blur or fullscreen |

## 2. Hard Floor — Anti-Slop Bans (Don't → Do)

Every UI screen and component must clear this floor. Intentional exceptions must be justified in the PR or an ADR.

**Hierarchy, Content & Layout**
- Don't use abstract blobs, decorative mockups, or fake hero-metric cards → **Do** show real activity rows, real subject rules, and honest empty states.
- Don't wrap everything in uniform equal-size card grids or nested bordered/shadowed cards → **Do** give the main Activity/Review list dominant visual scale and group with whitespace and subtle dividers.
- Don't write vague AI-hype headlines → **Do** write concrete, calm copy ("3 files sorted today", "Dry-run is on — no files moved").
- Don't scatter competing CTAs → **Do** keep one unmistakable primary action per view.
- Don't fabricate sample counts or fake stats disguised as real → **Do** show truthful empty states on first run.

**Copy, Badges & Embellishments (Strict Bans)**
- Don't add decorative pill-shaped status tags, eyebrow/kicker badges above headings, or hype chips → **Do** let plain hierarchy and crisp icon+label status speak.
- Don't add redundant labels repeating what the heading already says → **Do** delete redundant kickers and eyebrows.
- Don't italicize random mid-headline words for faux editorial flair → **Do** keep headline weight/style deliberate and clean.
- Don't add `FIG//` annotation stamps, blueprint grids, section numbers (`01 / 02`), gradients (gradient text, fills, or borders), glassmorphism/backdrop-blur crutches, ambient neon/purple glows, or decorative sparkles → **Do** use flat intentional surfaces, crisp borders/spacing, and solid theme tokens. *Scoped exception (user-approved redesign):* the Activity banner may use the blue gradient; the right status column and the Iggy popover may use the gradient with a frosted glass panel. Glass must have a solid fallback under reduced transparency and keep body text at 4.5:1 or higher. No other surface uses gradients or glass.

**Color, Geometry, Typography & Icons**
- Don't hardcode arbitrary hex colors or use flat gray wash / rainbow palettes → **Do** use `src/App.css` tokens with one restrained accent for focus/action.
- Don't use low-contrast gray text or color as the only status signal → **Do** meet WCAG minimums (body/placeholder ≥ 4.5:1, large text ≥ 3:1) and pair every status (`Sorted`, `Not sure`, `Duplicate`, `Dry-run`, `Undone`) with label plus icon/shape.
- Don't mismatch nested corner radii → **Do** keep radii concentric (`inner = outer - padding`).
- Don't rely blindly on mathematical centering for asymmetric glyphs → **Do** align optically.
- Don't use monospace as an aesthetic costume for headings, labels, or body text → **Do** reserve monospace strictly for file paths, hashes, and rule patterns.
- Don't leave awkward single-word headline orphans or jittery digits → **Do** use `text-wrap: balance` on headings and `tabular-nums` on counts, sizes, and timestamps.
- Don't mix icon styles or use emoji as icons → **Do** use one coherent SVG icon set with uniform stroke and weight.

**States, Motion & Touch**
- Don't ship happy-path-only screenshots → **Do** handle loading, empty, error, permission-denied, missing-folder, and undo-conflict states visibly.
- Don't add decorative looping animations → **Do** animate state transitions and undo feedback subtly (respect `prefers-reduced-motion`). *Scoped exception (`ADR-0004`):* the `mascot` companion window uses calm idle breathing and brief reaction animations gated by `prefers-reduced-motion`, fullscreen auto-tuck, `0 FPS` sleep when hidden/paused, and a 1-click Hide/Disable toggle.
- Don't ship cramped controls or keyboard traps → **Do** support keyboard navigation, visible focus rings, and generous hit targets.

## 3. Creative Freedom Above the Floor

Once the floor above is met, craft a calm, sharp, utility-grade Windows desktop tool tailored to stressed students—clear visual distinction between *Dry-run preview*, *Sorted*, *Not sure*, and *Duplicate* states, crisp keyboard shortcuts, and effortless 1-click Undo.

## 4. Runtime Visual Verification

Before marking UI work complete (Phase 3), inspect live in `pnpm tauri dev` (desktop + compact window sizes): zero console/hydration errors, every button wired, error/empty/dry-run states exercised, and WCAG contrast checked.
