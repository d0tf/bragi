# Plan 006: Prevent audio engine I/O stalls and remove blocking 12.5 Hz Discord IPC calls

> **Executor instructions**: Follow this plan step by step. Run every
> verification command and confirm the expected result before moving to the
> next step. If anything in the "STOP conditions" section occurs, stop and
> report — do not improvise. When done, update the status row for this plan
> in `plans/README.md` — unless a reviewer dispatched you and told you they
> maintain the index.
>
> **Drift check (run first)**: `git diff --stat <planned-at SHA>..HEAD -- src-tauri/src/lib.rs src-tauri/src/audio/engine.rs src-tauri/src/audio/stream_source.rs src-tauri/src/plugins/discord.rs`
> (If this repository was initialized after this plan was written, compare the
> "Current state" excerpts below directly against the live files before
> proceeding; on a mismatch, treat it as a STOP condition.)

## Status

- **Priority**: P2
- **Effort**: M
- **Risk**: MED
- **Depends on**: plans/003-add-runtime-rust-and-vitest-tests.md, plans/004-fix-repeat-one-and-eof-replay.md
- **Category**: bug
- **Planned at**: commit `uninitialized (no git repo)`, 2026-11-28

## Why this matters

Three reliability defects currently affect long-running playback sessions:
1. In `audio/engine.rs:516-524`, all non-`UnexpectedEof` decoder/IO errors fall into `Err(_) => {}`, so a dropped network connection or expired YouTube stream URL loops every 8 ms indefinitely without emitting `AudioEvent::Error` or stopping.
2. In `lib.rs:63-66` and `stream_source.rs:96-102`, the shared `reqwest::Client` has no connect/read timeout, and `fetch_range` executes `runtime.block_on(...)` synchronously on the single `bragi-audio-engine` thread — a single stalled CDN socket permanently freezes `Pause`, `Stop`, `Load`, and `SetVolume`.
3. In `lib.rs:119-121` and `plugins/discord.rs:130-132`, the 80 ms UI position tick (~12.5 Hz) dispatches `DiscordCommand::UpdateTrack`, and when Discord RPC is enabled while Discord is closed, `discord.rs:131` bypasses the 5-second `RECONNECT_BACKOFF` timer and calls synchronous blocking `ipc.connect()` 12.5 times per second directly on a Tokio async worker thread.

## Current state

- `src-tauri/src/lib.rs:63-66`:
```rust
            let http = reqwest::Client::builder()
                .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36")
                .build()
                .expect("failed to build HTTP client");
```
- `src-tauri/src/lib.rs:119-121`:
```rust
                            if let Some(track) = track_opt {
                                st.discord.update_track(track, is_playing, position_secs, dur_final);
                            }
```
- `src-tauri/src/audio/engine.rs:516-524`:
```rust
                    Err(symphonia::core::errors::Error::IoError(ref e))
                        if e.kind() == std::io::ErrorKind::UnexpectedEof =>
                    {
                        dec.eof_reached = true;
                    }
                    Err(_) => {
                        // Skip corrupt packet and continue
                    }
```
- `src-tauri/src/audio/stream_source.rs:96-102`:
```rust
    runtime.block_on(async move {
        let resp = client
            .get(&url)
            .header(RANGE, range_header)
            .send()
            .await
```
- `src-tauri/src/plugins/discord.rs:130-139`:
```rust
                        if !connected {
                            try_connect(&cfg, &mut client, &mut connected, &mut active_client_id);
                        }
                        if connected && (changed || last_sent.elapsed() >= PROGRESS_THROTTLE) {
                            if !send_presence(&mut client, &cfg, &track, is_playing, position_secs, duration_secs) {
                                disconnect(&mut client, &mut connected);
                            } else {
                                last_sent = Instant::now();
                            }
                        }
```

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Rust tests | `cargo test --manifest-path src-tauri/Cargo.toml` | exit 0, all pass, 0 warnings |
| Targeted tests | `cargo test --manifest-path src-tauri/Cargo.toml stream_source` | exit 0, all pass |
| Targeted tests | `cargo test --manifest-path src-tauri/Cargo.toml discord` | exit 0, all pass |

