# DESIGN.md — Bragi Design System & Motion Language (v2)

Bragi is named after the Norse god of poetry, the skald of Asgard. The interface should feel like a calm, high-craft audio instrument: neutral obsidian surfaces, crisp white type, **one** crimson voice, and a quiet field of ASCII glyphs that drifts like an aurora behind hero areas.

> v2 (Nov 2026) replaces v1. Changes: Clash Display + Satoshi replace Geist, contrast fixes (`ink-muted`, new `accent-fill`), ASCII field allowed under strict rules, Berkanan rune app icon, borderless media cards, full-width seekbar, plainer copy, per-screen layouts.

---

## 0. Principles

1. **The music is the colour.** Surfaces stay strictly neutral. Album art brings colour; Bragi adds only crimson.
2. **Crimson means "playing".** `accent` is reserved for playback state: seekbar fill, the playing row/card, the active lyric, the play button, toggles that are on, pressed PlayerBar buttons. Filter chips and tabs never use crimson — a selected chip inverts to `ink-primary`.
3. **Texture, not decoration.** The ASCII field is atmosphere at ~10% ink. It never sits behind lists or controls, never carries meaning, and stops under reduced motion.
4. **Instant where it's frequent.** Ctrl K, Space, ↑/↓ volume act with zero animation.
5. **Less chrome, bigger art.** Cards are artwork + text, not boxes around artwork.

---

## 1. Color System

All colors live as semantic CSS custom properties in [src/index.css](src/index.css) and map to Tailwind CSS v4 `@theme` tokens. Never hardcode hex colors in components.

### Obsidian Dark (`data-theme="skald-dark"`, Default)

| Token | Value | Role |
|---|---|---|
| `--bragi-bg-deep` | `#050506` | TitleBar, Sidebar, PlayerBar, Queue drawer (chrome) |
| `--bragi-bg-canvas` | `#0a0a0c` | Main page canvas, Tauri window `backgroundColor`, ASCII field ground |
| `--bragi-bg-card` | `#111114` | Cards, panels, popovers, track-list panels |
| `--bragi-bg-raised` | `#18181b` | Inputs, secondary buttons, chips, active nav item |
| `--bragi-bg-hover` | `#222227` | Hover fill; neutral badge fill |
| `--bragi-ink-primary` | `#fafafa` | Headings, track titles |
| `--bragi-ink-secondary` | `#a1a1aa` | Artists, descriptions (7.3:1 on card) |
| `--bragi-ink-muted` | `#8b8b94` | Timestamps, counts, metadata, idle icons — **changed** from `#71717a` (was 3.9:1, failed AA) |
| `--bragi-hairline` | `rgba(255,255,255,0.07)` | Dividers, card rings |
| `--bragi-hairline-strong` | `rgba(255,255,255,0.14)` | Input / secondary-button borders |
| `--bragi-accent` | `#f43f5e` | **Skaldic Crimson** — seek fill, playing state, active icons, accent text (5.4:1 on canvas) |
| `--bragi-accent-hover` | `#fb7185` | Hover of accent text/icons |
| `--bragi-accent-fill` | `#e11d48` | **New.** Fill of primary buttons & play button (white text 4.7:1) |
| `--bragi-accent-fill-hover` | `#be123c` | Hover/pressed of filled buttons |
| `--bragi-accent-soft` | `rgba(244,63,94,0.14)` | Playing-row wash, accent badges, pressed icon buttons |
| `--bragi-on-accent` | `#ffffff` | Text/icons on `accent-fill` |
| `--bragi-moss` | `#22c55e` | Privacy / connection only |
| `--bragi-moss-soft` | `rgba(34,197,94,0.12)` | Moss badge fill |
| `--bragi-ember` | `#ef4444` | Destructive actions & errors only |
| `--bragi-ascii-ink` | `rgba(250,250,250,0.10)` | ASCII glyphs |
| `--bragi-ascii-ink-strong` | `rgba(250,250,250,0.22)` | Dense ASCII glyphs (`# % @`) |
| `--bragi-ascii-accent` | `rgba(244,63,94,0.45)` | ≤2% crest glyphs |

