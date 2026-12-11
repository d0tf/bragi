# SPEC.md — Bragi Product & Technical Specification

## 1. Vision & Scope

**Bragi** is a fast, privacy-respecting, Windows-first desktop client for **YouTube Music** built on **Rust + Tauri v2**. It delivers a native audio-first listening experience without Electron memory overhead and without risky embedded-browser Google logins.

### Explicit Non-Goals (V1)
- No foreground video player mode (audio-first architecture; optional muted <=360p/<=30fps ambient MV backdrop in Lyrics Stage only via range-cached `bragi-media://`).
- No full `music.youtube.com` Electron/Playwright web wrapper (native UI + direct `WEB_REMIX` API only).
- No third-party lyrics scrapers beyond **LRClib** and **YouTube Music**.
- No user-editable Discord Application ID or arbitrary presence spoofing.

---

## 2. System Architecture

```mermaid
flowchart LR
    UI["React 19 + Zustand UI\n(Tauri WebView + Strict CSP)"] -->|Typed Tauri IPC| CMD["commands/\n(Validation + Generation Guards)"]
    CMD --> YTM["ytm/\nDirect WEB_REMIX API &\nVISIONOS-First Audio Resolver"]
    CMD --> AUTH["auth/\nEphemeral WebView2 Sign-In + Cookie Fallback\n(Windows Credential Manager)"]
    CMD --> PLUG["7 Curated Plugins\n(Lyrics, SponsorBlock, Discord,\nPrecise Vol, Quality, EQ, DNT)"]
    YTM --> RANGE["HttpRangeMediaSource\n(Matching UA + 512 KB Cache)"]
    RANGE --> ENG["AudioEngine Thread\nSymphonia 0.6 + Opus →\n64-bit 10-Band Biquad EQ + Limiter →\nCPAL WASAPI"]
    ENG -->|12 Hz Ticks & Events| UI
    CMD --> WIN["platform/windows.rs\nWindows SMTC + System Tray"]
```

---

## 3. Core Subsystems

### 3.1 Pure-Rust Audio & DSP Pipeline
- **Stream Resolution** (`src-tauri/src/ytm/`):
  1. Direct InnerTube `VISIONOS` (`1.02` + cached `visitorData`) — full-range unencrypted Opus (`251` @ 48 kHz) and AAC-LC (`140` @ 44.1 kHz).
  2. Direct InnerTube `VISIONOS` (`0.1`) fallback.
  3. Direct InnerTube `ANDROID_VR` (`1.65.10`) & `IOS` (`20.10.4`) fallbacks.
  4. `rustypipe` unauthenticated → authenticated fallback.
  5. Optional `yt-dlp` fallback (path-validated).
  Every direct tier runs a **4 KB tail-range pre-flight probe** to bypass GVS PO-token 403 cutoffs automatically, and passes each client's matching `User-Agent` to `HttpRangeMediaSource`.
- **Buffered Streaming, Offline LRU Cache & Prefetching** (`src-tauri/src/audio/stream_source.rs`, `src-tauri/src/audio/cache.rs`, `src-tauri/src/commands/playback.rs`): Seekable `MediaSource` fetching 512 KB HTTP Range chunks (`MAX_CACHED_CHUNKS = 16`, ~8 MB per active track, preserving chunk 0 container headers on eviction, 12s per-chunk timeout, matching client `User-Agent`), backed by an optional bounded on-disk LRU audio cache (`audio-cache/`) with single-flight downloads, quality-aware lookups, and background next-track stream pre-resolution + cache warming before EOF.
- **Playback, Resampling & Output Switching** (`src-tauri/src/audio/engine.rs`): Decodes via `symphonia 0.6` + `symphonia-opus`, normalizes channels & resamples to the selected WASAPI output device (`cpal`, live device switching with automatic default-device fallback), keeps `ActiveDecoder` parked at EOF for zero-latency Repeat-One & replay, and aborts cleanly after bounded consecutive I/O (3) or decode (16) errors.
- **DSP Chain** (`src-tauri/src/audio/dsp/`): 64-bit Direct Form II Transposed 10-band cascaded Biquad IIR EQ (`32 Hz–16 kHz`) with ~15 ms coefficient smoothing, optional YouTube `loudnessDb` loudness normalization, Preamp, Auto-Headroom, Soft-Knee Anti-Clipping Limiter, and bit-identical A/B Bypass.

### 3.2 Authentication & Credential Security
- **Ephemeral YouTube Music Sign-In + Paste Cookie Fallback** (`src-tauri/src/auth/`, `src-tauri/src/commands/auth.rs`): Opens an isolated Tauri WebView2 popup (`ytm-login`, dedicated `data_directory`, zero IPC capabilities) that captures `music.youtube.com` session cookies upon login and is **immediately destroyed**. Includes a built-in fallback accepting raw `Cookie` headers, `Copy as cURL`, or Netscape `cookies.txt` from Chrome/Edge/Firefox. Guest Mode works without signing in.
- **Credential Storage**: `YtmCookieStore` and `SecureCacheStorage` store session cookies (`ytm-web-cookie`, `oauth_token`, `auth_cookie`) exclusively in **Windows Credential Manager** (`keyring`), writing only non-sensitive RustyPipe cache metadata to `%APPDATA%\com.bragi.desktop\rustypipe-cache.json`.
- **Direct `WEB_REMIX` Profile, Home & Library Sync**:
  - Real display name, `@handle`, and avatar resolved via `music.youtube.com/youtubei/v1/account/account_menu` (`SAPISIDHASH`).
  - Personalized Home (`FEmusic_home`), paginated Liked Songs (`VLLM`, 100% music only), Saved Playlists (`FEmusic_liked_playlists`), Private Playlists (`VL...`), and YouTube Music History (`FEmusic_history`) fetched directly via authenticated `music.youtube.com/youtubei/v1/browse`.

