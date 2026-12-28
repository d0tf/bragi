# AGENTS.md — Bragi Engineering & Contributor Guide

This file is the authoritative quick-reference for human contributors and AI coding agents working on **Bragi**.

## Project Overview

Bragi is a lightweight, Windows-first desktop YouTube Music client built with **Rust (edition 2024) + Tauri v2** and a **React 19 + TypeScript + Tailwind CSS v4** frontend.

Read [SPEC.md](SPEC.md) for product/technical architecture and [DESIGN.md](DESIGN.md) for visual tokens, UI primitives, and motion rules.

## Verification Commands (Run Before Finishing Any Change)

| Check | Command | Expected |
|---|---|---|
| Rust formatting check | `cargo fmt --manifest-path src-tauri/Cargo.toml --check` | Exit 0, zero diffs |
| Rust Clippy lint gate | `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` | Exit 0, 0 warnings |
| Rust unit & integration tests | `cargo test --manifest-path src-tauri/Cargo.toml` | Exit 0, 0 warnings |
| Frontend unit tests | `pnpm test` | Exit 0, all Vitest suites pass |
| Typecheck + production bundle | `pnpm build` | Exit 0, 0 errors & 0 Rollup warnings |
| Landing page CSP & tests | `pnpm test:landing` | Exit 0, CSP hashes & landing-page tests pass |
| Full local verification | `pnpm verify` | Exit 0, all Rust, Web, and Landing checks pass |
| Verify + auto-clean artifacts | `pnpm verify:clean` | Exit 0, runs `pnpm verify` and removes `src-tauri/target` + `dist` only if all checks pass |
| Clean build artifacts | `pnpm clean` | Removes `src-tauri/target` and `dist` (keeps `node_modules`) |
| Dev desktop window | `pnpm tauri dev` | Opens Bragi desktop window |

## Repository Layout

```text
src/
├── assets/
│   ├── brand/            # Master brand vectors (Berkanan rune SVGs) + 1024px source PNG
│   └── fonts/            # Offline Clash Display & Satoshi variable woff2 + ITF license
├── components/
│   ├── ui/               # Design-system v2 primitives (Button, Select, MediaCard, AsciiField, etc.)
│   ├── layout/           # Window chrome & navigation (TitleBar, Sidebar)
│   ├── player/           # PlayerBar, QueueDrawer, SponsorBlockToast
│   └── overlays/         # Full-stage overlays & modals (LyricsStage, lyrics/, AuthModal, AppContextMenu)
├── pages/                # 5 primary routes (HomePage, SearchPage, LibraryPage, EqualizerPage, SettingsPage) + CollectionPage drill-down
├── stores/               # Zustand app store + Vitest tests
├── lib/                  # Typed IPC (tauri.ts), eqPresets.ts, filter.ts, motion.ts, queue.ts, share.ts, shortcuts.ts, useSeekScrubber.ts + tests
└── types/                # TypeScript interfaces mirroring src-tauri/src/{models,config}.rs

landing-page/             # Zero-dependency static site & share/deep-link resolver + CSP/verify scripts

src-tauri/
├── icons/                # 6 active Tauri runtime, installer, and system tray icons
└── src/
    ├── audio/            # Pure-Rust audio engine, bounded offline LRU cache (cache.rs), HTTP range MediaSource, 64-bit Biquad EQ DSP
    ├── auth/             # Modular auth (auth/{mod,storage,cookies,profile}.rs): Ephemeral WebView2 + Cookie auth + Windows Credential Manager cache
    ├── platform/         # Windows SMTC (souvlaki) & System Tray integration
    ├── plugins/          # Curated plugins (discord, do_not_track, lyrics/ incl. romanize.rs, precise_volume, sponsorblock)
    ├── ytm/              # Modular YTM client (ytm/{mod,parsers,browse,resolver,ambient}.rs): audio/ambient resolvers & InnerTube WEB_REMIX browse/search/radio
    ├── commands/         # Modular Tauri IPC handlers (commands/{mod,auth,browse,config,playback,updater}.rs) + validation boundaries
    ├── config.rs         # Persistent JSON configuration schema & built-in EQ presets
    ├── models.rs         # Shared serializable structs
    ├── state.rs          # SharedAppState & PlaybackGeneration guards
    └── lib.rs            # App bootstrap, event wiring, window/tray lifecycle
```

