# Plan 003: Add characterization tests for Rust runtime modules and set up Vitest for the frontend

> **Executor instructions**: Follow this plan step by step. Run every
> verification command and confirm the expected result before moving to the
> next step. If anything in the "STOP conditions" section occurs, stop and
> report — do not improvise. When done, update the status row for this plan
> in `plans/README.md` — unless a reviewer dispatched you and told you they
> maintain the index.
>
> **Drift check (run first)**: `git diff --stat <planned-at SHA>..HEAD -- package.json vite.config.ts src-tauri/src/audio/engine.rs src-tauri/src/audio/stream_source.rs src-tauri/src/ytm/mod.rs src-tauri/src/plugins/discord.rs src/stores/appStore.ts`
> (If this repository was initialized after this plan was written, compare the
> "Current state" excerpts below directly against the live files before
> proceeding; on a mismatch, treat it as a STOP condition.)

## Status

- **Priority**: P1
- **Effort**: M
- **Risk**: LOW
- **Depends on**: plans/001-secure-oauth-token-storage.md
- **Category**: tests
- **Planned at**: commit `05590f2`, 2026-11-28

## Why this matters

Bragi's 27 existing Rust tests cover DSP, parser, auth-storage, and validator helpers, while the highest-risk runtime code — `audio/engine.rs`, `audio/stream_source.rs`, `ytm::pick_preferred_stream`, `discord::pad_discord_text`, and the entire React/Zustand frontend (`src/stores/appStore.ts`, `src/components/LyricsStage.tsx`) — has zero automated test coverage. Two small safety bugs already hide in those untested helpers (`pick_preferred_stream` panics on an empty slice at `ytm/mod.rs:1297`, and `pad_discord_text` checks byte length `trimmed.len() > 128` at `discord.rs:202` rather than char count). Establishing these tests first creates a fast, deterministic safety net before Plans 004–006 modify playback and audio-engine state machines.

## Current state

- `package.json:7-15` — no test runner or `"test"` script exists:
```json
  "scripts": {
    "dev": "vite",
    "build": "tsc --noEmit && vite build",
    "preview": "vite preview",
    "typecheck": "tsc --noEmit",
    "tauri": "tauri",
    "tauri:dev": "tauri dev",
    "tauri:build": "tauri build"
  },
```
- `vite.config.ts:1-15` — uses Vite 6.3.5 + `@tailwindcss/vite` + `@vitejs/plugin-react` + `retouche-dev/vite` with `@` alias -> `./src`.
- `src-tauri/src/audio/engine.rs:24-29` (`secs_to_time`) and `592-643` (`convert_and_resample_to_stereo`) — zero tests.
- `src-tauri/src/audio/stream_source.rs:12-185` (`HttpRangeMediaSource`) — zero tests for range chunking, `SeekFrom::{Start,Current,End}`, negative seek rejection, and chunk-0 preservation on eviction.
- `src-tauri/src/ytm/mod.rs:1259-1298` (`pick_preferred_stream`) — returns `ResolvedAudioStream` and panics on `candidates[0]` if `candidates` is empty (`line 1297`); zero tests.
- `src-tauri/src/plugins/discord.rs:198-207` (`pad_discord_text`):
```rust
fn pad_discord_text(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() < 2 {
        format!("{trimmed}{HANGUL_FILLER}")
    } else if trimmed.len() > 128 {
        trimmed.chars().take(125).collect::<String>() + "..."
    } else {
        trimmed.to_string()
    }
}
```
  Note: checking `trimmed.chars().count() > 128` (instead of byte `len()`) avoids needlessly truncating 50-character UTF-8 titles while keeping output `<= 128` chars.
- `src/stores/appStore.ts:96-381` — Zustand store interacting with `@tauri-apps/api/event` (`listen`) and `@/lib/tauri` (`bragiApi`).
- Repo conventions:
  - Rust unit tests live in `#[cfg(test)] mod tests` at the bottom of each file — see `src-tauri/src/plugins/do_not_track.rs:162-204`.
  - TypeScript strict mode (`noUnusedLocals`, `noUnusedParameters`) is enabled in `tsconfig.json`.

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Rust tests | `cargo test --manifest-path src-tauri/Cargo.toml` | exit 0, all pass, 0 warnings |
| Install Vitest | `pnpm add -D vitest` | exit 0 |
| Frontend tests | `pnpm test` | exit 0, all pass |
| Typecheck | `pnpm typecheck` | exit 0, no errors |

