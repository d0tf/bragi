# Plan 005: Add async generation guards to playback, quality switching, and OAuth polling

> **Executor instructions**: Follow this plan step by step. Run every
> verification command and confirm the expected result before moving to the
> next step. If anything in the "STOP conditions" section occurs, stop and
> report — do not improvise. When done, update the status row for this plan
> in `plans/README.md` — unless a reviewer dispatched you and told you they
> maintain the index.
>
> **Drift check (run first)**: `git diff --stat <planned-at SHA>..HEAD -- src-tauri/src/state.rs src-tauri/src/lib.rs src-tauri/src/commands.rs src-tauri/src/auth/mod.rs src/components/AuthModal.tsx`
> (If this repository was initialized after this plan was written, compare the
> "Current state" excerpts below directly against the live files before
> proceeding; on a mismatch, treat it as a STOP condition.)

## Status

- **Priority**: P1
- **Effort**: S
- **Risk**: LOW
- **Depends on**: plans/003-add-runtime-rust-and-vitest-tests.md
- **Category**: bug
- **Planned at**: commit `16fb934`, 2026-11-28

## Why this matters

Several async Tauri commands mutate shared state after awaiting network calls without verifying whether a newer user action superseded them:
1. In `commands.rs:242-359`, clicking Track A then quickly clicking Track B lets Track A's slower `resolve_audio_streams` overwrite `active_stream`, `sponsor_segments`, send `AudioCommand::Load` for Track A, or write `is_playing = false` / `error_message` on top of Track B.
2. In `commands.rs:461-501`, `switch_audio_quality` has the same stale-track overwrite race and silently swallows `resolve_audio_streams` errors while keeping the newly persisted quality setting.
3. In `auth/mod.rs:273-299` + `AuthModal.tsx:22-38`, cancelling a login while `poll_login_once` is awaiting network I/O allows the in-flight poll to re-insert the cancelled `OauthDeviceCode` (or complete login after cancellation), and `AuthModal` mutates React state after unmount/cancel.

Adding monotonic `AtomicU64` generation counters eliminates all three races cleanly. (Note: `src-tauri/Cargo.toml` uses Rust `edition = "2024"`, where `gen` is a reserved keyword — name the variable `generation`, never `gen`.)

## Current state

- `src-tauri/src/state.rs:14-29` — `AppState` holds `player_state`, `config`, `audio`, etc., with no playback generation counter.
- `src-tauri/src/commands.rs:242-359` (`play_track`):
  - Sets `ps.current_track = Some(track.clone())`, awaits `tokio::join!(resolve_audio_streams, fetch_segments)`, then unconditionally updates `ps` and sends `AudioCommand::Load`.
- `src-tauri/src/commands.rs:461-501` (`switch_audio_quality`):
  - Reads `(track_opt, pos, was_playing)`, awaits `resolve_audio_streams`, ignores `Err` via `if let Ok(...)`, and sends `AudioCommand::Load` without verifying the track hasn't changed.
- `src-tauri/src/auth/mod.rs:214-218` and `273-299`:
```rust
pub struct AuthManager {
    pending_code: Arc<Mutex<Option<OauthDeviceCode>>>,
    state: Arc<Mutex<AuthState>>,
    fallback_file: PathBuf,
}
...
    pub async fn poll_login_once(...) -> Result<Option<AuthState>, String> {
        let code_opt = self.pending_code.lock().await.take();
        let Some(code) = code_opt else { return Ok(None); };
        match rp.user_auth_login(&code).await {
            Ok(true) => { ... }
            Ok(false) => {
                *self.pending_code.lock().await = Some(code);
                Ok(None)
            }
            Err(e) => Err(...),
        }
    }
```
- `src/components/AuthModal.tsx:19-39`:
  - `setInterval(async () => { ... const result = await bragiApi.pollBrowserLogin(); ... })` does not prevent overlapping polls and does not check `if (cancelled) return;` after the `await`.

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Rust tests | `cargo test --manifest-path src-tauri/Cargo.toml` | exit 0, all pass, 0 warnings |
| Frontend tests | `pnpm test` | exit 0, all pass |
| Typecheck | `pnpm typecheck` | exit 0, no errors |

## Scope

**In scope** (the only files you should modify):
- `src-tauri/src/state.rs`
- `src-tauri/src/lib.rs` (initialize `playback_generation` field on `AppState`)
- `src-tauri/src/commands.rs`
- `src-tauri/src/auth/mod.rs`
- `src/components/AuthModal.tsx`

**Out of scope** (do NOT touch):
- `src-tauri/src/audio/engine.rs` — handled by Plans 004 & 006.
- `src-tauri/src/ytm/mod.rs` — no changes needed.
- `src/stores/appStore.ts` — already guards `loadLyrics` staleness at line 356.

## Git workflow

- Branch: `advisor/005-add-async-generation-guards`
- Commit style: conventional commits (e.g., `fix(concurrency): guard async playback and auth polling with generation counters`)
- Do NOT push or open a PR unless instructed.

## Steps

### Step 1: Add `playback_generation: AtomicU64` to `AppState` and guard `play_track` & `switch_audio_quality`

