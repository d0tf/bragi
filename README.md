# Bragi

A lightweight, Windows-first desktop YouTube Music client built with **Rust + Tauri v2** and a calm, Nordic-crafted **React 19 + Tailwind CSS v4** interface.

## Highlights

- **Pure-Rust Audio & DSP Engine**: Streams and decodes adaptive YouTube Music audio (`Opus` & `AAC-LC`) natively via `rustypipe` + `symphonia` (`0.6`) + `symphonia-opus` + `cpal`, with an optional automatic `yt-dlp` fallback if YouTube alters stream protection.
- **Default Browser Sign-In (Zero In-App Browser)**: Clicking **Sign in via Browser** opens Google's official `google.com/device` account selection in your own default browser (Chrome, Edge, or Firefox). Bragi never asks for your password, and stores OAuth credentials in **Windows Credential Manager**. Guest Mode works immediately without signing in.
- **7 Curated Plugins**:
  1. **Equalizer Studio**: 64-bit series-cascaded 10-band Biquad IIR EQ (`32 Hz–16 kHz`), Preamp, Soft-Knee Limiter, Auto Headroom, live SVG transfer-function curve, curated & custom presets, A/B Bypass, and **Pro Parametric Mode** (editable Hz, Q-Factor, and filter type).
  2. **Precise Volume**: Configurable step increments, mouse-wheel & Arrow key controls, Windows global hotkeys, perceptual exponential curve, and floating Volume HUD.
  3. **Quality Changer**: Live bitrate/codec switching (`Auto / Best / High / Medium / Low`, `Opus / AAC`) preserving playback timestamp.
  4. **SponsorBlock**: Frame-accurate skipping of non-music intros, outros, and sponsor segments via SponsorBlock's SHA-256 hash-prefix privacy API, with colored seekbar markers and **Undo Skip** toast.
  5. **Synced Lyrics (Apple Music Karaoke Stage)**: Strictly **LRClib** and **YouTube Music** providers, featuring a split album-art stage, progressive word/line karaoke fill, depth-of-field blur on inactive lines, smooth auto-scroll with manual-scroll override, and rhythmic `• • •` instrumental interlude dots.
  6. **Discord Rich Presence**: Native Rust IPC (`Listening` activity type, album art, timestamps, customizable status text, inactivity auto-clear, and configurable Application ID in Settings).
  7. **Do Not Track**: Zero YouTube web telemetry pings, ad payload pruning, tracking query parameter stripping, `DNT`/`Sec-GPC` headers, and SponsorBlock hash-prefix privacy.
- **Obsidian Dark & Skaldic Crimson Aesthetic**: True pitch-black dark mode (**Obsidian Dark**: `#050506` / `#0a0a0c` / `#111114`, crisp `#fafafa` ink) paired with Bragi's signature **Skaldic Crimson** (`#f43f5e`) accent and an optional **Pure Light** theme, plus subtle tactile motion and shadow-ring surface elevation.
- **Windows Native Integration**: Windows System Media Transport Controls (SMTC), optional System Tray (close/minimize to tray), Start at Login, and Single-Instance Lock.

## Development

```bash
pnpm install
pnpm tauri dev
```

To optionally inspect design-system typography and spacing tokens with the Retouche overlay during development:

```bash
$env:VITE_RETOUCHE="1"; pnpm tauri dev
```

## Build & Verify

```bash
pnpm build
cargo test --manifest-path src-tauri/Cargo.toml
pnpm tauri build
```
