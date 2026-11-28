# Plan 002: Enable WebView CSP and validate IPC, subprocess, and API query boundaries

> **Executor instructions**: Follow this plan step by step. Run every
> verification command and confirm the expected result before moving to the
> next step. If anything in the "STOP conditions" section occurs, stop and
> report — do not improvise. When done, update the status row for this plan
> in `plans/README.md` — unless a reviewer dispatched you and told you they
> maintain the index.
>
> **Drift check (run first)**: `git diff --stat <planned-at SHA>..HEAD -- src-tauri/tauri.conf.json src-tauri/src/commands.rs src-tauri/src/ytm/mod.rs src-tauri/src/plugins/sponsorblock.rs`
> (If this repository was initialized after this plan was written, compare the
> "Current state" excerpts below directly against the live files before
> proceeding; on a mismatch, treat it as a STOP condition.)

## Status

- **Priority**: P1
- **Effort**: S
- **Risk**: LOW
- **Depends on**: none
- **Category**: security
- **Planned at**: commit `uninitialized (no git repo)`, 2026-11-28

## Why this matters

Bragi currently ships with `"csp": null` in `tauri.conf.json`, removing all Content Security Policy restrictions from the desktop WebView. At the same time, `update_config` persists unvalidated `quality_changer.yt_dlp_path` (passed directly to `Command::new`) and `sponsorblock.api_url` (used verbatim in outbound HTTP requests), and `fetch_data_api_playlist_tracks` interpolates raw `playlist_id` directly into an authenticated Google API query string instead of using structured query parameters. Tightening CSP and validating all three IPC/network boundaries restores defense-in-depth with minimal blast radius.

## Current state

- `src-tauri/tauri.conf.json:28-30`:
```json
    "security": {
      "csp": null
    }
```
- `src-tauri/src/commands.rs:30-39`:
```rust
#[tauri::command]
pub fn update_config(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    new_config: AppConfig,
) -> Result<AppConfig, String> {
    let prev = state.config.lock().clone();
    *state.config.lock() = new_config.clone();
    state.persist_config();
```
- `src-tauri/src/ytm/mod.rs:398-410`:
```rust
async fn fetch_data_api_playlist_tracks(
    http: &Client,
    access_token: &str,
    playlist_id: &str,
) -> Result<Vec<TrackItem>, String> {
    let resp = http
        .get(format!(
            "{YT_DATA_API_BASE}/playlistItems?part=snippet,contentDetails&playlistId={playlist_id}&maxResults=50"
        ))
        .header("Authorization", format!("Bearer {access_token}"))
```
- `src-tauri/src/ytm/mod.rs:1268-1283`:
```rust
async fn resolve_via_yt_dlp(
    video_id: &str,
    custom_path: &str,
) -> Result<Vec<ResolvedAudioStream>, String> {
    let bin = if custom_path.trim().is_empty() {
        "yt-dlp"
    } else {
        custom_path.trim()
    };

    let url = format!("https://music.youtube.com/watch?v={video_id}");
    let output = tokio::process::Command::new(bin)
        .args(["-J", "--no-playlist", "--no-warnings", &url])
```
- `src-tauri/src/plugins/sponsorblock.rs:37-50`:
```rust
    let base = sb_cfg.api_url.trim_end_matches('/');
...
        let url = format!("{base}/api/skipSegments/{prefix}");
```
- Repo conventions:
  - Validation errors from Tauri commands return `Result<T, String>` — see `src-tauri/src/commands.rs:35, 216`.
  - URL parsing uses the `url` crate (`url::Url::parse`), already in `src-tauri/Cargo.toml:27` — see `src-tauri/src/plugins/do_not_track.rs:7, 80`.

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Rust tests | `cargo test --manifest-path src-tauri/Cargo.toml` | exit 0, all tests pass, 0 warnings |
| Frontend build | `pnpm build` | exit 0, builds `dist/` cleanly |

## Scope

**In scope** (the only files you should modify):
- `src-tauri/tauri.conf.json`
- `src-tauri/src/commands.rs`
- `src-tauri/src/ytm/mod.rs`
- `src-tauri/src/plugins/sponsorblock.rs`

**Out of scope** (do NOT touch):
- `src-tauri/capabilities/default.json` — Tauri permissions are already scoped to `"main"`.
- `src/pages/SettingsPage.tsx` — no UI layout changes required.
- `src-tauri/src/auth/mod.rs` — covered by Plan 001.

## Git workflow

- Branch: `advisor/002-harden-csp-and-input-boundaries`
- Commit style: conventional commits (e.g., `fix(security): enable webview csp and validate ipc/api inputs`)
- Do NOT push or open a PR unless instructed.

## Steps

### Step 1: Configure explicit Content Security Policy in `src-tauri/tauri.conf.json`

Replace `"csp": null` at `src-tauri/tauri.conf.json:29` with a tight CSP string that allows self-hosted bundle assets, inline styles required by dynamic seekbar/equalizer inline `style={{ ... }}` attributes, and YouTube/Google artwork CDNs only:

```json
    "security": {
      "csp": "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https://*.ytimg.com https://*.ggpht.com https://*.googleusercontent.com; font-src 'self' data:; connect-src 'self' ipc: http://ipc.localhost https://ipc.localhost; object-src 'none'; base-uri 'self'; frame-ancestors 'none'"
    }
```

Note: Tauri v2 automatically appends the Vite dev server origin in `tauri dev` mode while enforcing this policy in production builds.

**Verify**: `cargo check --manifest-path src-tauri/Cargo.toml` → exits 0 with 0 warnings (validates `tauri.conf.json` schema via `tauri::generate_context!()`).

