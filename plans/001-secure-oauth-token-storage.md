# Plan 001: Isolate OAuth tokens in Windows Credential Manager and fix >2 KB cache split-brain

> **Executor instructions**: Follow this plan step by step. Run every
> verification command and confirm the expected result before moving to the
> next step. If anything in the "STOP conditions" section occurs, stop and
> report — do not improvise. When done, update the status row for this plan
> in `plans/README.md` — unless a reviewer dispatched you and told you they
> maintain the index.
>
> **Drift check (run first)**: `git diff --stat <planned-at SHA>..HEAD -- src-tauri/src/auth/mod.rs src-tauri/src/config.rs src/types/bragi.ts`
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

`SecureCacheStorage::write()` currently writes RustyPipe's entire serialized `CacheData` JSON — including the Google OAuth access token and refresh token (`oauth_token`) — in plaintext to `%APPDATA%\com.bragi.desktop\rustypipe-cache.json`, even when Windows Credential Manager (`keyring`) succeeds. This contradicts the UI guarantee in `AuthModal.tsx:97` ("Your OAuth token is stored securely in Windows Credential Manager") and exposes refresh tokens to any local process or cloud backup. Worse, once RustyPipe caches YouTube's JS decipher function and the JSON grows past 2,000 bytes, `write()` stops updating `keyring` while `read()` still returns the stale `keyring` entry first, causing token refreshes to be silently discarded on restart.

In addition, `GeneralConfig` declares `custom_oauth_client_secret`, which would be persisted in plaintext inside `bragi-settings.json` despite having no UI or runtime consumer. Removing unused secret fields from plaintext config and splitting sensitive auth fields (`oauth_token`, `auth_cookie`) exclusively into `keyring` resolves both the credential exposure and the >2 KB split-brain bug.

## Current state

- `src-tauri/src/auth/mod.rs` — `SecureCacheStorage` (`lines 16-49`) and `AuthManager::logout` (`lines 138-147`):

```rust
// src-tauri/src/auth/mod.rs:11-49
const KEYRING_SERVICE: &str = "bragi-desktop";
const KEYRING_CACHE_USER: &str = "rustypipe-oauth-cache";

pub struct SecureCacheStorage {
    fallback_file: PathBuf,
}

impl SecureCacheStorage {
    pub fn new(fallback_file: PathBuf) -> Self {
        Self { fallback_file }
    }
}

impl CacheStorage for SecureCacheStorage {
    fn write(&self, data: &str) {
        if data.len() < 2000 {
            if let Ok(entry) = Entry::new(KEYRING_SERVICE, KEYRING_CACHE_USER) {
                let _ = entry.set_password(data);
            }
        }
        if let Some(parent) = self.fallback_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&self.fallback_file, data);
    }

    fn read(&self) -> Option<String> {
        if let Ok(entry) = Entry::new(KEYRING_SERVICE, KEYRING_CACHE_USER) {
            if let Ok(secret) = entry.get_password() {
                if !secret.is_empty() {
                    return Some(secret);
                }
            }
        }
        std::fs::read_to_string(&self.fallback_file).ok()
    }
}
```