1. In `src-tauri/src/state.rs`:
   - Add `pub playback_generation: std::sync::atomic::AtomicU64` (or a small `PlaybackGeneration` newtype wrapping `AtomicU64`) to `AppState`.
   - Add helper methods (using `generation: u64`, NOT `gen`, because Rust 2024 reserves `gen`):
     - `pub fn next_playback_generation(&self) -> u64` (`fetch_add(1, Ordering::SeqCst) + 1`)
     - `pub fn current_playback_generation(&self) -> u64` (`load(Ordering::SeqCst)`)
     - `pub fn is_playback_generation_current(&self, generation: u64) -> bool`
2. In `src-tauri/src/lib.rs:152-167`, initialize `playback_generation`.
3. In `src-tauri/src/commands.rs` `play_track`:
   - Call `let generation = state.next_playback_generation();` at the very start of `play_track`.
   - Immediately after `tokio::join!(resolve_audio_streams, fetch_segments)` finishes (before `match stream_res`):
     ```rust
     if !state.is_playback_generation_current(generation) {
         return Ok(state.player_state.lock().clone());
     }
     ```
   - Also check `st.is_playback_generation_current(generation)` inside the background radio `tokio::spawn` before appending related tracks.
4. In `src-tauri/src/commands.rs` `switch_audio_quality`:
   - Capture `let generation = state.current_playback_generation();` before awaiting `resolve_audio_streams`.
   - After `resolve_audio_streams` completes, check `if !state.is_playback_generation_current(generation) { return Ok(state.player_state.lock().clone()); }`.
   - Capture the latest live position (`let live_pos = state.player_state.lock().position_secs;`) right before sending `AudioCommand::Load` so the track doesn't jump backwards by the network resolution latency.
   - On `Err(err)` from `resolve_audio_streams`, return `Err(format!("Saved quality preference, but stream reload failed: {err}"))` instead of silently swallowing the error.

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml` → exits 0 with 0 warnings.

### Step 2: Guard `AuthManager` polling against cancellation races and fix `AuthModal` poll overlap

1. In `src-tauri/src/auth/mod.rs`:
   - Add `login_generation: Arc<std::sync::atomic::AtomicU64>` to `AuthManager` (initialized to `0`).
   - Increment `login_generation` (`fetch_add(1, Ordering::SeqCst)`) in `begin_default_browser_login`, `cancel_pending_login`, and `logout`.
   - In `poll_login_once`:
     - Read `let generation = self.login_generation.load(Ordering::SeqCst);` BEFORE calling `self.pending_code.lock().await.take()`.
     - After `rp.user_auth_login(&code).await` returns:
       - If `self.login_generation.load(Ordering::SeqCst) != generation`, discard the result (do NOT re-insert `code`, do NOT overwrite `self.state`) and return `Ok(None)`.
       - Note: if `Ok(true)` arrived after cancellation, also call `let _ = rp.user_auth_logout().await;` so no orphaned token remains cached.
2. In `src/components/AuthModal.tsx:19-39`:
   - Replace overlapping `setInterval(async ...)` with a chained `setTimeout` (or an `inFlight` ref guard) AND check `if (cancelled) return;` immediately after `await bragiApi.pollBrowserLogin()` before calling `setPrompt`, `setOpen`, or `setError`.

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml && pnpm typecheck && pnpm test` → all exit 0.

### Step 3: Add unit tests for generation guards

Add unit tests verifying generation invalidation behavior in both `state.rs` (or `commands.rs`) and `auth/mod.rs`.

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml && pnpm test && pnpm typecheck` → all exit 0.

## Test plan

1. In `src-tauri/src/auth/mod.rs` (`mod tests`):
   - `cancel_pending_login_advances_generation_and_clears_code` — create an `AuthManager`, record initial generation, call `cancel_pending_login().await`, assert generation incremented and `poll_login_once` returns `Ok(None)` when no code is pending.
2. In `src-tauri/src/state.rs` (`#[cfg(test)] mod tests`):
   - Add a small focused test (or helper struct `PlaybackGeneration`) asserting `next()` returns strictly monotonic IDs and `is_current(old)` returns `false` once `next()` is called again.

**Verification**: `cargo test --manifest-path src-tauri/Cargo.toml && pnpm test && pnpm typecheck` → all exit 0.

## Done criteria

- [ ] `cargo test --manifest-path src-tauri/Cargo.toml` exits 0 with 0 warnings; new generation tests pass.
- [ ] `pnpm typecheck && pnpm test` exit 0.
- [ ] `commands.rs` checks `is_playback_generation_current` after every `resolve_audio_streams` await in both `play_track` and `switch_audio_quality`.
- [ ] `AuthModal.tsx` checks `if (cancelled) return;` after `await bragiApi.pollBrowserLogin()` and prevents overlapping polls.
- [ ] No files outside the In scope list are modified (`git status`).

## STOP conditions

Stop and report back (do not improvise) if:
- `commands.rs:236-353` or `auth/mod.rs:110-136` does not match the excerpts in "Current state".
- `state.rs` tests require constructing a full Tauri `AppHandle` (extract a pure `PlaybackGeneration` helper struct instead of mocking `AppHandle`).
- A verification command fails twice after a reasonable fix attempt.

## Maintenance notes

- Any future async command that triggers audio loading (e.g., `play_from_url` or fallback retry) MUST call `state.next_playback_generation()` and validate `is_playback_generation_current(gen)` after every `.await`.
- Notice `state.current_streams` (`state.rs:26`) is still unused; refactoring quality switching to reuse cached streams (instead of re-querying YouTube) is intentionally deferred to keep this plan minimal and low-risk.