- **Session Persistence** (`src-tauri/src/state.rs`, `src-tauri/src/config.rs`): Atomically writes `bragi-settings.json`, `recent-tracks.json`, and `last-session.json` (active track, playback timestamp, windowed queue, shuffle/repeat) to `%APPDATA%\com.bragi.desktop\` so **Resume Last Session** restores cleanly on relaunch.

---

## 4. Curated Plugins (7 Built-In)

| Plugin | Backend Module | Key Capabilities |
|---|---|---|
| **Equalizer Studio** | `audio/dsp/{biquad,equalizer}.rs` | 10-band 64-bit Biquad EQ, 10 built-in + custom presets, AutoEQ / EqualizerAPO `.txt` & JSON preset import/export, live SVG transfer curve, Preamp, Auto-Headroom, Soft-Knee Limiter, A/B Bypass, Pro Parametric Mode (Hz, Q, LowShelf/Peaking/HighShelf). |
| **Precise Volume** | `plugins/precise_volume.rs` | Configurable step %, mouse-wheel & Arrow keys, Windows global hotkeys, perceptual exponential curve, persisted level. |
| **Quality Changer** | `ytm/`, `commands/playback.rs` | Live `Auto / Best / High / Medium / Low` and `Auto / Opus / AAC` switching preserving live playback position. |
| **SponsorBlock** | `plugins/sponsorblock.rs` | SHA-256 4-char hash-prefix privacy API, interval merging, seekbar markers, frame-accurate skip, Undo Skip toast. |
| **Synced Lyrics** | `plugins/lyrics/{mod,lrc,lrclib,romanize,ytmusic}.rs` | Strictly **LRClib** (default) + **YouTube Music** fallback; split karaoke stage with progressive word/line fill, offline Japanese/Chinese/Korean/Cyrillic/Greek romanization (`plugins/lyrics/romanize.rs` — embedded Lindera IPADIC + Pinyin + Hangul + Cyrillic/Greek transliteration), optional muted ambient MV backdrop (`bragi-media://`), depth-of-field blur, auto-scroll + manual override, and `• • •` interlude dots. |
| **Discord Rich Presence** | `plugins/discord.rs` | Dedicated OS thread IPC (`ActivityType::Listening`), compile-time `BRAGI_DISCORD_CLIENT_ID` (`option_env!`), 5s reconnect backoff, status display mode, timestamps, Listen button, pause inactivity auto-clear. |
| **Do Not Track** | `plugins/do_not_track.rs` | Zero YouTube web telemetry pings, recursive ad-field pruning, URL tracking param stripping, `DNT`/`Sec-GPC` headers, SponsorBlock hash-prefix mode. |

---

## 5. Windows Native Integration

- **SMTC** (`souvlaki`): Hardware media keys & Windows 10/11 volume flyout metadata/controls bound to a permanent hidden parking `HWND` so controls stay active even when the main window is unloaded in tray mode.
- **System Tray & Ephemeral Tray Mode**: Left-click toggle, Play/Pause, Next, Previous, Quit; configurable `close_to_tray`, `minimize_to_tray`, and `unload_webview_in_tray` (enabled by default, opt-out in Settings). When enabled, hiding to tray destroys the WebView2 UI window while playback and SMTC continue in the Rust process, restoring multi-monitor/DPI-safe window geometry on reopen.
- **WebView2 Memory & Process Recovery**: Applies `ICoreWebView2_19` `MemoryUsageTargetLevel::Low` and lean `additionalBrowserArgs` on window creation, and attaches a bounded `ProcessFailed` handler to reload or recreate the UI automatically without interrupting audio.
- **Start at Windows Login**: Native `tauri-plugin-autostart` with `--minimized` support routing directly to tray on launch.
- **Single-Instance & Deep Links (`bragi://play?...`)**: Focuses or restores the existing window on duplicate launch (`tauri-plugin-single-instance`) and routes `bragi://play?...` deep links (`v`, `list`, `browse`, `channel` targets validated via `parse_bragi_deep_link` and drained via `take_pending_deep_link`).
- **Signed Auto-Updater** (`src-tauri/src/commands/updater.rs`): Checks and installs signed GitHub Releases updates (`tauri-plugin-updater` with `requireSignedVersion`, bounded 128 MB download cap, and redirect/host allowlist pinned to `github.com/d0tf/bragi/releases/`, `objects.githubusercontent.com`, and `release-assets.githubusercontent.com`).
- **Session Recovery (`last-session.json`)**: Atomically persists and restores the last playing track, timestamp, and windowed queue when `resume_last_session` is enabled.

---

## 6. Roadmap Ideas (Future Versions)

- Full YouTube Music playlist CRUD (create, rename, delete playlists, and add/remove tracks).
- Cross-platform Linux/macOS packaging once Windows experience is battle-tested.
