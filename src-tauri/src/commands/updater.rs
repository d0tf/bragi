use crate::state::SharedAppState;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::UpdaterExt;

const MAX_RELEASE_NOTES_CHARS: usize = 2_000;

static UPDATE_INSTALL_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UpdateCheckResult {
    pub available: bool,
    pub current_version: String,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UpdateProgressEvent {
    pub downloaded: u64,
    pub total: Option<u64>,
}

struct InstallGuard {
    state: SharedAppState,
    reset_quitting_on_drop: bool,
}

impl InstallGuard {
    fn acquire(state: &SharedAppState) -> Result<Self, String> {
        if UPDATE_INSTALL_IN_PROGRESS
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err("An update installation is already in progress.".to_string());
        }
        Ok(Self {
            state: Arc::clone(state),
            reset_quitting_on_drop: false,
        })
    }

    fn arm_quitting(&mut self) {
        self.state.quitting.store(true, Ordering::Release);
        self.reset_quitting_on_drop = true;
    }

    fn commit(mut self) {
        // Keep quitting = true so the app exits cleanly for installer relaunch.
        self.reset_quitting_on_drop = false;
    }
}

impl Drop for InstallGuard {
    fn drop(&mut self) {
        if self.reset_quitting_on_drop {
            self.state.quitting.store(false, Ordering::Release);
        }
        UPDATE_INSTALL_IN_PROGRESS.store(false, Ordering::Release);
    }
}

fn sanitize_release_notes(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut iter = trimmed.chars();
    let collected: String = iter.by_ref().take(MAX_RELEASE_NOTES_CHARS).collect();
    if iter.next().is_some() {
        Some(format!("{collected}…"))
    } else {
        Some(collected)
    }
}

fn format_updater_error(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("404") || lower.contains("not found") {
        "No published update feed is available yet.".to_string()
    } else if lower.contains("dns")
        || lower.contains("connect")
        || lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("network")
    {
        "Could not reach GitHub Releases. Check your internet connection and try again.".to_string()
    } else if lower.contains("signature") || lower.contains("pubkey") {
        "Update signature verification failed. Installation was aborted for safety.".to_string()
    } else {
        format!("Update check failed: {}", raw.trim())
    }
}

#[tauri::command]
pub async fn check_for_update(app: AppHandle) -> Result<UpdateCheckResult, String> {
    let current_version = app.package_info().version.to_string();
    let updater = app
        .updater()
        .map_err(|e| format_updater_error(&e.to_string()))?;

    match updater.check().await {
        Ok(Some(update)) => Ok(UpdateCheckResult {
            available: true,
            current_version,
            version: Some(update.version.clone()),
            notes: sanitize_release_notes(update.body.as_deref()),
            pub_date: update.date.map(|d| d.to_string()),
        }),
        Ok(None) => Ok(UpdateCheckResult {
            available: false,
            current_version,
            version: None,
            notes: None,
            pub_date: None,
        }),
        Err(err) => {
            tracing::warn!("Auto-updater check failed: {err}");
            Err(format_updater_error(&err.to_string()))
        }
    }
}

#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    state: State<'_, SharedAppState>,
) -> Result<(), String> {
    let mut guard = InstallGuard::acquire(&state)?;

    let updater = app
        .updater()
        .map_err(|e| format_updater_error(&e.to_string()))?;

    let update = updater
        .check()
        .await
        .map_err(|e| {
            tracing::warn!("Auto-updater re-check failed before install: {e}");
            format_updater_error(&e.to_string())
        })?
        .ok_or_else(|| "Bragi is already up to date.".to_string())?;

    let downloaded = Arc::new(AtomicU64::new(0));
    let downloaded_cb = Arc::clone(&downloaded);
    let app_progress = app.clone();

    // Allow the app to exit cleanly without the tray ExitRequested handler blocking the NSIS installer.
    guard.arm_quitting();

    update
        .download_and_install(
            move |chunk_len, content_len| {
                let next = downloaded_cb
                    .fetch_add(chunk_len as u64, Ordering::Relaxed)
                    .saturating_add(chunk_len as u64);
                let _ = app_progress.emit(
                    "updater:progress",
                    UpdateProgressEvent {
                        downloaded: next,
                        total: content_len,
                    },
                );
            },
            || {},
        )
        .await
        .map_err(|e| {
            tracing::error!("Auto-updater download/install failed: {e}");
            format_updater_error(&e.to_string())
        })?;

    guard.commit();
    app.restart();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_release_notes_trims_empty_and_truncates_long_text() {
        assert_eq!(sanitize_release_notes(None), None);
        assert_eq!(sanitize_release_notes(Some("   \n\t ")), None);
        assert_eq!(
            sanitize_release_notes(Some("  Bug fixes  ")),
            Some("Bug fixes".to_string())
        );

        let long = "a".repeat(MAX_RELEASE_NOTES_CHARS + 50);
        let sanitized = sanitize_release_notes(Some(&long)).expect("truncated notes");
        assert_eq!(sanitized.chars().count(), MAX_RELEASE_NOTES_CHARS + 1);
        assert!(sanitized.ends_with('…'));
    }

    #[test]
    fn format_updater_error_maps_common_failures_to_user_friendly_messages() {
        assert_eq!(
            format_updater_error("request failed with status 404 Not Found"),
            "No published update feed is available yet."
        );
        assert_eq!(
            format_updater_error("error sending request: dns error"),
            "Could not reach GitHub Releases. Check your internet connection and try again."
        );
        assert_eq!(
            format_updater_error("invalid minisign signature"),
            "Update signature verification failed. Installation was aborted for safety."
        );
        assert_eq!(
            format_updater_error("  unexpected parse error  "),
            "Update check failed: unexpected parse error"
        );
    }
}