## Scope

**In scope** (the only files you should modify or create):
- `src-tauri/src/audio/engine.rs` (tests only)
- `src-tauri/src/audio/stream_source.rs` (tests only)
- `src-tauri/src/ytm/mod.rs` (fix `pick_preferred_stream` empty-slice return or guard + add tests)
- `src-tauri/src/plugins/discord.rs` (fix `pad_discord_text` char-count check + add tests)
- `package.json` (add `vitest` devDependency and `"test": "vitest run"` script)
- `pnpm-lock.yaml` (updated by `pnpm add -D vitest`)
- `vitest.config.ts` (create — standalone config without `retouche()` Vite plugin so tests stay fast and isolated)
- `src/stores/appStore.test.ts` (create)
- `src/lib/tauri.test.ts` (create)

**Out of scope** (do NOT touch):
- `src/stores/appStore.ts` runtime logic — Plans 004 and 005 modify it; this plan characterizes current behavior and builds the harness.
- `src-tauri/src/audio/engine.rs` runtime loop — Plans 004 and 006 modify it.
- `src-tauri/src/commands.rs` — Plan 005 modifies it.

## Git workflow

- Branch: `advisor/003-add-runtime-rust-and-vitest-tests`
- Commit style: conventional commits (e.g., `test: add rust runtime characterization tests and vitest harness`)
- Do NOT push or open a PR unless instructed.

## Steps

### Step 1: Add Rust unit tests for `audio/engine.rs`, `ytm/mod.rs`, and `plugins/discord.rs`

1. In `src-tauri/src/audio/engine.rs`, add `#[cfg(test)] mod tests`:
   - `secs_to_time_clamps_negative_and_splits_nanos`: verify `secs_to_time(-5.0)` gives `0` seconds / `0` nanos, and `secs_to_time(12.5)` gives `12` seconds / `500_000_000` nanos.
   - `convert_and_resample_mono_to_stereo_duplicates_channel`: pass `[0.25, -0.5]`, `src_channels=1`, `48000 -> 48000`; assert `[0.25, 0.25, -0.5, -0.5]`.
   - `convert_and_resample_44100_to_48000_preserves_length_ratio`: pass 441 stereo frames (`882` floats), assert output frame count is within `478..=482` and all values finite.
2. In `src-tauri/src/ytm/mod.rs`:
   - Keep `pick_preferred_stream` safe by returning `Option<ResolvedAudioStream>` (update caller at `ytm/mod.rs:1254` to `.ok_or_else(...)`) so empty slices can never panic.
   - Add tests in `mod tests`: `pick_preferred_stream_respects_codec_and_quality_tiers` (test `Best`, `High`, `Medium`, `Low`, `CodecPreference::Opus`, `CodecPreference::Aac`, codec fallback when preferred codec absent, and empty slice returning `None`).
