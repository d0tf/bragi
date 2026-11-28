# Plan 004: Fix Repeat-One and end-of-track replay in the audio engine and player store

> **Executor instructions**: Follow this plan step by step. Run every
> verification command and confirm the expected result before moving to the
> next step. If anything in the "STOP conditions" section occurs, stop and
> report — do not improvise. When done, update the status row for this plan
> in `plans/README.md` — unless a reviewer dispatched you and told you they
> maintain the index.
>
> **Drift check (run first)**: `git diff --stat <planned-at SHA>..HEAD -- src-tauri/src/audio/engine.rs src/stores/appStore.ts src/stores/appStore.test.ts`
> (If this repository was initialized after this plan was written, compare the
> "Current state" excerpts below directly against the live files before
> proceeding; on a mismatch, treat it as a STOP condition.)

## Status

- **Priority**: P1
- **Effort**: S
- **Risk**: LOW
- **Depends on**: plans/003-add-runtime-rust-and-vitest-tests.md
- **Category**: bug
- **Planned at**: commit `uninitialized (no git repo)`, 2026-11-28

## Why this matters

When a track finishes playing, `audio/engine.rs:570` sets `active = None`, discarding the Symphonia format reader and decoder before emitting `AudioEvent::TrackEnded`. When the user has Repeat One enabled (`repeat_mode === 'one'`), `appStore.ts:191-192` responds to `player:ended` by calling `seekTo(0).then(() => togglePlayPause())`. Because `active` is `None`, `AudioCommand::Seek(0.0)` is silently dropped and `AudioCommand::Play` flips `is_playing = true` with no decoder attached — locking the UI in a silent "Playing" state at `0:00`. The same dead-end occurs if the user clicks Play or Seek after the last track of a queue ends (`repeat_mode === 'off'`).

## Current state

- `src-tauri/src/audio/engine.rs:405-445`:
```rust
                AudioCommand::Play => {
                    pipe.is_playing.store(true, Ordering::Relaxed);
                }
                AudioCommand::Pause => {
                    pipe.is_playing.store(false, Ordering::Relaxed);
                }
                AudioCommand::Stop => {
                    pipe.is_playing.store(false, Ordering::Relaxed);
                    pipe.pcm_queue.lock().clear();
                    pipe.samples_played.store(0, Ordering::Relaxed);
                    active = None;
                }
                AudioCommand::Seek(secs) => {
                    if let Some(dec) = active.as_mut() {
                        let clamped = secs.max(0.0);
                        let seek_time = secs_to_time(clamped);
                        if dec
                            .format
                            .seek(
                                SeekMode::Coarse,
                                SeekTo::Time {
                                    time: seek_time,
                                    track_id: Some(dec.track_id),
                                },
                            )
                            .is_ok()
                        {
                            dec.decoder.reset();
                            dec.base_position_secs = clamped;
                            dec.eof_reached = false;
                            pipe.pcm_queue.lock().clear();
                            pipe.samples_played.store(0, Ordering::Relaxed);
                            event_cb(AudioEvent::Position {
                                position_secs: clamped,
                                duration_secs: dec.duration_secs,
                                is_playing: pipe.is_playing.load(Ordering::Relaxed),
                                is_buffering: false,
                            });
                        }
                    }
                }
```
- `src-tauri/src/audio/engine.rs:567-573`:
```rust
            // Check end-of-track
            if dec.eof_reached && pipe.pcm_queue.lock().len() < 64 {
                pipe.is_playing.store(false, Ordering::Relaxed);
                active = None;
                event_cb(AudioEvent::TrackEnded);
                continue;
            }
```
- `src/stores/appStore.ts:189-196`:
```ts
    await listen<void>('player:ended', () => {
      const { player } = get();
      if (player.repeat_mode === 'one' && player.current_track) {
        void get().seekTo(0).then(() => get().togglePlayPause());
      } else {
        void get().playNext();
      }
    });
```
- `src-tauri/src/lib.rs:123-126` sets `st.player_state.lock().is_playing = false` before emitting `player:ended`, so on the backend `is_playing` is already `false`, while on the frontend `player.is_playing` might still be `true` until the next state snapshot arrives (making `togglePlayPause()` race-prone as well).

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Rust tests | `cargo test --manifest-path src-tauri/Cargo.toml` | exit 0, all pass, 0 warnings |
| Frontend tests | `pnpm test` | exit 0, all pass |
| Typecheck | `pnpm typecheck` | exit 0, no errors |

## Scope

**In scope** (the only files you should modify):
- `src-tauri/src/audio/engine.rs`
- `src-tauri/src/lib.rs`
- `src/stores/appStore.ts`
- `src/stores/appStore.test.ts`

**Out of scope** (do NOT touch):
- `src-tauri/src/commands.rs` — Plan 005 handles command race guards.
- `src-tauri/src/audio/stream_source.rs` — Plan 006 handles HTTP range timeouts.
- `src/components/PlayerBar.tsx` — UI already delegates to `seekTo` and `togglePlayPause`.

## Git workflow

- Branch: `advisor/004-fix-repeat-one-and-eof-replay`
- Commit style: conventional commits (e.g., `fix(audio): preserve decoder at EOF for repeat-one and replay`)
- Do NOT push or open a PR unless instructed.

## Steps

### Step 1: Keep `ActiveDecoder` parked at EOF in `src-tauri/src/audio/engine.rs`

