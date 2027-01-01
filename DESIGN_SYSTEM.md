# WiskBot Design System — Made of Jelly Reconciliation

WiskBot adopts the **Made of Jelly** spatial rhythm, neutral surface ramp, concentric curvature, hairline elevation, and elastic spring physics — reconciled cleanly with every constraint in [AGENTS.md](./AGENTS.md).

## 1. AGENTS.md Reconciliations

| Area | Made of Jelly Reference | WiskBot Standard (Active) |
| --- | --- | --- |
| Brand Accent (`--action`) | `#ff466a` | Mapped to WiskBot brand green: `--brand-forest` (`#063d00`) in Light, `--brand-emerald` (`#5cc26c`) in Dark |
| Neutral Surfaces | Pure neutral paper & graphite | Kept 100% pure neutral (never tinted green) in both themes |
| Fonts | External / rounded display fonts | **Strict 2-font rule, CSP `font-src 'self' data:`** — bundled `@fontsource-variable/figtree` (`--font-display`) and `@fontsource-variable/inter` (`--font-sans`) only. No Google Fonts CDN, no DM Sans/Nunito, no monospace fonts. |
| Icons | `madeofjelly` | Monochrome `currentColor` via `src/components/icons.tsx` (`cutout` enabled; `JellyAgent` visor/eyes adapt to theme). No `lucide-react` or `@hugeicons/*`. |
| Verbatim Boundaries | — | `src/components/liquid-glass/*`, `src/components/ui/*-clean.tsx`, and `src/components/ui/chatcn/*` remain untouched and are themed exclusively via CSS custom properties in [src/styles/shadcn.css](./src/styles/shadcn.css). |

> **Single-line brand override:** To switch the entire workspace (buttons, active switches, focus rings, shadcn/affectUI/chatcn bridges) to Made of Jelly's reference `#ff466a` accent, edit only the two `--action` declarations in [src/styles/tokens.css](./src/styles/tokens.css) (`:root` and `:root[data-theme="dark"]`).

## 2. Color & Surface Tokens

Source of truth: [src/styles/tokens.css](./src/styles/tokens.css).

| Token | Light (`:root`) | Dark (`:root[data-theme="dark"]`) | Usage |
| --- | --- | --- | --- |
| `--paper` | `#ffffff` | `#121214` | Primary canvas, cards, dialogs, popovers |
| `--ink` | `#1c1c21` | `#fafafa` | Primary text and strong iconography |
| `--sub` | `#73737c` | `#abaab2` | Secondary / muted labels, metadata |
| `--faint` | `#f6f6f7` | `#202023` | Recessed tonal surfaces, bubbles, chips |
| `--hover` | `#f2f2f4` | `#252529` | Hover fills and gentle state shifts |
| `--line` | `#ededf0` | `#303034` | Hairline separators |
| `--control-gray` | `color-mix(in srgb, var(--ink) 5%, var(--paper))` | `color-mix(in srgb, var(--ink) 5%, var(--paper))` | Pill tracks, subtle inputs, control wells |
| `--action` | `var(--brand-forest)` (`#063d00`) | `var(--brand-emerald)` (`#5cc26c`) | Primary buttons, focus rings, active switches |
| `--text-on-brand` | `#ffffff` | `#091408` | Foreground on `--action` fills (WCAG AAA) |
| `--jelly-fill` / `--jelly-ink` / `--jelly-hover` | `var(--paper)` / `var(--ink)` / `var(--paper)` | Same (dynamic) | Scoped surface tokens for Jelly components |
| `--overlay-backdrop` | `rgba(14, 16, 24, 0.52)` | `rgba(14, 16, 24, 0.52)` | Modal and drawer scrim |

Legacy WiskBot aliases (`--bg-canvas`, `--bg-surface`, `--bg-bubble`, `--text-primary`, `--text-secondary`, `--text-muted`, `--border-subtle`, `--border-focus`, `--focus-ring-soft`) remain defined and mapped onto the ramp above so existing selectors keep working without breakage.

## 3. Spatial Rhythm & Concentric Radii

- **Spacing:** `--gap: 12px`, `--edge: clamp(16px, 1.55vw, 34px)`.
- **Concentric Radius Scale:**

| Token | Value | Use |
| --- | --- | --- |
| `--radius-sm` | `10px` | Compact rows, badges, inline controls |
| `--radius-md` | `16px` | Inputs, secondary cards, inner shells, deliverable chips |
| `--radius-lg` | `20px` | Popovers, routine disclosures, inspector panels |
| `--radius-panel` | `20px` | Panel alias |
| `--radius-stage` | `28px` | Modals, dialogs, primary stage containers |
| `--radius-pill` | `999px` | Pills, search bars, tab tracks, primary buttons |

Circular icon buttons use `border-radius: 50%`. Inner rounded elements nest concentrically inside outer stages (e.g., `16px`–`20px` shells inside `28px` stages).

## 4. Typography

- **Display / Headings:** `var(--font-display)` (`"Figtree Variable", "Figtree", sans-serif`)
- **UI / Body / Code / Paths / Shortcuts:** `var(--font-sans)` (`"Inter Variable", "Inter", sans-serif`)
- **Tracking Tokens:**
  - `--tracking-tight: -0.02em` (body, controls, labels)
  - `--tracking-heading: -0.03em` (section and panel headings)
  - `--tracking-display: -0.043em` (large display titles)
- **Tabular Numerals:** Use `.jx-tabular` (`font-variant-numeric: tabular-nums`) on counters, timestamps, timers, percentages, token/cost metrics, and numeric badges.

