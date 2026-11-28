# Bragi

A lightweight, Windows-first desktop **YouTube Music** client built with **Rust + Tauri v2** and a calm, pitch-black **React 19 + TypeScript + Tailwind CSS v4** interface.

## Highlights

- **Pure-Rust Audio & DSP Engine**: Streams and decodes adaptive YouTube Music audio (`Opus` & `AAC-LC`) natively via a 4-tier pure-Rust resolver (`ANDROID_VR` → `IOS` → `rustypipe` → optional `yt-dlp`), HTTP Range chunk buffering, `symphonia` (`0.6`) + `symphonia-opus`, and `cpal` WASAPI output.
- **Default-Browser Sign-In (Zero In-App Browser)**: Clicking **Sign in via Browser** opens Google's official `google.com/device` flow in your own default browser (Chrome, Edge, or Firefox). Bragi never asks for your password, stores OAuth tokens exclusively in **Windows Credential Manager**, and works immediately in **Guest Mode**.
- **7 Curated Built-In Plugins**:
  1. **Equalizer Studio**: 64-bit series-cascaded 10-band Biquad IIR EQ (`32 Hz–16 kHz`), Preamp, Auto-Headroom, Soft-Knee Anti-Clipping Limiter, live SVG transfer-function curve, 10 built-in + custom presets, A/B Bypass, and **Pro Parametric Mode** (editable Hz, Q-Factor, and filter type).
  2. **Precise Volume**: Configurable step increments, mouse-wheel & Arrow key controls, Windows global hotkeys, perceptual exponential curve, and floating Volume HUD.
  3. **Quality Changer**: Live bitrate/codec switching (`Auto / Best / High / Medium / Low`, `Opus / AAC`) preserving playback timestamp.
  4. **SponsorBlock**: Frame-accurate skipping of non-music sections, intros, outros, and sponsor segments via SponsorBlock's SHA-256 hash-prefix privacy API, with colored seekbar markers and **Undo Skip** toast.
  5. **Synced Lyrics (Apple Music Karaoke Stage)**: Strictly **LRClib** and **YouTube Music** providers, featuring a split album-art stage, progressive word/line karaoke fill, depth-of-field blur, smooth auto-scroll with manual-scroll override, and rhythmic `• • •` instrumental interlude dots.
  6. **Discord Rich Presence**: Native Rust IPC (`Listening` activity type, album art, live timestamps, auto-reconnect, customizable status display text, Listen button, and pause inactivity auto-clear).
  7. **Do Not Track**: Zero YouTube web telemetry pings, recursive ad-payload pruning, tracking query parameter stripping, `DNT`/`Sec-GPC` headers, and SponsorBlock hash-prefix privacy.
- **Obsidian Dark & Skaldic Crimson UI**: True pitch-black surfaces (`#050506` / `#0a0a0c` / `#111114`), crisp white typography (`Geist` + `Geist Mono`), Skaldic Crimson (`#f43f5e`) accent, Pure Light theme toggle, instant `Ctrl+K` Search, and full-width top-edge seekbar.
- **Windows Native Integration**: Windows System Media Transport Controls (SMTC), System Tray (`close_to_tray` & `minimize_to_tray`), Start at Login, and Single-Instance Lock.

## Download

Grab the latest Windows installer (`.exe` NSIS or `.msi`) from the **Releases** page on GitHub.

## Development

```powershell
pnpm install
pnpm tauri dev
```

## Build & Verify

```powershell
cargo test --manifest-path src-tauri/Cargo.toml
pnpm test
pnpm build
pnpm tauri build
```

## Documentation

- [SPEC.md](SPEC.md) — Architecture, audio/DSP pipeline, OAuth security model, and plugin specifications
- [DESIGN.md](DESIGN.md) — Obsidian Dark / Pure Light tokens, typography, and motion guidelines
- [AGENTS.md](AGENTS.md) — Quick reference for contributors and AI coding agents
- [CONTRIBUTING.md](CONTRIBUTING.md) — Local setup, verification gates, and release workflow

## License

[MIT](LICENSE)
