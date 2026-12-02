# Bragi

A desktop client for **YouTube Music** on Windows, built with Rust and Tauri v2.

[Website](https://bragi.teamtom.club) · [Download](https://github.com/d0tf/bragi/releases/latest) · [MIT License](LICENSE)

> **Status:** early release (v0.1.0). Windows only for now.

Bragi plays YouTube Music in a native window instead of a browser tab. Audio is streamed and decoded by a Rust engine, and the interface is React + TypeScript running in WebView2. You can use it as a guest or sign in with your YouTube Music account.

## Features

### Playback and audio
- Streams Opus and AAC-LC audio and decodes it in Rust (`symphonia`, output through `cpal`).
- Resolves streams through several YouTube clients in turn, checking each stream with a small 4 KB request before playing it. If [yt-dlp](https://github.com/yt-dlp/yt-dlp) is installed, it is used as the last fallback.
- Buffers audio with HTTP range requests and prefetches the next track.
- Keeps recently played audio in an on-disk cache (512 MB by default, adjustable in Settings, with usage stats and a clear button).
- Audio quality: Auto, Best, High, Medium or Low, and codec Auto, Opus or AAC. Changing it keeps your place in the track.
- Optional volume normalization (off by default).
- Choose the output device. Bragi falls back to the system default if it disappears.

### Equalizer
- 10-band EQ from 32 Hz to 16 kHz, with preamp, auto-headroom and a soft-knee limiter.
- 10 built-in presets, plus your own saved presets.
- Live response curve and an A/B bypass toggle.
- Pro mode: edit each band's frequency (20 Hz–20 kHz), Q (0.3–10) and filter type (low shelf, peaking, high shelf).
- Import AutoEQ / EqualizerAPO `.txt` or `.json` presets. Export to AutoEQ `.txt`.

### Lyrics
- Synced lyrics from **LRCLIB** and **YouTube Music**. If one has nothing, Bragi tries the other.
- Word-by-word or line-by-line highlighting, depending on what the source provides.
- Offline romanization for Japanese (Hepburn), Chinese (Pinyin), Korean (Revised Romanization), Cyrillic and Greek.
- Auto-scroll that pauses while you scroll yourself. Instrumental breaks show animated dots.
- Optional muted music-video backdrop (off by default).

### Library and listening
- Home, Search (`Ctrl+K`), Library, and album, artist and playlist pages.
- Queue: play next, add to queue, reorder, remove, clear.
- Endless radio from the current track, repeat and shuffle, and liking tracks (when signed in).
- Resumes your last session on launch (can be turned off).

### Sharing
- **Share** creates a clean `https://bragi.teamtom.club/listen?...` link with no tracking parameters.
- `bragi://play?...` links open the track, album, artist or playlist directly in Bragi.

### Sign-in and privacy
- **Sign in** opens a separate, private WebView2 window. It has no access to Bragi's app commands and is closed and wiped after your cookies are captured. You can also paste a Cookie header, a cURL command or a `cookies.txt` file.
- You type your password on Google's own page. Bragi never sees or stores it.
- Session cookies are stored in **Windows Credential Manager**, not in plain files.
- Bragi sends no YouTube telemetry pings. It removes ad data from responses, strips tracking parameters from links, and sends `DNT` / `Sec-GPC` headers.

### Extras and integrations
- **SponsorBlock** (on by default): skips non-music sections, intros, outros, sponsor segments and similar segments. Segments are shown on the seekbar, and an **Undo** button appears after each skip. Lookups send only a 4-character hash prefix of the video ID.
- **Discord Rich Presence** (off by default): shows the track as "Listening to", with artwork, timestamps and a **Listen on Bragi** button. It clears after 10 minutes paused.
- **Precise volume**: adjustable volume step, mouse wheel over the player bar, arrow keys, and optional global hotkeys.

### Windows integration
- Media keys and the Windows media overlay (SMTC).
- System tray with playback controls. Closing the window sends Bragi to the tray by default.
- Low-memory tray mode (on by default): the interface is unloaded while Bragi is hidden in the tray and restored when you reopen it.
- Start at login (minimized), single instance, configurable keyboard shortcuts, UI zoom (`Ctrl` `+` / `-` / `0`), and dark or light theme.

## Requirements

- Windows 10 or 11 (64-bit)
- [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) (already installed on most Windows 10/11 systems)

## Download

Get the latest installer from [GitHub Releases](https://github.com/d0tf/bragi/releases/latest), as either a `.exe` (NSIS) or a `.msi`.

Each release includes `SHA256SUMS.txt`. To verify a download:

```powershell
Get-FileHash .\Bragi_0.1.0_x64-setup.exe -Algorithm SHA256
```

Compare the hash with the matching line in `SHA256SUMS.txt`. Installed builds check GitHub Releases for signed updates automatically on startup, or manually from **Settings → About → Updates**.

## Development

Prerequisites: Rust (stable), Node.js 22+, pnpm, the WebView2 Runtime, and the Visual Studio C++ Build Tools. See [CONTRIBUTING.md](CONTRIBUTING.md) for details.

```powershell
pnpm install
pnpm tauri dev
```

### Build and verify

```powershell
cargo fmt --manifest-path src-tauri/Cargo.toml --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
pnpm typecheck
pnpm test
pnpm build
node landing-page/scripts/check-csp.mjs
node --test landing-page/scripts/verify.test.mjs
pnpm tauri build
```

## Documentation

- [SPEC.md](SPEC.md): architecture, audio pipeline, authentication and credential model, plugins
- [DESIGN.md](DESIGN.md): colors, typography and motion guidelines
- [AGENTS.md](AGENTS.md): quick reference for contributors and AI coding agents
- [CONTRIBUTING.md](CONTRIBUTING.md): local setup, checks and release process
- [landing-page/README.md](landing-page/README.md): static marketing site, `/listen` share page, CSP and Vercel deploy notes

## License

[MIT](LICENSE)

Bragi is an independent project and is not affiliated with, endorsed by, or sponsored by YouTube or Google.