## Scope

**In scope** (the only files you should modify):
- `src-tauri/src/lib.rs`
- `src-tauri/src/audio/stream_source.rs`
- `src-tauri/src/audio/engine.rs`
- `src-tauri/src/plugins/discord.rs`

**Out of scope** (do NOT touch):
- `src-tauri/src/commands.rs` — already sends Discord updates on explicit `play_track`, `toggle_play_pause`, and `seek_to`.
- `src-tauri/src/ytm/mod.rs` — do not change stream resolution logic.
- Frontend files (`src/**`) — existing `player.error_message` banner in `src/App.tsx:34-38` already displays `AudioEvent::Error`.

## Git workflow

- Branch: `advisor/006-harden-audio-io-errors-and-discord-ipc`
- Commit style: conventional commits (e.g., `fix(reliability): bound audio range timeouts/retries and throttle discord ipc`)
- Do NOT push or open a PR unless instructed.

## Steps

### Step 1: Add HTTP connect/read timeouts in `lib.rs` and per-range timeout in `stream_source.rs`

1. In `src-tauri/src/lib.rs:63-66`, configure sensible timeouts on `reqwest::Client::builder()`:
   - `.connect_timeout(std::time::Duration::from_secs(10))`
   - `.timeout(std::time::Duration::from_secs(20))`
2. In `src-tauri/src/audio/stream_source.rs:96-102`, also apply `.timeout(std::time::Duration::from_secs(12))` directly on the range `GET` request so individual 512 KB range chunks fail fast even if a caller passes a custom `reqwest::Client` without a default timeout (such as in tests).

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml stream_source::tests` → exits 0.

### Step 2: Fail cleanly on persistent I/O or decode errors in `audio/engine.rs`

1. Add `consecutive_errors: u32` to `ActiveDecoder` (initialized to `0`, reset to `0` on every `Ok(Some(_))` packet or `Seek`).
2. Define constants:
   - `const MAX_CONSECUTIVE_IO_ERRORS: u32 = 3;`
   - `const MAX_CONSECUTIVE_DECODE_ERRORS: u32 = 16;`
3. In the `dec.format.next_packet()` match (`engine.rs:495-524`):
   - On `Ok(Some(packet))`: reset `dec.consecutive_errors = 0;` (keep existing decode logic).
   - On `Err(symphonia::core::errors::Error::IoError(ref e))` where `e.kind() != std::io::ErrorKind::UnexpectedEof`:
     - Increment `dec.consecutive_errors += 1;`.
     - If `dec.consecutive_errors >= MAX_CONSECUTIVE_IO_ERRORS`:
       - Set `pipe.is_playing.store(false, Ordering::Relaxed);`
       - Set `active = None;` (do not retry broken stream indefinitely)
       - Emit `event_cb(AudioEvent::Error(format!("Audio stream interrupted: {e}")));`
       - `continue;`
   - On any other `Err(e)`:
     - Increment `dec.consecutive_errors += 1;`.
     - If `dec.consecutive_errors >= MAX_CONSECUTIVE_DECODE_ERRORS`:
       - Stop playback, set `active = None;`, emit `AudioEvent::Error(format!("Audio decode failed: {e}"))`, and `continue;`.
4. Extract a pure helper `fn should_abort_on_error(is_io_error: bool, consecutive_errors: u32) -> bool` for unit testing.

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml` → exits 0 with 0 warnings.

### Step 3: Stop blocking Discord IPC flood at 12.5 Hz