- `rustypipe 0.11.4` serializes `CacheData` as a top-level JSON object containing sensitive fields `"oauth_token"` (typically ~300–500 bytes, well under Windows Credential Manager's 2.5 KB credential blob limit) and `"auth_cookie"`, alongside large non-sensitive fields (`client_versions`, JS decipher functions, etc.).
- `src-tauri/src/config.rs:357-379` and `src/types/bragi.ts:83-90` — `GeneralConfig` contains unused `custom_oauth_client_id` and `custom_oauth_client_secret` fields; `AppConfig` uses `#[serde(default)]` so existing `bragi-settings.json` files ignore removed fields cleanly.
- Repo conventions:
  - Rust unit tests live in `#[cfg(test)] mod tests` at the bottom of the module — see `src-tauri/src/auth/mod.rs:275-321` and `src-tauri/src/plugins/do_not_track.rs:162-204`.
  - Use `tracing::warn!` for non-fatal persistence errors (match `src-tauri/src/state.rs:35`).

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Rust tests | `cargo test --manifest-path src-tauri/Cargo.toml` | exit 0, all tests pass, 0 warnings |
| Targeted auth tests | `cargo test --manifest-path src-tauri/Cargo.toml auth::tests` | exit 0, all auth tests pass |
| Frontend typecheck | `pnpm typecheck` | exit 0, no TS errors |

## Scope

**In scope** (the only files you should modify):
- `src-tauri/src/auth/mod.rs`
- `src-tauri/src/config.rs`
- `src/types/bragi.ts`

**Out of scope** (do NOT touch):
- `src-tauri/src/lib.rs` — `SecureCacheStorage::new(rp_cache_path.clone())` signature must remain backward-compatible.
- `src-tauri/src/ytm/mod.rs` — OAuth usage there does not touch storage internals.
- `src/components/AuthModal.tsx` — UI copy already states tokens are stored in Windows Credential Manager; do not change UI.
- Any real user credentials or live Windows Credential Manager entries during tests (unit tests MUST use an injected in-memory secret store trait, NOT the live OS keyring).

## Git workflow

- Branch: `advisor/001-secure-oauth-token-storage`
- Commit style: conventional commits (e.g., `fix(auth): store oauth tokens exclusively in keyring and split cache`)
- Do NOT push or open a PR unless instructed.

## Steps

### Step 1: Introduce a testable `SecretStore` abstraction and split `SecureCacheStorage`

In `src-tauri/src/auth/mod.rs`:
1. Define a private trait `SecretStore: Send + Sync` with three methods:
   - `fn get(&self) -> Option<String>;`
   - `fn set(&self, value: &str) -> Result<(), String>;`
   - `fn delete(&self);`
2. Implement `OsKeyringStore` backed by `keyring::Entry::new(KEYRING_SERVICE, KEYRING_CACHE_USER)`.
3. Update `SecureCacheStorage` to hold `fallback_file: PathBuf` and `secrets: Box<dyn SecretStore>`, keeping `pub fn new(fallback_file: PathBuf) -> Self` (constructing `OsKeyringStore`) plus a `#[cfg(test)] fn with_secret_store(fallback_file: PathBuf, secrets: Box<dyn SecretStore>) -> Self` constructor.
4. Implement `CacheStorage::write(&self, data: &str)` as follows:
   - Parse `data` via `serde_json::from_str::<Value>(data)`.
   - If it is a `Value::Object(mut obj)`:
     - Extract sensitive keys `"oauth_token"` and `"auth_cookie"` via `obj.remove(...)`, keeping only non-`Null` values in a `serde_json::Map` (`secret_map`).
     - If `secret_map` is empty, call `self.secrets.delete()`. Otherwise serialize `Value::Object(secret_map)` and store it via `self.secrets.set(&secret_json)`. If `set` fails, log `tracing::warn!("Failed to persist OAuth credentials to OS keyring: {e}")` and **never** write `oauth_token` or `auth_cookie` into `self.fallback_file`.
     - Write the remaining sanitized `Value::Object(obj)` (which contains zero OAuth tokens/cookies) to `self.fallback_file` (creating parent dirs as needed).
   - If `data` is not valid JSON object (unexpected), log a warning and do not write raw data to disk.
5. Implement `CacheStorage::read(&self) -> Option<String>` as follows:
   - Read non-sensitive cache from `self.fallback_file` (if present & valid JSON object -> `base_map`, else empty `serde_json::Map`).
   - Read secret payload from `self.secrets.get()`:
     - If present and parses as a JSON object `secret_obj`:
       - Copy `"oauth_token"` and `"auth_cookie"` (when present and non-null) into `base_map`.
       - Legacy migration compatibility: if `base_map` is empty and `secret_obj` has non-secret keys (from the old unsplit keyring format), merge the entire `secret_obj` into `base_map`.
   - Legacy disk cleanup: if `self.fallback_file` still contained plaintext `"oauth_token"` or `"auth_cookie"` from an older build, migrate those keys into `self.secrets` (if `self.secrets` didn't already hold newer ones) and immediately rewrite `self.fallback_file` stripped of those keys.
   - If `base_map` is empty, return `None`; otherwise return `serde_json::to_string(&Value::Object(base_map)).ok()`.

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml auth::tests` → compiles with 0 warnings and existing auth tests pass.

### Step 2: Remove unused plaintext `custom_oauth_client_secret` (and `custom_oauth_client_id`) from `GeneralConfig`

1. Verify with `rg "custom_oauth_client" src src-tauri/src` that neither field is referenced anywhere outside `src-tauri/src/config.rs` and `src/types/bragi.ts`. (If any other file references them, STOP and report.)
2. Remove `custom_oauth_client_id` and `custom_oauth_client_secret` from `GeneralConfig` and `Default for GeneralConfig` in `src-tauri/src/config.rs:357-379`.
3. Remove `custom_oauth_client_id` and `custom_oauth_client_secret` from `GeneralConfig` in `src/types/bragi.ts:83-90`.

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml && pnpm typecheck` → both exit 0 with 0 warnings/errors.

### Step 3: Add unit tests covering credential isolation, >2 KB split-brain, logout cleanup, and legacy migration

Add tests in `src-tauri/src/auth/mod.rs` inside `#[cfg(test)] mod tests` using an in-memory `MockSecretStore` (`Arc<std::sync::Mutex<Option<String>>>`) and a unique temp file under `std::env::temp_dir()` (cleaned up at end of each test).

**Verify**: `cargo test --manifest-path src-tauri/Cargo.toml auth::tests` → all tests pass (including 4 new tests).

## Test plan

Add to `src-tauri/src/auth/mod.rs` (`mod tests`, modeled after existing `auth::tests`):
1. `cache_storage_keeps_oauth_token_out_of_disk_file` — write JSON with `"oauth_token"`, `"auth_cookie"`, and `"client_version"`; assert the disk file does **not** contain `"oauth_token"`, `"auth_cookie"`, or the dummy token string, while `read()` returns the merged JSON containing all fields.
2. `cache_storage_handles_payload_over_2kb_without_stale_token` — write initial small cache with token `"tok_v1"`, then write >4 KB cache (large dummy JS decipher field + refreshed token `"tok_v2"`); assert `read()` returns `"tok_v2"` AND the 4 KB JS cache (proving the >2 KB split-brain bug is fixed).
3. `cache_storage_deletes_secret_when_oauth_token_cleared` — write with `"oauth_token"`, then write with `"oauth_token": null`; assert mock keyring entry is cleared (`None`) and `read()` has no token.
4. `cache_storage_migrates_legacy_plaintext_disk_file` — pre-populate temp file with legacy plaintext `"oauth_token"`, call `read()`, assert token is returned, stored in mock keyring, and stripped from the disk file.

**Verification**: `cargo test --manifest-path src-tauri/Cargo.toml` → exits 0 with 24+ passing tests (0 warnings).

## Done criteria

- [ ] `cargo test --manifest-path src-tauri/Cargo.toml` exits 0 with 0 warnings; all 4 new `SecureCacheStorage` tests exist and pass.
- [ ] `pnpm typecheck` exits 0.
- [ ] `rg "custom_oauth_client_secret" src src-tauri/src` returns no matches.
- [ ] `src-tauri/src/auth/mod.rs` no longer contains the `data.len() < 2000` size gate or raw plaintext writes of `oauth_token`.
- [ ] No files outside the In scope list are modified (`git status`).

## STOP conditions

Stop and report back (do not improvise) if:
- `src-tauri/src/auth/mod.rs:26-48` does not match the excerpt in "Current state".
- `rg "custom_oauth_client" src src-tauri/src` finds callers outside `config.rs` and `bragi.ts`.
- Any test writes to the real Windows Credential Manager instead of `MockSecretStore`.
- A verification command fails twice after a reasonable fix attempt.

## Maintenance notes

- If `rustypipe` is upgraded to a new major/minor version in `Cargo.toml`, verify whether `CacheData` added any new credential fields alongside `oauth_token` and `auth_cookie`.
- Users who signed in before this fix had a plaintext `rustypipe-cache.json` on disk; Step 1's legacy migration strips it on first startup read. Existing users who want maximum hygiene should also rotate/revoke the old Google TV session in their Google Account Security settings after upgrading.