### Pure Light (`data-theme="vellum-light"`)

| Token | Value |
|---|---|
| bg-deep / canvas / card / raised / hover | `#f4f4f5` / `#ffffff` / `#fafafa` / `#f4f4f5` / `#e4e4e7` |
| ink-primary / secondary / muted | `#09090b` / `#52525b` / `#63636b` |
| hairline / hairline-strong | `rgba(9,9,11,0.08)` / `rgba(9,9,11,0.16)` |
| accent / accent-hover | `#e11d48` / `#be123c` |
| accent-fill / accent-fill-hover / on-accent | `#e11d48` / `#be123c` / `#ffffff` |
| accent-soft | `rgba(225,29,72,0.10)` |
| moss / moss-soft | `#15803d` / `rgba(21,128,61,0.10)` |
| ember | `#dc2626` |
| ascii-ink / strong / accent | `rgba(9,9,11,0.09)` / `rgba(9,9,11,0.18)` / `rgba(225,29,72,0.35)` |

Contrast rule: body text ≥ 4.5:1 on its surface in **both** themes; icons, control borders, focus rings ≥ 3:1.

---

## 2. Typography

Two voices plus a mono — bundled offline as woff2 in `src/assets/fonts/` with `@font-face` (`font-display: swap`); zero runtime font requests. Both Fontshare families are free under the ITF Free Font License (keep the licence file with the fonts).

- **Display — Clash Display** (Fontshare): the skald's voice, sharp and rune-like. Only at **24px and up** (exception: the 16px "Bragi" wordmark). Tracking −0.01em to 0; tighter makes letters collide.
- **Sans — Satoshi** (Fontshare): all reading text — headings 2–3, titles, artists, buttons, settings.
- **Mono — Geist Mono** (`@fontsource-variable/geist-mono`) with `tabular-nums` for timestamps, Hz, dB, Q, kbps, %, and the ASCII field.

```css
--bragi-font-display: "Clash Display", "Satoshi", system-ui, "Segoe UI", sans-serif;
--bragi-font-sans: "Satoshi", system-ui, -apple-system, "Segoe UI", sans-serif;
--bragi-font-mono: "Geist Mono", ui-monospace, "Cascadia Mono", Consolas, monospace;
```

Weights to bundle: Clash Display 500, 600 · Satoshi 400, 500, 700 (or the two variable files) · Geist Mono 400, 500.

Scale (owned exclusively by `Heading`, `Text`, `Label`, `Badge`, `Display`, `Lyric` in [src/components/ui/index.tsx](src/components/ui/index.tsx)):

| Style | Font | Spec | Use |
|---|---|---|---|
| `Display` | Clash Display | 44px / 48px / 600 / -0.01em | Home greeting, landing hero |
| `Heading level={1}` | Clash Display | 28px / 1.15 / 600 / -0.005em | Page titles |
| `Heading level={2}` | Satoshi | 18px / 1.25 / 700 / -0.01em | Section titles |
| `Heading level={3}` | Satoshi | 15px / 1.3 / 700 / -0.005em | Card titles, settings groups |
| `Text lg / md / sm / xs` | Satoshi | 16/24 400 · 14/20 500 · 13/18 400 · 11/14 500 | Body, rows, artists, badges |
| `Label` | Satoshi | 11px / 500 / +0.08em / uppercase, `ink-muted` | Optional eyebrow, max one per section |
| `LyricActive` / `Lyric` | Clash Display | 34/42 600 · 28/38 500 | Lyrics stage |
| `Wordmark` | Clash Display | 16px / 600 / +0.01em | "Bragi" in the title bar |
| `Mono sm` / `Kbd` | Geist Mono | 12/16 400 · 11/14 500 | Numeric readouts, shortcut hints |