3. In `src-tauri/src/plugins/discord.rs`:
   - Change `else if trimmed.len() > 128` (`line 202`) to `else if trimmed.chars().count() > 128`.
   - Add `#[cfg(test)] mod tests`: `pad_discord_text_handles_short_ascii_and_multibyte_utf8` — verify 1-char string gets `HANGUL_FILLER`, 60-char CJK string (>128 bytes, <128 chars) is NOT truncated, and 140-char string is truncated to 128 chars ending in `"..."`.

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml` → exits 0 with 0 warnings.

### Step 2: Add loopback HTTP integration tests for `HttpRangeMediaSource`

In `src-tauri/src/audio/stream_source.rs`, add `#[cfg(test)] mod tests`:
- Spin up an ephemeral `tokio::net::TcpListener::bind("127.0.0.1:0")` inside a test Tokio runtime serving a deterministic synthetic byte buffer (`1.2 MB`, spanning 3 chunks of `512 KB`) that parses `Range: bytes=start-end` and responds with `206 Partial Content` + `Content-Range: bytes start-end/total`.
- Test:
  1. `opens_reads_across_chunk_boundary_and_seeks`: read bytes across `512 KB` boundary, `SeekFrom::Start(600_000)`, `SeekFrom::End(-16)`, `SeekFrom::Current(-4)`, and assert exact byte equality with the synthetic buffer.
  2. `rejects_negative_seek`: assert `SeekFrom::Current(-1)` at pos 0 returns `Err(ErrorKind::InvalidInput)`.
  3. `handles_http_error_status`: server returns `403 Forbidden`; assert `HttpRangeMediaSource::open` returns `Err`.

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml stream_source::tests` → exits 0 in <2 seconds.

### Step 3: Install Vitest and create `vitest.config.ts`

1. Run `pnpm add -D vitest`.
2. Add `"test": "vitest run"` and `"test:watch": "vitest"` to `package.json` `scripts`.
3. Create `vitest.config.ts` (do NOT include `retouche()` plugin so tests run in pure Node environment without React/DOM overhead unless needed):
```ts
import path from 'node:path';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  resolve: {
    alias: {
      '@': path.resolve(__dirname, './src'),
    },
  },
  test: {
    environment: 'node',
    globals: false,
  },
});
```

**Verify**: `pnpm test` → runs Vitest cleanly (before adding test files, confirm config loads cleanly).

### Step 4: Add frontend unit tests (`src/lib/tauri.test.ts` and `src/stores/appStore.test.ts`)

1. Create `src/lib/tauri.test.ts`:
   - Test `formatTime` on `0`, `-5`, `NaN`, `Infinity`, `65`, `3661`.
2. Create `src/stores/appStore.test.ts`:
   - Mock `@tauri-apps/api/event` (`listen` returning an `unlisten` spy and capturing event handlers by event name) and mock `@/lib/tauri` (`bragiApi` methods with `vi.fn()`).
   - Provide minimal `globalThis.document = { documentElement: { dataset: {} } }` stub for `init()` / `updateConfig()`.
   - Test:
     - `playNext` advances `queue_index` sequentially, wraps to `0` when `repeat_mode === 'all'`, stops at end when `repeat_mode === 'off'`, and never picks the same index when `shuffle === true` on a 2-track queue.
     - `playPrev` seeks to `0` when `position_secs > 3.5`, otherwise moves to `queue_index - 1`.
     - `cycleRepeat` cycles `'off' -> 'all' -> 'one' -> 'off'`.
     - `loadLyrics` ignores a stale track response if `current_track` changed while the lyrics promise was pending.

**Verify**: `pnpm test && pnpm typecheck` → both exit 0 with all tests passing.

## Test plan

- **Rust**: 7 new tests across `audio/engine.rs` (3), `ytm/mod.rs` (1 comprehensive multi-case), `plugins/discord.rs` (1), and `audio/stream_source.rs` (3).
- **Frontend**: 2 test files (`src/lib/tauri.test.ts`, `src/stores/appStore.test.ts`) covering `formatTime` and `useAppStore` playback/queue/lyrics state transitions.
- **Verification**: `cargo test --manifest-path src-tauri/Cargo.toml && pnpm test && pnpm typecheck` → all exit 0.

## Done criteria

- [ ] `cargo test --manifest-path src-tauri/Cargo.toml` exits 0 with 0 warnings; all new Rust runtime tests pass.
- [ ] `pnpm test` exits 0; `src/lib/tauri.test.ts` and `src/stores/appStore.test.ts` exist and pass.
- [ ] `pnpm typecheck` exits 0 (ensure `tsconfig.json` compiles cleanly with test files included).
- [ ] No files outside the In scope list are modified (`git status`).

## STOP conditions

Stop and report back (do not improvise) if:
- `pnpm add -D vitest` fails due to network/registry unavailability or peer dependency conflicts with Vite 6.
- `tsconfig.json` fails `tsc --noEmit` on Vitest types because `vitest` imports are incompatible with `"moduleResolution": "bundler"` — report the exact error.
- Any `stream_source` test requires external internet access (must use `127.0.0.1:0` loopback only).

## Maintenance notes

- Plans 004, 005, and 006 will extend `src/stores/appStore.test.ts`, `src-tauri/src/audio/engine.rs` tests, and `src-tauri/src/plugins/discord.rs` tests created here.
- Note that `pnpm-workspace.yaml` controls `allowBuilds` under pnpm 12; if `vitest` adds native optional packages, verify `pnpm install` does not print ignored build warnings.
