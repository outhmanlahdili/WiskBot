# WiskBot Design System — Made of Jelly

WiskBot uses the **Made of Jelly** design system: recessed neutral canvas framing floating elevated shells, crisp DM Sans UI typography paired with `ui-monospace` tabular metadata, a single `#ff466a` action accent, concentric curvature, inset hairlines, and elastic spring physics.

## 1. Architecture: Floating Recessed-to-Elevated Shells

- Outer workspace stage (`--bg-stage` / `--faint`) wraps the floating rounded `--paper` shells (`IconRail`, `Sidebar`, `CenterWorkspace`, `RightInspector`) with `padding: var(--gap)` and `gap: var(--gap)` — zero edge-to-edge `1px` wireframe column dividers.
- Nested cards (`jxFace` / `jxRow`) drop back onto `--faint` with `--hairline-inset` inside floating `--paper` shells, creating calm tonal depth in both Light and Dark themes.
- Verbatim boundaries remain untouched: `src/components/liquid-glass/*`, `src/components/ui/*-clean.tsx`, and `src/components/ui/chatcn/*` are themed solely through CSS custom properties in [src/styles/shadcn.css](./src/styles/shadcn.css).

## 2. Color & Surface Tokens

Source of truth: [src/styles/tokens.css](./src/styles/tokens.css).

| Token | Light (`:root`) | Dark (`:root[data-theme="dark"]`) | Usage |
| --- | --- | --- | --- |
| `--paper` | `#ffffff` | `#121214` | Floating pane shells, dialogs, popovers, active pills |
| `--faint` | `#f2f2f5` | `#1c1c20` | Recessed outer stage, assistant bubbles, nested `jxFace` cards |
| `--hover` | `#ebebef` | `#252529` | Hover fills and interactive row shifts |
| `--line` | `#e7e7ec` | `#2d2d32` | Subtle sibling separators inside grouped cards |
| `--ink` | `#1c1c21` | `#fafafa` | Primary text and icons |
| `--sub` | `#6c6c75` | `#abaab2` | Secondary/muted labels (`4.65:1` AA on Light `--faint`) |
| `--control-gray` | `color-mix(in srgb, var(--ink) 5%, var(--paper))` | `color-mix(in srgb, var(--ink) 6%, var(--paper))` | Pill tab tracks, soft inputs, secondary pills |
| `--action` | `#ff466a` | `#ff466a` | Primary CTAs, active switches, badges, focus rings |
| `--action-hover` | `#ff2e58` | `#ff2e58` | Primary hover state |
| `--action-soft` | `rgba(255, 70, 106, 0.14)` | `rgba(255, 70, 106, 0.14)` | Soft accent tint |
| `--action-ink` | `#ffffff` | `#ffffff` | Foreground on `--action` (3.31:1 large/UI accent) |
| `--jelly-fill` / `--jelly-ink` / `--jelly-hover` | `var(--paper)` / `var(--ink)` / `var(--paper)` | Same (dynamic) | Scoped surface tokens for Jelly components |
| `--overlay-backdrop` | `rgba(14, 16, 24, 0.52)` | `rgba(14, 16, 24, 0.52)` | Modal and drawer scrim |

Legacy brand aliases (`--brand-forest`, `--brand-emerald`, `--tactile-primary-*`) are mapped onto `--action` so no old green accent leaks into primary buttons, active switches, or focus rings. Semantic status tokens (`--success-*`, `--warning-*`, `--danger-*`, `--info-*`) remain distinct for status feedback.

## 3. Spatial Rhythm & Concentric Radii

- **Spacing:** `--gap: 12px`, `--edge: clamp(16px, 1.55vw, 34px)`.
- **Concentric Radius Scale:**

| Token | Value | Use |
| --- | --- | --- |
| `--radius-sm` | `10px` | Compact chips, icon badges |
| `--radius-md` | `16px` | Inputs, secondary cards, inner shells |
| `--radius-lg` | `20px` | Popovers, routine disclosures, grouped cards |
| `--radius-panel` | `20px` | Panel alias |
| `--radius-stage` | `28px` | Modals, dialogs, floating center stage |
| `--radius-pill` | `999px` | Pills, search bars, tab tracks, buttons, badges |

## 4. Typography

- **UI & Display:** `var(--font-sans)` / `var(--font-display)` = `"DM Sans Variable", "DM Sans", system-ui, sans-serif` (bundled via `@fontsource-variable/dm-sans` in [src/main.tsx](./src/main.tsx), CSP-safe under `font-src 'self' data:`).
- **Technical / Tabular Metadata:** `var(--font-mono)` = `ui-monospace, SFMono-Regular, Menlo, monospace` for commands, paths, cron expressions, exit codes, version strings, keyboard shortcuts, counts, and timers.
- **Weight Floor:** UI labels, controls, and body copy start at weight `500` (no weak `400` UI text); headings and emphasis use `540–650`.
- **Tracking Tokens:** `--tracking-tight: -0.02em`, `--tracking-heading: -0.03em`, `--tracking-display: -0.043em`.