## Non-Negotiable Architecture & Security Invariants

1. **Isolated Ephemeral Sign-In (Zero Full Web-Wrapper)**: Authentication to `music.youtube.com` (`WEB_REMIX`) MUST use either the isolated ephemeral Tauri WebView2 sign-in popup (`label: "ytm-login"`, dedicated `data_directory`, **zero Tauri IPC permissions**, immediately destroyed after cookie capture) or the Paste Cookie / `cookies.txt` fallback. Never embed `music.youtube.com` inside Bragi's main UI or run a full browser/Electron wrapper.
2. **Credential Isolation**: `YtmCookieStore` and `SecureCacheStorage` (`src-tauri/src/auth/mod.rs`) MUST store `ytm-web-cookie`, `oauth_token`, and `auth_cookie` exclusively in Windows Credential Manager (`keyring`), never plaintext on disk. Unit tests must use `MockSecretStore`, never the live OS keyring.
3. **Pure-Rust Audio Pipeline**: Stream resolution uses the verified multi-tier cascade (`VISIONOS 0.1` → `VISIONOS 1.02` → `ANDROID_VR` → `IOS` → `rustypipe` unauth/auth → optional `yt-dlp`) with 4 KB tail-range pre-flight verification and matching client `User-Agent`. Decoding runs in `symphonia 0.6` + `symphonia-opus` + `cpal 0.18` on a dedicated OS thread with bounded error thresholds, HTTP range timeouts, and bounded mid-stream 403 recovery.
4. **Async Generation Guards**: Any async command that mutates playback or login state after an `.await` MUST check `PlaybackGeneration` (`state.rs`) or `login_generation` (`auth/mod.rs`). Note: `src-tauri/Cargo.toml` uses **Rust edition 2024**, where `gen` is a reserved keyword — always name variables `generation`.
5. **Strict IPC & WebView Security**: Maintain the explicit CSP in `src-tauri/tauri.conf.json`. Validate all external URLs (`validate_sponsorblock_url`), binary paths (`validate_yt_dlp_path`), and YouTube IDs (`is_valid_youtube_id`), and always use structured `.query(&[...])` for HTTP query params.
6. **Strictly 2 Lyrics Providers**: `src-tauri/src/plugins/lyrics/` supports **LRClib** and **YouTube Music** only. Do not add scraping providers.
7. **Locked Discord Application ID**: `BRAGI_DISCORD_CLIENT_ID` is locked in `src-tauri/src/plugins/discord.rs` via `option_env!("BRAGI_DISCORD_CLIENT_ID")` (compile-time overridable at build time via `BRAGI_DISCORD_CLIENT_ID`). Never expose a user-editable Discord Client ID input in Settings. Discord IPC MUST run on its dedicated `std::thread` with `RECONNECT_BACKOFF`.
8. **RustyPipe Reporter Disabled**: Keep `.no_reporter()` on `RustyPipe::builder()` in `lib.rs` so no debug dumps are written to disk.

## Coding Conventions

- **Rust**: Keep unit tests inline in `#[cfg(test)] mod tests` at the bottom of each module. Use `tracing::warn!` / `tracing::error!` for diagnostics, `parking_lot::Mutex` for fast sync locks, and return `Result<T, String>` from fallible Tauri commands.
- **TypeScript / React**: Strict TS (`noUnusedLocals`, `noUnusedParameters`). Keep all IPC calls typed in `src/lib/tauri.ts`. Use design-system primitives from `src/components/ui/index.tsx` (including `MediaCover` for artwork) without overriding primitive typography classes at call sites.
- **Commits**: Conventional commits (`feat:`, `fix:`, `test:`, `docs:`, `chore:`, `refactor:`).
- **Workspace Storage Hygiene**: Once a push, release workflow, or full QA/test handoff finishes green with zero errors and no further local Rust builds are pending, automatically run `pnpm clean` to reclaim `src-tauri/target` and `dist` without waiting for a manual cleanup request.
