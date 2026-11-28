# DESIGN.md — Bragi Design System & Motion Language

Bragi's interface is engineered to feel like a calm, high-craft native audio instrument: true neutral pitch-black surfaces, crisp white typography, a single disciplined signature accent, and purposeful physical motion.

---

## 1. Color System

All colors live as semantic CSS custom properties in [src/index.css](src/index.css) and map to Tailwind CSS v4 `@theme` tokens. Never hardcode arbitrary hex colors in components.

### Obsidian Dark (`data-theme="skald-dark"`, Default)

| Token | Value | Role |
|---|---|---|
| `--bragi-bg-deep` | `#050506` | TitleBar, Sidebar, PlayerBar chrome |
| `--bragi-bg-canvas` | `#0a0a0c` | Main page canvas & Tauri window `backgroundColor` |
| `--bragi-bg-card` | `#111114` | Media cards, settings cards, popovers |
| `--bragi-bg-raised` | `#18181b` | Raised controls, inputs, hover fill |
| `--bragi-bg-hover` | `#222227` | Active hover surface |
| `--bragi-ink-primary` | `#fafafa` | Primary headings, track titles |
| `--bragi-ink-secondary` | `#a1a1aa` | Artists, descriptions, secondary labels |
| `--bragi-ink-muted` | `#71717a` | Timestamps, metadata, subtle icons |
| `--bragi-accent` | `#f43f5e` | **Skaldic Crimson** — active rail, progress bar, primary CTAs |
| `--bragi-accent-hover` | `#fb7185` | Primary hover state |
| `--bragi-moss` | `#22c55e` | Privacy / active connection badges |
| `--bragi-ember` | `#ef4444` | Destructive actions & error banners |

### Pure Light (`data-theme="vellum-light"`)
- Surfaces: `#f4f4f5` deep, `#ffffff` canvas, `#fafafa` card, `#f4f4f5` raised.
- Ink: `#09090b` primary, `#52525b` secondary, `#71717a` muted.
- Accent: `#e11d48` (high-contrast Skaldic Crimson for light backgrounds).

---

## 2. Typography

- **Sans**: `@fontsource-variable/geist` (bundled offline, zero external font requests).
- **Mono**: `@fontsource-variable/geist-mono` with `tabular-nums` for all timestamps, frequencies (`Hz`), `dB` readouts, Q-factors, bitrates, and volume percentages.
- **Scale** (owned exclusively by `Heading`, `Text`, `Label`, `Badge` in [src/components/ui/index.tsx](src/components/ui/index.tsx)):
  - `Heading level={1}`: `26px / 1.2 / semibold / -0.025em`
  - `Heading level={2}`: `18px / 1.25 / semibold / -0.02em`
  - `Heading level={3}`: `15px / 1.3 / semibold / -0.01em`
  - `Text`: `xs (11px)`, `sm (13px)`, `md (14px)`, `lg (16px)`

---

## 3. Elevation & Surfaces

- Use crisp **shadow-ring elevation** (`bragi-surface`, `bragi-floating`) rather than heavy drop shadows or glowing neon borders.
- Hairline borders use `rgba(255, 255, 255, 0.07)` in Obsidian Dark and `rgba(9, 9, 11, 0.08)` in Pure Light.

---

## 4. Motion & Interaction Physics

Inspired by design-engineering best practices:
- **Easing Curves**:
  - `--ease-out`: `cubic-bezier(0.23, 1, 0.32, 1)` — tactile micro-interactions, popovers, cards.
  - `--ease-in-out`: `cubic-bezier(0.77, 0, 0.175, 1)` — layout transitions.
  - `--ease-drawer`: `cubic-bezier(0.32, 0.72, 0, 1)` — Queue Drawer & Lyrics Stage entrances.
- **100+/Day Zero-Animation Rule**: Frequent keyboard actions (`Ctrl+K` Search focus, `Space` Play/Pause, `ArrowUp`/`ArrowDown` Volume) execute instantaneously without sluggish animations.
- **Tactile Feedback**: Interactive buttons & cards use `.bragi-pressable` (`active:scale(0.97)`).
- **Hover Gating**: Media card zoom/play overlays are gated behind `@media (hover: hover) and (pointer: fine)`.
- **Origin-Aware Overlays**: Popovers (e.g. Quality selector in `PlayerBar`) animate via `@starting-style` from their anchor edge (`transform-origin: bottom right`).
- **Reduced Motion**: Global `@media (prefers-reduced-motion: reduce)` disables non-essential motion.

---

## 5. Component & Visual Rules

- **Artwork Resilience**: Always render track, album, and playlist covers with `<MediaCover />` from [src/components/ui/index.tsx](src/components/ui/index.tsx) so missing/404 thumbnails degrade to a clean Obsidian `<Music />` icon instead of broken browser image indicators.
- **Layout Restraint**:
  - `Sidebar` stays minimal: 5 navigation items + bottom Audio Engine status card.
  - `HomePage` opens directly into a 3-column Quick Picks track grid (no oversized promotional hero banner).
  - `PlayerBar` uses a full-width YouTube Music-style top-edge seekbar with hover timestamp tooltip and SponsorBlock colored markers.
- **Explicit Visual Anti-Patterns (Never Introduce)**:
  - No brownish/muddy dark-mode tints — keep dark backgrounds strictly neutral obsidian.
  - No decorative ASCII art or AI-slop rainbow gradients.
  - No call-site typography overrides (`text-*`, `font-*`, `leading-*`, `tracking-*`) passed via `className` to UI primitives.