## 5. Elevation & Hairlines

| Token | Light | Dark |
| --- | --- | --- |
| `--shadow-shell` | `0 1px 2px rgba(22, 22, 42, 0.03), 0 4px 14px rgba(22, 22, 42, 0.04), inset 0 0 0 1px rgba(22, 22, 42, 0.05)` | `0 6px 24px rgba(0, 0, 0, 0.42), 0 1px 2px rgba(0, 0, 0, 0.35), inset 0 0 0 1px rgba(255, 255, 255, 0.065)` |
| `--hairline-inset` | `inset 0 0 0 1px rgba(28, 28, 33, 0.06)` | `inset 0 0 0 1px rgba(255, 255, 255, 0.08), inset 0 1px 0 rgba(255, 255, 255, 0.05)` |
| `--shadow-stage-item` | `0 1px 2px rgba(20, 20, 24, 0.04), 0 4px 12px -4px rgba(20, 20, 24, 0.06)` | `0 1px 2px rgba(0, 0, 0, 0.32), 0 6px 16px -4px rgba(0, 0, 0, 0.38)` |
| `--shadow-card` | `0 1px 2px rgba(20, 20, 24, 0.04), 0 8px 20px -8px rgba(20, 20, 24, 0.08)` | `0 2px 4px rgba(0, 0, 0, 0.36), 0 10px 24px -8px rgba(0, 0, 0, 0.48)` |
| `--shadow-popover` | `0 4px 12px -2px rgba(20, 20, 24, 0.08), 0 16px 36px -8px rgba(20, 20, 24, 0.14)` | `0 6px 16px -2px rgba(0, 0, 0, 0.48), 0 20px 44px -8px rgba(0, 0, 0, 0.62)` |
| `--shadow-modal` | `0 8px 24px -4px rgba(14, 16, 24, 0.10), 0 28px 64px -12px rgba(14, 16, 24, 0.18)` | `0 12px 28px -4px rgba(0, 0, 0, 0.56), 0 32px 72px -12px rgba(0, 0, 0, 0.72)` |

Focus rings use `box-shadow: 0 0 0 1.5px var(--action);`.

## 6. Motion Curves & Reusable `.jx-*` / `.jelly-*` Classes

| Token | Value | Use |
| --- | --- | --- |
| `--spring` | `cubic-bezier(0.2, 1.38, 0.35, 1)` | Elastic pop-ins, sliding tabs, switch thumbs, mascots |
| `--soft` | `cubic-bezier(0.22, 0.82, 0.26, 1)` | Smooth surface settles, press down, `--ease-out` |
| `--snap` | `cubic-bezier(0.25, 1.32, 0.35, 1)` | Crisp micro-interactions, row hovers, badges |
| `--spring-linear` | `linear(0 0%, 0.25 7%, 0.72 16%, 1.03 26%, 1.145 35%, 1.09 45%, 0.984 61%, 0.975 69%, 1.005 87%, 1 100%)` | Dialog/popover elastic scale-in |

Helper classes in [src/styles/tokens.css](./src/styles/tokens.css):

- **Structural:** `.jx-shell`, `.jx-face`, `.jx-row`, `.jx-icon`, `.jx-end`, `.jx-num`, `.jx-mono`, `.jx-badge-action`
- **Motion & Type:** `.jelly-spring`, `.jelly-snap`, `.jelly-pressable` (`scale(0.95, 0.9)` at `75ms`), `.jelly-mascot`, `.jx-tabular`

Global `@media (prefers-reduced-motion: reduce)` collapses animations/transitions to `0.01ms` and resets hover/press transforms. React motion components respect `<MotionConfig reducedMotion="user">` in [src/main.tsx](./src/main.tsx).

## 7. CSS Bridges

[src/styles/shadcn.css](./src/styles/shadcn.css) stays preflight-free and bridges **shadcn/ui**, **affectUI (`--aui-*`)**, **chatcn (`--chatcn-*`)**, and **Beautiful UI** directly onto `--paper`, `--faint`, `--hover`, `--line`, `--ink`, `--sub`, `--action`, `--action-ink`, `--action-soft`, `--shadow-shell`/`--shadow-card`/`--shadow-popover`, `--hairline-inset`, `--font-sans`, and `--font-mono`.