## 5. Elevation & Hairlines

Prefer calm tonal layering and inset hairlines over heavy outer `1px` borders.

| Token | Light | Dark |
| --- | --- | --- |
| `--hairline-inset` | `inset 0 0 0 1px rgba(28, 28, 33, 0.06)` | `inset 0 0 0 1px rgba(255, 255, 255, 0.08), inset 0 1px 0 rgba(255, 255, 255, 0.05)` |
| `--shadow-stage-item` | `0 1px 2px rgba(20, 20, 24, 0.04), 0 4px 12px -4px rgba(20, 20, 24, 0.06)` | `0 1px 2px rgba(0, 0, 0, 0.32), 0 6px 16px -4px rgba(0, 0, 0, 0.38)` |
| `--shadow-card` | `0 1px 2px rgba(20, 20, 24, 0.04), 0 8px 20px -8px rgba(20, 20, 24, 0.08)` | `0 2px 4px rgba(0, 0, 0, 0.36), 0 10px 24px -8px rgba(0, 0, 0, 0.48)` |
| `--shadow-popover` | `0 4px 12px -2px rgba(20, 20, 24, 0.08), 0 16px 36px -8px rgba(20, 20, 24, 0.14)` | `0 6px 16px -2px rgba(0, 0, 0, 0.48), 0 20px 44px -8px rgba(0, 0, 0, 0.62)` |
| `--shadow-modal` | `0 8px 24px -4px rgba(14, 16, 24, 0.10), 0 28px 64px -12px rgba(14, 16, 24, 0.18)` | `0 12px 28px -4px rgba(0, 0, 0, 0.56), 0 32px 72px -12px rgba(0, 0, 0, 0.72)` |

Combine elevation with `--hairline-inset` on floating surfaces: `box-shadow: var(--shadow-card), var(--hairline-inset);`.

Focus rings use `box-shadow: 0 0 0 1.5px var(--action);` (avoid harsh rectangular outlines inside pill or glass inputs).

## 6. Motion Curves & Tactile Utilities

| Token | Value | Use |
| --- | --- | --- |
| `--spring` | `cubic-bezier(0.2, 1.38, 0.35, 1)` | Elastic pop-ins, active tabs, mascot & press release |
| `--soft` | `cubic-bezier(0.22, 0.82, 0.26, 1)` | Smooth color/opacity settles, active press down, `--ease-out` |
| `--snap` | `cubic-bezier(0.25, 1.32, 0.35, 1)` | Snappy micro-interactions, switches, badges |
| `--spring-linear` | `linear(0 0%, 0.25 7%, 0.72 16%, 1.03 26%, 1.145 35%, 1.09 45%, 0.984 61%, 0.975 69%, 1.005 87%, 1 100%)` | Dialog/popover elastic scale-in |

Shared CSS utilities in [src/styles/tokens.css](./src/styles/tokens.css):

- `.jelly-spring` — 380ms spring transition across transform/opacity/surface/shadow/color/border
- `.jelly-snap` — 240ms crisp snap transition
- `.jelly-pressable` — squash-and-stretch press (`scale(0.95, 0.9)` at `75ms` on `:active:not(:disabled)`)
- `.jelly-mascot` — playful hover lift (`translateY(-2px) scale(1.06, 0.96)`) and press squash (`scale(0.94, 0.88)`)
- `.jx-tabular` — `font-variant-numeric: tabular-nums`

Global `@media (prefers-reduced-motion: reduce)` collapses animation/transition durations to `0.01ms`, forces `scroll-behavior: auto`, and disables press/hover transforms. React motion primitives are wrapped in `<MotionConfig reducedMotion="user">` in [src/main.tsx](./src/main.tsx).

## 7. Component & Bridge Mapping

[src/styles/shadcn.css](./src/styles/shadcn.css) stays preflight-free (`tailwindcss/theme.css` + `tailwindcss/utilities.css` + `tw-animate-css`) and bridges every third-party layer onto `tokens.css`:

- **shadcn/ui (`--background`, `--card`, `--popover`, `--primary`, `--secondary`, `--muted`, `--accent`, `--border`, `--ring`, `--radius`)**: Mapped to `--paper`, `--ink`, `--sub`, `--faint`, `--hover`, `--line`, `--control-gray`, `--action`, and `--radius-md`.
- **affectUI verbatim (`--aui-*`)**: Inherits `--paper`, `--ink`, `--sub`, `--line`, `--action`, `--shadow-card`/`--shadow-popover` + `--hairline-inset`, `--spring`, and `--radius-{sm,md,lg}`.
- **chatcn verbatim (`--chatcn-*`)**: Inherits neutral surfaces, `--action`, `--overlay-backdrop`, `--spring`/`--soft`, Made of Jelly radii, `0.95` press scale at `75ms`, and `0 0 0 1.5px var(--action)` focus ring.
- **Beautiful UI (`--surface`, `--field`, `--ink-2`, `--ink-3`, `--line-strong`, `--accent-ink`, `--shadow-hairline`)**: Maps onto `--paper`, `--faint`, `--sub`, `--action`, and `--hairline-inset`; does **not** redeclare `--hover`, `--ink`, `--line`, or `--shadow-card`, so `tokens.css` remains the single source of truth.
- **Native WiskBot components**: `ToolCallBlock.tsx`, `ApprovalCard.tsx`, `InlineErrorCard.tsx`, `ThinkingStatus.tsx`, and `.chat-bubble--assistant` remain native and preserve rounded assistant bubbles.