1. Add a `ended_emitted: bool` field to `ActiveDecoder` (initialized to `false` on `AudioCommand::Load`, and reset to `false` whenever `Seek`, `UndoSponsorSkip`, or `Play`-from-EOF rewinds the decoder).
2. In the end-of-track check (`engine.rs:568-573`):
   - Trigger only when `dec.eof_reached && !dec.ended_emitted && pipe.pcm_queue.lock().len() < 64`.
   - Set `dec.ended_emitted = true;` and `pipe.is_playing.store(false, Ordering::Relaxed);` — **do NOT set `active = None;`**.
   - Emit `AudioEvent::TrackEnded`.
   - When `dec.ended_emitted` is `true`, skip the decode step, SponsorBlock check, and periodic `Position` tick so the idle parked decoder consumes no CPU/events until the user sends `Play`, `Seek`, `Load`, or `Stop`.
3. In `AudioCommand::Play` (`engine.rs:405-407`):
   - If `active` is `Some(dec)` and `dec.ended_emitted` (or `dec.eof_reached && pipe.pcm_queue.lock().is_empty()`), seek `dec.format` back to `secs_to_time(0.0)`, call `dec.decoder.reset()`, set `dec.base_position_secs = 0.0`, `dec.eof_reached = false`, `dec.ended_emitted = false`, clear `pipe.pcm_queue`, reset `pipe.samples_played` to `0`, and clear `ignored_sponsor_uuids`, before setting `pipe.is_playing.store(true, Ordering::Relaxed)`.
   - If seeking to 0 fails (e.g., non-seekable container), emit `AudioEvent::Error(...)` instead of silently setting `is_playing = true`.
4. In `AudioCommand::Seek(secs)` (`engine.rs:417-445`):
   - Reset `dec.ended_emitted = false;` alongside `dec.eof_reached = false;`.
5. Extract the pure EOF transition decision helper (e.g., `fn should_emit_track_ended(eof_reached: bool, ended_emitted: bool, queued_samples: usize) -> bool`) so it is directly unit-tested.

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml` → exits 0 with 0 warnings.

### Step 2: Emit updated `player:state` on `TrackEnded` and fix `repeat_mode === 'one'` handler

1. In `src-tauri/src/lib.rs:123-126` (`AudioEvent::TrackEnded` arm):
   - Set `ps.is_playing = false;` and `ps.is_buffering = false;` in `st.player_state`, emit `player:state` with the updated snapshot, then emit `player:ended`.
2. In `src/stores/appStore.ts:189-196`:
   - For `repeat_mode === 'one' && player.current_track`:
     ```ts
     if (player.repeat_mode === 'one' && player.current_track) {
       const { current_track, queue, queue_index } = player;
       void get()
         .seekTo(0)
         .then(async (/* seeked */) => {
           if (!get().player.is_playing) {
             await get().togglePlayPause();
           }
         })
         .catch(() => get().playTrack(current_track, queue, queue_index));
     }
     ```
   - Notice the guard `if (!get().player.is_playing)`: because `lib.rs` now emits `player:state` (`is_playing: false`) before `player:ended`, and `seekTo(0)` returns the latest `PlayerStateSnapshot` (`is_playing: false`), this guarantees `togglePlayPause()` transitions strictly `false -> true` and never accidentally pauses an already-replaying track.

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml && pnpm test && pnpm typecheck` → all exit 0.

### Step 3: Add regression tests in Rust and Vitest

Add unit tests covering the exact Repeat-One and EOF replay scenarios.

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml && pnpm test && pnpm typecheck` → all exit 0.

## Test plan

1. In `src-tauri/src/audio/engine.rs` (`mod tests`):
   - `track_ended_emits_only_once_until_rewound` — test `should_emit_track_ended` returns `true` when `eof_reached=true, ended_emitted=false, queued_samples<64`, `false` when `ended_emitted=true`, and `false` while `queued_samples >= 64`.
2. In `src/stores/appStore.test.ts` (extending Plan 003's suite):
   - `repeat_one_seeks_to_zero_and_resumes_when_paused_at_eof` — trigger captured `player:ended` listener with `repeat_mode: 'one'` and `is_playing: false`; assert `bragiApi.seekTo(0)` is called followed by `bragiApi.togglePlayPause()` exactly once.
   - `repeat_one_does_not_double_toggle_if_already_playing` — if `seekTo(0)` returns `is_playing: true`, assert `bragiApi.togglePlayPause()` is NOT called.
   - `repeat_off_advances_to_next_track_on_player_ended` — trigger `player:ended` with `repeat_mode: 'off'`, assert `playTrack` is called for `queue[1]`.

**Verification**: `cargo test --manifest-path src-tauri/Cargo.toml && pnpm test && pnpm typecheck` → all exit 0.

## Done criteria

- [ ] `cargo test --manifest-path src-tauri/Cargo.toml` exits 0 with 0 warnings.
- [ ] `pnpm test` exits 0; all 3 new `player:ended` tests in `src/stores/appStore.test.ts` pass.
- [ ] `pnpm typecheck` exits 0.
- [ ] `src-tauri/src/audio/engine.rs` no longer sets `active = None;` inside the EOF block.
- [ ] No files outside the In scope list are modified (`git status`).

## STOP conditions

Stop and report back (do not improvise) if:
- `src-tauri/src/audio/engine.rs:568-573` or `src/stores/appStore.ts:189-196` does not match the excerpts in "Current state".
- Plan 003 (`src/stores/appStore.test.ts`) has not landed yet.
- A verification command fails twice after a reasonable fix attempt.

## Maintenance notes

- Keeping `ActiveDecoder` parked at EOF retains its cached `HttpRangeMediaSource` chunks (up to ~24 MB) for the current track until `AudioCommand::Load` or `AudioCommand::Stop` replaces it — this makes instant Repeat-One replay zero-latency without re-downloading chunk 0.
- Plan 006 will also touch `src-tauri/src/audio/engine.rs` (error handling in the decode loop); execute Plan 004 before Plan 006 to avoid merge conflicts.