---

## 3. Spacing, Radius, Elevation, Layout

- **Spacing** (4px grid): 4 · 8 · 12 · 16 · 24 · 32 · 48. Page padding 32; section gap 32; card grid gap 16; settings row padding 16×20.
- **Radius**: `sm 6` chips/kbd/row thumbs · `md 10` buttons/inputs/nav/queue rows · `lg 14` cards/panels/popovers/card art · `xl 20` large artwork · `full` play button, toggles, avatars.
- **Elevation**: shadow-ring only.
  - `bragi-surface`: `0 0 0 1px var(--bragi-hairline), 0 1px 2px rgba(0,0,0,.4)` (light: `rgba(9,9,11,.06)`)
  - `bragi-floating`: `0 0 0 1px rgba(255,255,255,.09), 0 18px 40px -12px rgba(0,0,0,.7)` (light: `rgba(9,9,11,.08)` ring, `.18` drop)
- **Layout sizes**: TitleBar 48 · Sidebar 232 · PlayerBar 80 · Queue drawer 360 · content max 1280 · Settings max 760.
- The page canvas sits inside the chrome with a `radius-lg` top-left corner and `bragi-surface` ring, so chrome (`bg-deep`) frames the content (`bg-canvas`).

---

## 4. Brand & Icons

- **App icon / mark**: the **Berkanan rune ᛒ** (Elder Futhark "B") drawn as one continuous round-capped stroke. Master source files live in `src/assets/brand/` and compiled runtime/installer icons live in `src-tauri/icons/`:
  - `bragi-icon.svg` / `bragi-icon-1024.png` — white rune on `#e11d48` squircle. Regenerate Tauri sizes with `pnpm tauri icon src/assets/brand/bragi-icon-1024.png`.
  - `bragi-icon-dark.svg` — crimson rune on obsidian (alternative).
  - `bragi-mark.svg` — rune alone, `#f43f5e`; title bar at 18px next to the "Bragi" wordmark (Clash Display 600, 16px).
  - `bragi-tray.svg` (compiled as `src-tauri/icons/bragi-tray-32.png`) — white single-ink tray icon (use `#09090b` stroke for light taskbars).
  - Never rotate, outline or circle the rune; min size 14px; clear space ½ rune width.
- **UI icons**: Lucide, 24px grid, `strokeWidth={1.75}`, 18px in nav/toolbars, 20px in transport. Rest `ink-secondary` → hover `ink-primary` → active `accent`. Filled glyphs only for play/pause.

---

## 5. The ASCII Field (`<AsciiField />`)

Bragi's signature texture: a grid of Geist Mono glyphs ` .,:-=+*#%@` (12px / 14px line) whose density follows a slow function.

| Mode | Where | Look |
|---|---|---|
| `aurora` | Home hero (right ~55%, fades left) , Library header | Two drifting northern-light bands |
| `wave` | Lyrics stage — bottom band (~220px) | Audio waveform along the middle |
| `fjord` | Empty states, errors, onboarding, "No results" | Mountain ridge under a faint aurora |

Rules:
- Only on `bg-canvas` / `bg-deep`. Never behind lists, cards, controls or readable text. One field per screen.
- Three layers of glyphs: `ascii-ink` (value < .62), `ascii-ink-strong` (≥ .62), `ascii-accent` (crest, ≤ 2%). No other colours, no gradients on glyphs.
- Always masked (`mask-image`) to fade into the canvas.
- Renders at ~12 fps via `requestAnimationFrame` throttle; recomputes grid with `ResizeObserver`.
- Off (static single frame) under `prefers-reduced-motion`; paused when `document.hidden` or window minimized/hidden to tray.
- `aria-hidden="true"`, `pointer-events: none`, `user-select: none`.

---

## 6. Motion & Interaction Physics

