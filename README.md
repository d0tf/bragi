# Bragi

A lightweight, Windows-first desktop **YouTube Music** client built with **Rust + Tauri v2** and a calm, pitch-black **React 19 + TypeScript + Tailwind CSS v4** interface.

## Highlights

- **Pure-Rust Audio & DSP Engine**: Streams and decodes adaptive YouTube Music audio (`Opus` & `AAC-LC`) natively via a 6-tier pure-Rust resolver (`VISIONOS 1.02` → `VISIONOS 0.1` → `ANDROID_VR` → `IOS` → `rustypipe` → optional `yt-dlp`) with a 4 KB tail-range pre-flight probe, HTTP Range chunk buffering, bounded on-disk LRU audio caching, next-track stream prefetching, optional loudness normalization (`loudnessDb`), `symphonia` (`0.6`) + `symphonia-opus`, and live-switchable `cpal` WASAPI output device selection.
- **Isolated Ephemeral Sign-In + Cookie Fallback**: Clicking **Sign in** opens an isolated ephemeral WebView2 popup (`ytm-login`) with zero Tauri IPC capabilities that is immediately destroyed and profile-purged once cookies are captured — or use the built-in Paste Cookie / `cookies.txt` fallback. Bragi never asks for your password, stores session credentials exclusively in **Windows Credential Manager**, and works immediately in **Guest Mode**.
- **7 Curated Built-In Plugins**:
  1. **Equalizer Studio**: 64-bit series-cascaded 10-band Biquad IIR EQ (`32 Hz–16 kHz`), Preamp, Auto-Headroom, Soft-Knee Anti-Clipping Limiter, live SVG transfer-function curve, 10 built-in + custom presets, AutoEQ / EqualizerAPO `.txt` & JSON import/export, A/B Bypass, and **Pro Parametric Mode** (editable Hz, Q-Factor, and filter type).
  2. **Precise Volume**: Configurable step increments, mouse-wheel & Arrow key controls, Windows global hotkeys, perceptual exponential curve, and floating Volume HUD.
  3. **Quality Changer**: Live bitrate/codec switching (`Auto / Best / High / Medium / Low`, `Opus / AAC`) preserving playback timestamp.
  4. **SponsorBlock**: Frame-accurate skipping of non-music sections, intros, outros, and sponsor segments via SponsorBlock's SHA-256 hash-prefix privacy API, with colored seekbar markers and **Undo Skip** toast.
  5. **Synced Lyrics (Karaoke Stage)**: Strictly **LRClib** and **YouTube Music** providers, featuring a split album-art stage, progressive word/line karaoke fill, offline Japanese/Chinese/Korean romanization (`Hepburn Romaji` via Lindera IPADIC, `Pinyin`, and `Hangul`), optional muted ambient MV backdrop, depth-of-field blur, smooth auto-scroll with manual-scroll override, and rhythmic `• • •` instrumental interlude dots.
  6. **Discord Rich Presence**: Native Rust IPC (`Listening` activity type, album art, live timestamps, auto-reconnect, customizable status display text, Listen button, and pause inactivity auto-clear).
  7. **Do Not Track**: Zero YouTube web telemetry pings, recursive ad-payload pruning, tracking query parameter stripping, `DNT`/`Sec-GPC` headers, and SponsorBlock hash-prefix privacy.
- **Obsidian Dark & Skaldic Crimson UI**: True pitch-black surfaces (`#050506` / `#0a0a0c` / `#111114`), crisp typography (`Clash Display` + `Satoshi` + `Geist Mono`), Skaldic Crimson (`#e11d48`) accent, Pure Light theme toggle, instant `Ctrl+K` Search, Resume Last Session, custom app context menu, and full-width top-edge seekbar.
- **Windows Native Integration**: Windows System Media Transport Controls (SMTC), System Tray (`close_to_tray`, `minimize_to_tray`, and default-on ephemeral tray mode that unloads the WebView2 UI while hidden in the tray and restores window geometry on reopen), WebView2 process recovery, Start at Login (`--minimized`), and Single-Instance Lock.

## Download

Grab the latest Windows installer (`.exe` NSIS or `.msi`) from the **Releases** page on GitHub.

## Development

```powershell
pnpm install
pnpm tauri dev
```

## Build & Verify

```powershell
cargo fmt --manifest-path src-tauri/Cargo.toml --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
pnpm test
pnpm build
pnpm tauri build
```

## Documentation

- [SPEC.md](SPEC.md) — Architecture, audio/DSP pipeline, authentication & credential security model, and plugin specifications
- [DESIGN.md](DESIGN.md) — Obsidian Dark / Pure Light tokens, typography, and motion guidelines
- [AGENTS.md](AGENTS.md) — Quick reference for contributors and AI coding agents
- [CONTRIBUTING.md](CONTRIBUTING.md) — Local setup, verification gates, and release workflow

## License

[MIT](LICENSE)