1. In `src-tauri/src/plugins/discord.rs`:
   - Track `last_connect_attempt: Option<Instant>` inside `run_discord_worker`.
   - Extract a pure helper `fn can_attempt_connect(last_attempt: Option<Instant>, now: Instant, backoff: Duration) -> bool`.
   - In `DiscordCommand::UpdateTrack` (`discord.rs:130-132`): **only** call `try_connect` if `can_attempt_connect(last_connect_attempt, Instant::now(), RECONNECT_BACKOFF)` is `true` (updating `last_connect_attempt = Some(Instant::now())`), instead of on every tick!
   - Also wrap blocking `DiscordIpcClient` connection/send calls or run the Discord worker on a dedicated `std::thread::Builder::new().name("bragi-discord-rpc".into())` (using `std::sync::mpsc::Receiver::recv_timeout(RECONNECT_BACKOFF)` instead of `tokio::spawn`) so synchronous Windows named-pipe I/O **never** blocks Tokio async worker threads.
     - Verify `DiscordHandle` public API (`spawn`, `update_config`, `update_track`, `clear`) remains 100% identical so `lib.rs`, `commands.rs`, and `platform/windows.rs` require no signature changes.
2. In `src-tauri/src/lib.rs:119-121`:
   - Remove the unconditional `st.discord.update_track(...)` call from the 80 ms `AudioEvent::Position` arm — `commands.rs` already notifies Discord on `play_track`, `toggle_play_pause`, and `seek_to`, and the Discord worker already computes live progress timestamps from `start`/`end` epoch seconds! (If you want periodic drift refresh, throttle it to at most once every 15 seconds via a `last_discord_tick` `Instant` in the callback.)

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml` → exits 0 with 0 warnings.

### Step 4: Add unit tests for error thresholds, range timeout, and Discord reconnect backoff

Add unit tests in `audio/engine.rs`, `audio/stream_source.rs`, and `plugins/discord.rs`.

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml` → exits 0 with all new tests passing.

## Test plan

1. In `src-tauri/src/audio/engine.rs` (`mod tests`):
   - `error_abort_threshold_separates_io_and_corrupt_packets` — assert `should_abort_on_error(true, 2) == false`, `should_abort_on_error(true, 3) == true`, `should_abort_on_error(false, 15) == false`, `should_abort_on_error(false, 16) == true`.
2. In `src-tauri/src/plugins/discord.rs` (`mod tests`):
   - `reconnect_backoff_throttles_repeated_connect_attempts` — assert `can_attempt_connect(None, t0, 5s) == true`, `can_attempt_connect(Some(t0), t0 + 80ms, 5s) == false`, and `can_attempt_connect(Some(t0), t0 + 5s, 5s) == true`.
3. In `src-tauri/src/audio/stream_source.rs` (`mod tests`):
   - Confirm all existing loopback range tests still pass with the per-request timeout enabled.

**Verification**: `cargo test --manifest-path src-tauri/Cargo.toml` → exits 0 with 0 warnings.

## Done criteria

- [ ] `cargo test --manifest-path src-tauri/Cargo.toml` exits 0 with 0 warnings; all new engine/discord tests pass.
- [ ] `src-tauri/src/lib.rs` configures `connect_timeout` and `timeout` on `reqwest::Client::builder()`.
- [ ] `src-tauri/src/audio/engine.rs` no longer has an unconditional empty `Err(_) => {}` catch-all in the packet decode loop.
- [ ] `src-tauri/src/plugins/discord.rs` enforces `RECONNECT_BACKOFF` on every connect attempt and runs blocking IPC off Tokio async worker threads.
- [ ] No files outside the In scope list are modified (`git status`).

## STOP conditions

Stop and report back (do not improvise) if:
- Plans 003 or 004 have not landed yet (this plan depends on Plan 004's `engine.rs` EOF changes to avoid conflicting edits).
- Moving `run_discord_worker` to `std::thread` causes a compilation issue with `DiscordHandle::spawn` in `src-tauri/src/lib.rs:74-77` — check that `DiscordHandle::spawn` no longer needs `rt_handle.enter()` (removing the unused guard in `lib.rs` is in scope).
- A verification command fails twice after a reasonable fix attempt.

## Maintenance notes

- If you later add automatic stream URL refresh when a YouTube CDN URL expires mid-song (after ~6 hours paused), hook it into the `AudioEvent::Error` handler for `Audio stream interrupted` rather than silently retrying the expired URL inside `engine.rs`.
- Review `reqwest` timeout (`20s`) if any future command downloads large files (e.g., offline caching) on the shared `AppState::http` client; large downloads should use a dedicated client or override per-request timeout.