- **Easing**: `--ease-out: cubic-bezier(0.23, 1, 0.32, 1)` (micro-interactions, popovers, cards) · `--ease-in-out: cubic-bezier(0.77, 0, 0.175, 1)` (layout) · `--ease-drawer: cubic-bezier(0.32, 0.72, 0, 1)` (Queue drawer, Lyrics stage).
- **Zero-animation rule**: Ctrl K focus, Space play/pause, ↑/↓ volume are instant.
- **Tactile**: buttons & cards use `.bragi-pressable` (`active:scale(0.97)`, 120ms ease-out).
- **Hover gating**: card zoom (1.03) and floating play button behind `@media (hover: hover) and (pointer: fine)`.
- **Origin-aware overlays**: popovers animate via `@starting-style` from their anchor edge.
- **Now-playing bars**: 3 bars, 900ms alternate, in `accent`; static at 60% under reduced motion.
- **Reduced motion**: global `@media (prefers-reduced-motion: reduce)` disables non-essential motion, incl. the ASCII field.

---

## 7. Components

- **Button**: `primary` (`accent-fill`, one per view) · `secondary` (`bg-raised` + `hairline-strong` inset) · `ghost` · `IconButton` 36px (`aria-pressed` → `accent` on `accent-soft`) · `PlayButton` 44px circle on `accent-fill`. Height 36 (sm 30), radius md, 14px/500.
- **Badge**: neutral (`bg-hover`), `accent` (`accent-soft` + `accent`, mono for numbers: "OPUS 148k", "Line-synced"), `moss` ("Private"). 22px, radius sm, 11px.
- **Chip** (filters, EQ presets, Library tabs): 32px pill, `bg-raised`; selected = `ink-primary` fill + `bg-canvas` text; optional mono count.
- **Kbd**: 20px, mono 11px, `hairline-strong` inset.
- **SearchField**: 40px (32 in title bar), `bg-raised`/`bg-card`, focus = 1px `accent` ring + 3px `accent-soft` halo. Results update as you type (200ms debounce).
- **Toggle**: 36×20, off `bg-hover` + `hairline-strong`, on `accent-fill`, `role="switch"`.
- **NavItem**: 38px, radius md; active = `bg-raised` + `accent` icon, label stays `ink-primary`.
- **MediaCover**: always used for artwork; fallback `bg-raised` + Lucide `<Music />` in `ink-muted`.
- **MediaCard**: no box — art (`radius-lg`, `bragi-surface`) + title (14/500) + subtitle (13, `ink-secondary`). Hover: art scale 1.03 + floating play button bottom-right. Playing: title `accent` + now-playing bars. Grid `repeat(auto-fill, minmax(160px, 1fr))`.
- **TrackRow**: grid `# · art 40 · title/artist · album · duration`, 56px, radius md, no hairlines between rows; hover `bg-raised`; playing = `accent-soft` wash + `accent` title + bars replacing index. Optional header row (Label style) with a hairline. Album column hides < 720px.
- **QueueItem**: 40px art · title/artist · mono duration; current = `accent-soft` wash (no outline box), pinned under "Now playing", rest under "Next up". Draggable.
- **PlayerBar**: 80px on `bg-deep`, hairline top. Full-width seekbar on its top edge (3px → 5px + thumb on hover, hover timestamp tooltip, SponsorBlock markers). Left: art 48 + title/artist + Like. Center: shuffle · prev · Play · next · repeat. Right: mono `1:04 / 1:43` · quality badge (opens Quality popover) · EQ · Lyrics · Queue (IconButtons, pressed when open) · volume icon + 96px slider + %.
- **SettingRow**: label (14/500) + one-line description (13, `ink-secondary`) left, control right; rows separated by `hairline` inside a `bg-card` panel.
- **AsciiField**: see §5.

---

## 8. Screens

