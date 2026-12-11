use crate::audio::engine::AudioCommand;
use crate::config::{AppConfig, EqPreset, EqualizerConfig, builtin_eq_presets};
use crate::plugins::precise_volume::step_volume;
use crate::plugins::sponsorblock;
use crate::state::{SharedAppState, SponsorBlockRefreshGuard, should_apply_sponsorblock_segments};
use crate::ytm;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

// --- Config & Settings ---

#[tauri::command]
pub fn get_config(state: State<'_, SharedAppState>) -> AppConfig {
    state.config.lock().clone()
}

#[tauri::command]
pub fn get_builtin_eq_presets() -> Vec<EqPreset> {
    builtin_eq_presets()
}

#[tauri::command]
pub async fn list_audio_output_devices() -> Vec<crate::models::AudioOutputDevice> {
    tokio::task::spawn_blocking(crate::audio::engine::list_output_devices)
        .await
        .unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ConfigUpdateEffects {
    eq_changed: bool,
    volume_curve_changed: bool,
    loudness_norm_changed: bool,
    output_device_changed: bool,
    quality_changed: bool,
    sponsorblock_changed: bool,
    discord_changed: bool,
    cache_enabled_changed: bool,
    cache_budget_changed: bool,
    autostart_changed: bool,
    global_shortcuts_changed: bool,
}

fn merge_config_update(
    prev: &AppConfig,
    mut incoming: AppConfig,
) -> (AppConfig, ConfigUpdateEffects) {
    // Do Not Track privacy protection is always enabled by default and cannot be disabled.
    incoming.do_not_track = crate::config::DoNotTrackConfig::default();
    // Sensible defaults removed from Settings UI are always active.
    incoming.general.auto_discover_radio = true;
    incoming.precise_volume.arrows_shortcut = true;
    incoming.quality_changer.yt_dlp_fallback = true;
    incoming.discord.auto_reconnect = true;
    incoming.synced_lyrics.romanization_default_applied = true;
    // Runtime playback volume is owned exclusively by `set_volume` / `step_precise_volume` /
    // global volume shortcuts; never let a stale frontend `AppConfig` snapshot clobber it.
    incoming.precise_volume.saved_volume = prev.precise_volume.saved_volume;
    incoming.general.audio_output_device =
        crate::config::normalize_audio_output_device(incoming.general.audio_output_device);

    let effects = ConfigUpdateEffects {
        eq_changed: prev.equalizer != incoming.equalizer,
        volume_curve_changed: prev.precise_volume.exponential_curve
            != incoming.precise_volume.exponential_curve,
        loudness_norm_changed: prev.general.loudness_normalization
            != incoming.general.loudness_normalization,
        output_device_changed: prev.general.audio_output_device
            != incoming.general.audio_output_device,
        quality_changed: prev.quality_changer.preference != incoming.quality_changer.preference
            || prev.quality_changer.codec_preference != incoming.quality_changer.codec_preference
            || prev.quality_changer.yt_dlp_fallback != incoming.quality_changer.yt_dlp_fallback
            || prev.quality_changer.yt_dlp_path != incoming.quality_changer.yt_dlp_path,
        sponsorblock_changed: prev.sponsorblock.enabled != incoming.sponsorblock.enabled
            || prev.sponsorblock.api_url != incoming.sponsorblock.api_url
            || prev.sponsorblock.categories != incoming.sponsorblock.categories,
        discord_changed: prev.discord != incoming.discord,
        cache_enabled_changed: prev.audio_cache.enabled != incoming.audio_cache.enabled,
        cache_budget_changed: prev.audio_cache.max_size_mb != incoming.audio_cache.max_size_mb,
        autostart_changed: prev.general.start_at_login != incoming.general.start_at_login,
        global_shortcuts_changed: prev.precise_volume.enabled != incoming.precise_volume.enabled
            || prev.precise_volume.global_volume_up != incoming.precise_volume.global_volume_up
            || prev.precise_volume.global_volume_down != incoming.precise_volume.global_volume_down,
    };

    (incoming, effects)
}

#[tauri::command]
pub fn update_config(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    new_config: AppConfig,
) -> Result<AppConfig, String> {
    ytm::validate_yt_dlp_path(&new_config.quality_changer.yt_dlp_path)?;
    sponsorblock::validate_sponsorblock_url(&new_config.sponsorblock.api_url)?;

    let (merged, effects, sb_seq) = {
        let mut cfg = state.config.lock();
        let (merged, effects) = merge_config_update(&cfg, new_config);
        *cfg = merged.clone();
        if effects.quality_changed {
            state.quality_switch_seq.fetch_add(1, Ordering::SeqCst);
        }
        let sb_seq = if effects.sponsorblock_changed {
            state.sponsorblock_seq.fetch_add(1, Ordering::SeqCst) + 1
        } else {
            state.sponsorblock_seq.load(Ordering::SeqCst)
        };
        (merged, effects, sb_seq)
    };
    state.persist_config_async();

    // Sync Equalizer DSP live only when EQ settings actually changed
    if effects.eq_changed {
        state
            .audio
            .send(AudioCommand::UpdateEq(merged.equalizer.clone()));
    }

    // Re-apply live volume only when the exponential volume curve setting changed
    if effects.volume_curve_changed {
        let (live_vol, muted) = {
            let ps = state.player_state.lock();
            (ps.volume_percent, ps.is_muted)
        };
        state.apply_volume(live_vol, muted);
    }

    // Toggle YouTube loudness normalization live without restarting playback
    if effects.loudness_norm_changed {
        state.audio.send(AudioCommand::SetLoudnessNormalization(
            merged.general.loudness_normalization,
        ));
    }

    // Hot-switch WASAPI audio output device when selected device changes
    if effects.output_device_changed {
        state.audio.send(AudioCommand::SetOutputDevice(
            merged.general.audio_output_device.clone(),
        ));
    }

    // Invalidate pre-resolved/suppressed next track when quality/codec or SponsorBlock
    // preferences change, or when offline audio cache is disabled.
    if effects.quality_changed
        || effects.sponsorblock_changed
        || (effects.cache_enabled_changed && !merged.audio_cache.enabled)
    {
        state.next_prefetch.lock().clear();
    }

    // Apply SponsorBlock toggle / category / API changes live to the active track
    if effects.sponsorblock_changed {
        if !merged.sponsorblock.enabled || merged.sponsorblock.categories.is_empty() {
            let snap_opt = {
                let mut ps = state.player_state.lock();
                if state.sponsorblock_seq.load(Ordering::SeqCst) == sb_seq
                    && (ps.current_track.is_some() || !ps.sponsor_segments.is_empty())
                {
                    let live_disabled = {
                        let cfg = state.config.lock();
                        !cfg.sponsorblock.enabled || cfg.sponsorblock.categories.is_empty()
                    };
                    if live_disabled {
                        let generation = state.current_playback_generation();
                        ps.sponsor_segments.clear();
                        state.audio.send(AudioCommand::SetSponsorSegments {
                            generation,
                            segments: Vec::new(),
                        });
                        Some(ps.clone())
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            if let Some(snap) = snap_opt {
                let _ = app.emit("player:state", snap);
            }
        } else {
            let active_track = {
                let ps = state.player_state.lock();
                ps.current_track
                    .as_ref()
                    .filter(|t| ytm::is_valid_youtube_id(&t.video_id))
                    .map(|t| (t.video_id.clone(), state.current_playback_generation()))
            };
            if let Some((video_id, generation)) = active_track {
                let st = state.inner().clone();
                let app_h = app.clone();
                let sb_cfg = merged.sponsorblock.clone();
                let dnt_cfg = merged.do_not_track.clone();
                tauri::async_runtime::spawn(async move {
                    let segments = sponsorblock::fetch_segments(
                        &st.http, &video_id, &sb_cfg, &dnt_cfg, &st.dnt,
                    )
                    .await;
                    if st.sponsorblock_seq.load(Ordering::SeqCst) != sb_seq
                        || !st.is_playback_generation_current(generation)
                    {
                        return;
                    }
                    let snap = {
                        let mut ps = st.player_state.lock();
                        let live_sb = st.config.lock().sponsorblock.clone();
                        if !should_apply_sponsorblock_segments(
                            &ps,
                            &st.playback_generation,
                            &st.sponsorblock_seq,
                            &live_sb,
                            &SponsorBlockRefreshGuard {
                                expected_generation: generation,
                                expected_sb_seq: sb_seq,
                                video_id: &video_id,
                                snapshot_sb: &sb_cfg,
                            },
                        ) {
                            return;
                        }
                        ps.sponsor_segments = segments.clone();
                        st.audio.send(AudioCommand::SetSponsorSegments {
                            generation,
                            segments,
                        });
                        ps.clone()
                    };
                    let _ = app_h.emit("player:state", snap);
                });
            }
        }
    }

    // Sync Discord Rich Presence live only when Discord settings actually changed
    if effects.discord_changed {
        state.discord.update_config(merged.discord.clone());
    }

    // Sync offline audio cache enabled state & budget if changed
    if effects.cache_enabled_changed {
        state.audio_cache.set_enabled(merged.audio_cache.enabled);
    }
    if effects.cache_budget_changed {
        state
            .audio_cache
            .set_max_bytes(merged.audio_cache.max_bytes());
    }

    // Sync Windows Start-at-Login if changed
    if effects.autostart_changed {
        let autostart = app.autolaunch();
        if merged.general.start_at_login {
            let _ = autostart.enable();
        } else {
            let _ = autostart.disable();
        }
    }

    // Re-register global volume hotkeys if changed
    if effects.global_shortcuts_changed {
        sync_global_volume_shortcuts(&app, &state, &merged);
    }

    let _ = app.emit("config:updated", merged.clone());
    Ok(merged)
}

#[tauri::command]
pub fn update_equalizer(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    eq: EqualizerConfig,
) -> EqualizerConfig {
    state.config.lock().equalizer = eq.clone();
    state.audio.send(AudioCommand::UpdateEq(eq.clone()));
    state.inner().schedule_persist_config();
    let _ = app.emit("config:updated", state.config.lock().clone());
    eq
}

pub fn sync_global_volume_shortcuts(app: &AppHandle, state: &SharedAppState, cfg: &AppConfig) {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();

    if !cfg.precise_volume.enabled {
        return;
    }

    let up_key = cfg.precise_volume.global_volume_up.trim().to_string();
    if !up_key.is_empty() {
        let st = state.clone();
        let app_h = app.clone();
        let _ = gs.on_shortcut(up_key.as_str(), move |_app, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                let (cur, step, muted) = {
                    let ps = st.player_state.lock();
                    let cfg = st.config.lock();
                    (
                        ps.volume_percent,
                        cfg.precise_volume.step_percent,
                        ps.is_muted,
                    )
                };
                let next = step_volume(cur, step, true);
                st.apply_volume(next, muted && next <= 0.0);
                st.schedule_persist_config();
                let patch = st.player_state.lock().controls_patch();
                let _ = app_h.emit("volume:hud", next);
                let _ = app_h.emit("player:controls", patch);
            }
        });
    }

    let down_key = cfg.precise_volume.global_volume_down.trim().to_string();
    if !down_key.is_empty() {
        let st = state.clone();
        let app_h = app.clone();
        let _ = gs.on_shortcut(down_key.as_str(), move |_app, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                let (cur, step, muted) = {
                    let ps = st.player_state.lock();
                    let cfg = st.config.lock();
                    (
                        ps.volume_percent,
                        cfg.precise_volume.step_percent,
                        ps.is_muted,
                    )
                };
                let next = step_volume(cur, step, false);
                st.apply_volume(next, muted && next <= 0.0);
                st.schedule_persist_config();
                let patch = st.player_state.lock().controls_patch();
                let _ = app_h.emit("volume:hud", next);
                let _ = app_h.emit("player:controls", patch);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::merge_config_update;
    use crate::config::AppConfig;

    #[test]
    fn merge_config_update_preserves_live_volume_and_gates_unrelated_side_effects() {
        let mut prev = AppConfig::default();
        prev.precise_volume.saved_volume = 28.0;

        // Toggling ambient video backdrop with a stale frontend saved_volume must NOT jump volume
        // or trigger EQ / Discord updates.
        let mut incoming = prev.clone();
        incoming.precise_volume.saved_volume = 65.0; // stale frontend snapshot
        incoming.synced_lyrics.ambient_backdrop = !prev.synced_lyrics.ambient_backdrop;

        let (merged, effects) = merge_config_update(&prev, incoming);
        assert_eq!(merged.precise_volume.saved_volume, 28.0);
        assert_eq!(
            merged.synced_lyrics.ambient_backdrop,
            !prev.synced_lyrics.ambient_backdrop
        );
        assert!(!effects.eq_changed);
        assert!(!effects.volume_curve_changed);
        assert!(!effects.loudness_norm_changed);
        assert!(!effects.output_device_changed);
        assert!(!effects.quality_changed);
        assert!(!effects.sponsorblock_changed);
        assert!(!effects.discord_changed);
        assert!(!effects.cache_enabled_changed);
        assert!(!effects.cache_budget_changed);
        assert!(!effects.autostart_changed);
        assert!(!effects.global_shortcuts_changed);

        // Changing exponential_curve sets volume_curve_changed while still preserving live volume.
        let mut curve_change = merged.clone();
        curve_change.precise_volume.saved_volume = 99.0;
        curve_change.precise_volume.exponential_curve = !merged.precise_volume.exponential_curve;
        curve_change.general.loudness_normalization = !merged.general.loudness_normalization;
        curve_change.equalizer.preamp_db = -3.0;
        curve_change.discord.enabled = !merged.discord.enabled;

        let (merged2, effects2) = merge_config_update(&merged, curve_change);
        assert_eq!(merged2.precise_volume.saved_volume, 28.0);
        assert!(effects2.volume_curve_changed);
        assert!(effects2.loudness_norm_changed);
        assert!(!effects2.output_device_changed);
        assert!(!effects2.quality_changed);
        assert!(effects2.eq_changed);
        assert!(effects2.discord_changed);

        // Changing quality preference or codec preference sets quality_changed without unrelated flags
        let mut quality_change = merged2.clone();
        quality_change.quality_changer.preference = crate::config::QualityPreference::High;
        let (merged3, effects3) = merge_config_update(&merged2, quality_change);
        assert!(effects3.quality_changed);
        assert!(!effects3.eq_changed);
        assert!(!effects3.output_device_changed);

        let mut codec_change = merged3.clone();
        codec_change.quality_changer.codec_preference = crate::config::CodecPreference::Opus;
        let (merged4, effects4) = merge_config_update(&merged3, codec_change);
        assert!(effects4.quality_changed);
        assert!(!effects4.sponsorblock_changed);

        // Changing SponsorBlock enabled, categories, or api_url sets sponsorblock_changed
        let mut sb_toggle = merged4.clone();
        sb_toggle.sponsorblock.enabled = !merged4.sponsorblock.enabled;
        let (merged5, effects5) = merge_config_update(&merged4, sb_toggle);
        assert!(effects5.sponsorblock_changed);
        assert!(!effects5.quality_changed);

        let mut sb_cats = merged5.clone();
        sb_cats.sponsorblock.categories.push("preview".into());
        let (merged6, effects6) = merge_config_update(&merged5, sb_cats);
        assert!(effects6.sponsorblock_changed);

        let mut sb_url = merged6.clone();
        sb_url.sponsorblock.api_url = "https://sb.example.com".into();
        let (_merged7, effects7) = merge_config_update(&merged6, sb_url);
        assert!(effects7.sponsorblock_changed);
    }

    #[test]
    fn merge_config_update_normalizes_output_device_and_gates_changes() {
        let base = AppConfig::default();
        assert_eq!(base.general.audio_output_device, None);

        // Empty / whitespace-only strings normalize to None and do NOT emit output_device_changed
        let mut blank = base.clone();
        blank.general.audio_output_device = Some("   \t  ".to_string());
        let (merged_blank, effects_blank) = merge_config_update(&base, blank);
        assert_eq!(merged_blank.general.audio_output_device, None);
        assert!(!effects_blank.output_device_changed);

        // Selecting a trimmed/padded device normalizes name and triggers output_device_changed
        let mut selected = merged_blank.clone();
        selected.general.audio_output_device = Some("  Headphones (USB DAC)  ".to_string());
        let (merged_selected, effects_selected) = merge_config_update(&merged_blank, selected);
        assert_eq!(
            merged_selected.general.audio_output_device.as_deref(),
            Some("Headphones (USB DAC)")
        );
        assert!(effects_selected.output_device_changed);

        // Unrelated setting change with the same device keeps output_device_changed false
        let mut same_device = merged_selected.clone();
        same_device.general.close_to_tray = !same_device.general.close_to_tray;
        let (merged_same, effects_same) = merge_config_update(&merged_selected, same_device);
        assert!(!effects_same.output_device_changed);

        // Clearing back to whitespace normalizes to None and triggers output_device_changed
        let mut cleared = merged_same.clone();
        cleared.general.audio_output_device = Some("  ".to_string());
        let (merged_cleared, effects_cleared) = merge_config_update(&merged_same, cleared);
        assert_eq!(merged_cleared.general.audio_output_device, None);
        assert!(effects_cleared.output_device_changed);
    }

    #[test]
    fn merge_config_update_enforces_always_on_defaults_while_preserving_romanization_toggle() {
        let base = AppConfig::default();
        let mut incoming = base.clone();
        incoming.general.auto_discover_radio = false;
        incoming.precise_volume.arrows_shortcut = false;
        incoming.quality_changer.yt_dlp_fallback = false;
        incoming.discord.auto_reconnect = false;
        incoming.synced_lyrics.show_romanization = false;

        let (merged, _effects) = merge_config_update(&base, incoming);
        assert!(merged.general.auto_discover_radio);
        assert!(merged.precise_volume.arrows_shortcut);
        assert!(merged.quality_changer.yt_dlp_fallback);
        assert!(merged.discord.auto_reconnect);
        assert!(!merged.synced_lyrics.show_romanization);
        assert!(merged.synced_lyrics.romanization_default_applied);
    }

    #[test]
    fn sponsorblock_refresh_guard_rejects_stale_seq_disabled_config_and_mismatched_track() {
        use crate::config::SponsorBlockConfig;
        use crate::models::{PlayerStateSnapshot, TrackItem};
        use crate::state::{
            PlaybackGeneration, SponsorBlockRefreshGuard, should_apply_sponsorblock_segments,
        };
        use std::sync::atomic::AtomicU64;

        let pg = PlaybackGeneration::new();
        let g1 = pg.next();
        let sb_seq = AtomicU64::new(1);
        let snapshot_sb = SponsorBlockConfig {
            enabled: true,
            categories: vec!["sponsor".into()],
            api_url: "https://sponsor.ajay.app".into(),
            ..SponsorBlockConfig::default()
        };
        let mut live_sb = snapshot_sb.clone();

        let ps = PlayerStateSnapshot {
            current_track: Some(TrackItem {
                video_id: "dQw4w9WgXcQ".into(),
                title: "Song".into(),
                artist: "Artist".into(),
                artist_id: None,
                album: None,
                album_id: None,
                duration_secs: 200,
                thumbnail_url: String::new(),
            }),
            ..Default::default()
        };

        let guard = SponsorBlockRefreshGuard {
            expected_generation: g1,
            expected_sb_seq: 1,
            video_id: "dQw4w9WgXcQ",
            snapshot_sb: &snapshot_sb,
        };

        // Matching generation, sequence, track, and live config -> allowed.
        assert!(should_apply_sponsorblock_segments(
            &ps, &pg, &sb_seq, &live_sb, &guard,
        ));

        // Bumping sponsorblock_seq (concurrent config toggle) -> rejected.
        sb_seq.store(2, std::sync::atomic::Ordering::SeqCst);
        assert!(!should_apply_sponsorblock_segments(
            &ps, &pg, &sb_seq, &live_sb, &guard,
        ));
        sb_seq.store(1, std::sync::atomic::Ordering::SeqCst);

        // Live SponsorBlock disabled -> rejected even if sequence were unchanged.
        live_sb.enabled = false;
        assert!(!should_apply_sponsorblock_segments(
            &ps, &pg, &sb_seq, &live_sb, &guard,
        ));
        live_sb.enabled = true;

        // Live categories changed -> rejected.
        live_sb.categories = vec!["intro".into()];
        assert!(!should_apply_sponsorblock_segments(
            &ps, &pg, &sb_seq, &live_sb, &guard,
        ));
        live_sb.categories = snapshot_sb.categories.clone();

        // Track changed or playback generation superseded -> rejected.
        let wrong_vid_guard = SponsorBlockRefreshGuard {
            expected_generation: g1,
            expected_sb_seq: 1,
            video_id: "9bZkp7q19f0",
            snapshot_sb: &snapshot_sb,
        };
        assert!(!should_apply_sponsorblock_segments(
            &ps,
            &pg,
            &sb_seq,
            &live_sb,
            &wrong_vid_guard,
        ));
        let _g2 = pg.next();
        assert!(!should_apply_sponsorblock_segments(
            &ps, &pg, &sb_seq, &live_sb, &guard,
        ));
    }
}