### Step 2: Validate `yt_dlp_path` and `sponsorblock.api_url` in `commands.rs` and at runtime sinks

1. In `src-tauri/src/ytm/mod.rs`:
   - Add a public helper `pub fn validate_yt_dlp_path(custom_path: &str) -> Result<String, String>`:
     - Trim input. If empty, return `Ok("yt-dlp".to_string())`.
     - Parse as `std::path::Path`; verify the file stem (lowercased) is `"yt-dlp"` or `"yt-dlp_x86"` (so arbitrary executables like `cmd.exe` or `powershell.exe` are rejected).
     - Reject any path containing control characters (`c.is_control()`).
     - Return `Ok(trimmed.to_string())`.
   - Add `pub fn is_valid_youtube_id(id: &str) -> bool`: non-empty, length `<= 64`, every char is ASCII alphanumeric or `'-'` or `'_'`.
   - Use `validate_yt_dlp_path(custom_path)?` inside `resolve_via_yt_dlp` (`ytm/mod.rs:1272`) and validate `is_valid_youtube_id(video_id)` before constructing the watch URL. Also pass `"--"` before `&url` in `.args(["-J", "--no-playlist", "--no-warnings", "--", &url])`.
   - In `fetch_data_api_playlist_tracks` (`ytm/mod.rs:398-410`): validate `is_valid_youtube_id(playlist_id)` (returning `Err("Invalid playlist ID".into())` on failure) and replace the interpolated query string with:
     ```rust
     let resp = http
         .get(format!("{YT_DATA_API_BASE}/playlistItems"))
         .query(&[
             ("part", "snippet,contentDetails"),
             ("playlistId", playlist_id),
             ("maxResults", "50"),
         ])
         .header("Authorization", format!("Bearer {access_token}"))
         .send()
         .await
     ```
2. In `src-tauri/src/plugins/sponsorblock.rs`:
   - Add `pub fn validate_sponsorblock_url(raw: &str) -> Result<String, String>`: parse with `url::Url::parse(raw.trim())`, require `scheme() == "https"`, require a non-empty `host_str()`, disallow `username()`/`password()`, and return `Ok(parsed.as_str().trim_end_matches('/').to_string())`.
   - Call `validate_sponsorblock_url(&sb_cfg.api_url)` inside `fetch_segments` (returning `Vec::new()` if invalid).
3. In `src-tauri/src/commands.rs`:
   - At the top of `update_config` (`commands.rs:31-38`), before mutating `state.config`, validate:
     - `ytm::validate_yt_dlp_path(&new_config.quality_changer.yt_dlp_path)?;`
     - `sponsorblock::validate_sponsorblock_url(&new_config.sponsorblock.api_url)?;`
   - In `get_collection_detail` (`commands.rs:212-219`), reject invalid `id` via `if !ytm::is_valid_youtube_id(&id) { return Err("Invalid collection ID".into()); }`.

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml` → exits 0 with 0 warnings.

### Step 3: Add unit tests for all new validators

Add unit tests in `src-tauri/src/ytm/mod.rs` and `src-tauri/src/plugins/sponsorblock.rs` covering valid and rejected inputs.

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml` → exits 0, all existing + new tests pass.

## Test plan

1. In `src-tauri/src/ytm/mod.rs` (`mod tests`):
   - `validate_yt_dlp_path_allows_default_and_named_binary_only` — accepts `""`, `"yt-dlp"`, `r"C:\tools\yt-dlp.exe"`; rejects `"cmd.exe"`, `r"C:\Windows\System32\powershell.exe"`, `"yt-dlp\n--exec"`.
   - `is_valid_youtube_id_rejects_query_injection` — accepts `"PL12345_abc-XYZ"`, `"LM"`, `"dQw4w9WgXcQ"`; rejects `""`, `"LM&mine=true"`, `"../etc"`, `"id with spaces"`.
2. In `src-tauri/src/plugins/sponsorblock.rs` (`mod tests`):
   - `validate_sponsorblock_url_requires_https` — accepts `"https://sponsor.ajay.app"` and `"https://sponsor.ajay.app/"`; rejects `"http://sponsor.ajay.app"`, `"file:///etc/passwd"`, `"https://user:pass@example.com"`, `""`.

**Verification**: `cargo test --manifest-path src-tauri/Cargo.toml && pnpm build` → both exit 0.

## Done criteria

- [ ] `src-tauri/tauri.conf.json` has a non-null `app.security.csp` string (no `"csp": null`).
- [ ] `cargo test --manifest-path src-tauri/Cargo.toml` exits 0 with 0 warnings; all 3 new validation test functions exist and pass.
- [ ] `rg "playlistId=\{" src-tauri/src/ytm/mod.rs` returns no matches.
- [ ] `pnpm build` exits 0.
- [ ] No files outside the In scope list are modified (`git status`).

## STOP conditions

Stop and report back (do not improvise) if:
- Any YouTube Music album/artist/playlist ID format used in `get_collection_detail` contains characters outside `[A-Za-z0-9_-]` (for example dots or percent signs) — verify before enforcing `is_valid_youtube_id`.
- `cargo check` rejects the `tauri.conf.json` CSP format.
- A verification command fails twice after a reasonable fix attempt.

## Maintenance notes

- If a future feature loads artwork or lyrics assets from a new external host (e.g., custom cover art provider), that domain must be explicitly added to `img-src` in `src-tauri/tauri.conf.json`.
- Note that `yt_dlp_path` is not currently exposed in `SettingsPage.tsx`, so validation protects against tampered `bragi-settings.json` or compromised IPC payloads.