- **TitleBar**: sidebar toggle + Berkanan mark + "Bragi" wordmark (Clash Display) · centered SearchField with `Ctrl K` + recent searches popover · Sign in / account button + window controls.
- **Sidebar**: four items, no "Navigation" heading — Home, Library, Equalizer (badge Off/Flat/preset), Settings (Search lives in the centered `TitleBar` `Ctrl K` field). Below the nav, a scrollable Quick Playlists list (pinned Liked songs + saved YouTube Music playlists) appears when signed in; stays clean and empty when signed out.
- **Home**: ASCII `aurora` hero (~208px) with Label eyebrow (e.g. "Saturday night"), `Display` greeting, one-line sub ("Synced with YouTube Music · 949 liked songs") and a **Resume** card on the right. Then **Quick picks** (3-column TrackRow grid, 9 items, "Play all" link) and **Listen again** / **Song mixes** (MediaCard rows). No promo banner. Refresh lives in a "…" menu; sync silently, toast on failure.
- **Search**: the title-bar field *is* the search; no separate Search button. Sections: Top result · Songs (TrackRows) · Albums · Artists · Playlists. Empty state uses ASCII `fjord`.
- **Library**: Heading + chips (All · Playlists 11 · Liked songs 949 · History 132). Saved playlists as MediaCards; Liked songs as TrackRow table with header; Play all (primary) + Shuffle (secondary).
- **Lyrics stage**: left column — 320px art (`radius-xl`, floating shadow), title, artist · album, like & share buttons, seekbar with mono times, prev/Play/next, sync badge (`Word-synced` / `Line-synced` / `Plain lyrics`). Right — lines centered vertically with progressive word/line fill; active line `LyricActive` in `ink-primary`; neighbours `ink-secondary`, others `ink-muted` fading with distance, plus optional romanization and timecodes. Top-right tools: `Cover` | `Lyrics` switcher, Video backdrop toggle, `LRCLIB` / `YouTube Music` source selector & romanization toggle, reload, close. ASCII `wave` band along the bottom of the left track column.
- **Equalizer**: header = title + one Toggle (replaces "Disabled" badge + "Turn On"), A/B bypass and Pro parametric as secondary buttons. Curve uses `accent` only when on, `ink-muted` when off. Presets as Chips. Band sliders in `bg-card` panel, readouts mono.
- **Settings**: 760px max, left section list (`Appearance` · `Playback` · `Shortcuts` · `Audio quality` · `Windows` · `Plugins` · `About`), SettingRows.
- **Up Next drawer**: 360px, `bg-deep`, `--ease-drawer` entrance. Header with track count, Jump to now playing, Clear, and close. Unified chronological draggable track list (`Now playing` highlighted in-place, virtualized for large queues); continuous radio discovery triggers on scroll when enabled in Settings.

---

## 9. Voice

Short, plain, sentence case; say what happens, not how it's built. Technical facts go in mono as data.

| Instead of | Write |
|---|---|
| Zero-pop 10-band studio DSP running natively in Rust with soft-knee anti-clipping protection. | 10-band equalizer with a soft limiter, so boosts never clip. |
| Keep audio playing silently in the Windows System Tray when closing the window. | Keep music playing when you close the window. |
| Auto-discover radio adds similar songs continuously | When the queue ends, keep playing similar songs. |
| Personalized recommendations synced with YouTube Music | Synced with YouTube Music · 949 liked songs |

---

## 10. Anti-Patterns (Never Introduce)

- Brownish/muddy or tinted dark surfaces — keep obsidian neutral.
- AI-slop rainbow / blue-purple gradients, glowing neon borders, glassmorphism.
- Coloured or dense ASCII art, ASCII behind content, or more than one ASCII field per screen.
- Crimson on non-playback UI (filters, tabs, generic links, section titles).
- Crimson outline boxes or left-border accent bars to mark "current".
- White text on `#f43f5e` fills (use `accent-fill`).
- Call-site typography overrides (`text-*`, `font-*`, `leading-*`, `tracking-*`) on UI primitives.
- Hardcoded hex values in components.