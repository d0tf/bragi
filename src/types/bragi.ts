export type ThemeMode = 'skald-dark' | 'vellum-light';
export type QualityPreference = 'auto' | 'best' | 'high' | 'medium' | 'low';
export type CodecPreference = 'auto' | 'opus' | 'aac';
export type LyricsProviderId = 'lrclib' | 'ytmusic';
export type DiscordStatusDisplay = 'app' | 'artist' | 'title';
export type FilterType = 'lowshelf' | 'peaking' | 'highshelf';

export interface EqBandConfig {
  freq_hz: number;
  gain_db: number;
  q_factor: number;
  filter_type: FilterType;
}

export interface EqPreset {
  name: string;
  preamp_db: number;
  bands: EqBandConfig[];
  builtin: boolean;
}

export interface EqualizerConfig {
  enabled: boolean;
  bypass: boolean;
  pro_mode: boolean;
  preamp_db: number;
  limiter_enabled: boolean;
  auto_preamp: boolean;
  active_preset: string;
  bands: EqBandConfig[];
  custom_presets: EqPreset[];
}

export interface PreciseVolumeConfig {
  enabled: boolean;
  step_percent: number;
  exponential_curve: boolean;
  arrows_shortcut: boolean;
  global_volume_up: string;
  global_volume_down: string;
  saved_volume: number;
}

export interface QualityChangerConfig {
  preference: QualityPreference;
  codec_preference: CodecPreference;
  yt_dlp_fallback: boolean;
  yt_dlp_path: string;
}

export interface SponsorBlockConfig {
  enabled: boolean;
  api_url: string;
  categories: string[];
  show_skip_toast: boolean;
}

export interface SyncedLyricsConfig {
  enabled: boolean;
  preferred_provider: LyricsProviderId;
  show_time_codes: boolean;
  show_inexact: boolean;
  ambient_backdrop: boolean;
  show_romanization: boolean;
  romanization_default_applied?: boolean;
}

export interface DiscordConfig {
  enabled: boolean;
  auto_reconnect: boolean;
  hide_duration_left: boolean;
  activity_timeout_enabled: boolean;
  clear_on_pause_timeout_secs: number;
  status_display_type: DiscordStatusDisplay;
  show_listen_button: boolean;
}

export interface DoNotTrackConfig {
  enabled: boolean;
  send_dnt_headers: boolean;
  strip_tracking_params: boolean;
  use_sponsorblock_hash_prefix: boolean;
}

export interface GeneralConfig {
  minimize_to_tray: boolean;
  close_to_tray: boolean;
  start_at_login: boolean;
  resume_last_session: boolean;
  auto_discover_radio: boolean;
  unload_webview_in_tray?: boolean;
  loudness_normalization?: boolean;
  audio_output_device?: string | null;
}

export interface AppearanceConfig {
  theme: ThemeMode;
}

export interface PlaybackShortcutsConfig {
  play_pause: string;
  next_track: string;
  prev_track: string;
  seek_forward: string;
  seek_backward: string;
  toggle_mute: string;
  toggle_lyrics: string;
  toggle_queue: string;
  toggle_shuffle: string;
  cycle_repeat: string;
}

export interface AudioCacheConfig {
  enabled: boolean;
  max_size_mb: number;
}

export interface AudioCacheStats {
  entry_count: number;
  total_bytes: number;
  max_bytes: number;
  cache_dir: string;
}

export interface AudioOutputDevice {
  name: string;
  is_default: boolean;
}

export interface AppConfig {
  general: GeneralConfig;
  appearance: AppearanceConfig;
  equalizer: EqualizerConfig;
  precise_volume: PreciseVolumeConfig;
  quality_changer: QualityChangerConfig;
  sponsorblock: SponsorBlockConfig;
  synced_lyrics: SyncedLyricsConfig;
  discord: DiscordConfig;
  do_not_track: DoNotTrackConfig;
  shortcuts?: PlaybackShortcutsConfig;
  audio_cache?: AudioCacheConfig;
}

export interface TrackItem {
  video_id: string;
  title: string;
  artist: string;
  artist_id?: string | null;
  album?: string | null;
  album_id?: string | null;
  duration_secs: number;
  thumbnail_url: string;
}

export interface ShelfItem {
  id: string;
  title: string;
  subtitle: string;
  thumbnail_url: string;
  kind: 'track' | 'album' | 'playlist' | 'artist';
  video_id?: string | null;
  duration_secs?: number | null;
  artist_id?: string | null;
}

export interface HomeShelf {
  title: string;
  subtitle?: string | null;
  items: ShelfItem[];
}

export interface CollectionDetail {
  id: string;
  title: string;
  subtitle: string;
  thumbnail_url: string;
  kind: 'album' | 'playlist' | 'artist';
  tracks: TrackItem[];
  description?: string | null;
  subscriber_count?: number | null;
  albums?: ShelfItem[];
  singles?: ShelfItem[];
  playlists?: ShelfItem[];
  similar_artists?: ShelfItem[];
}

export interface AmbientVideoInfo {
  key: string;
  mime_type: string;
  duration_secs: number;
  is_music_video: boolean;
}

export interface AudioStreamInfo {
  itag: number;
  codec: string;
  bitrate_kbps: number;
  sample_rate: number;
  quality_label: string;
  source: 'rustypipe' | 'yt-dlp' | 'cache';
}

export interface SponsorSegment {
  uuid: string;
  category: string;
  start: number;
  end: number;
}

export interface PlayerControlsPatch {
  is_playing: boolean;
  is_buffering: boolean;
  position_secs: number;
  duration_secs: number;
  volume_percent: number;
  is_muted: boolean;
  repeat_mode: 'off' | 'all' | 'one';
  shuffle: boolean;
  error_message: string | null;
}

export interface PlayerStateSnapshot {
  current_track: TrackItem | null;
  is_playing: boolean;
  is_buffering: boolean;
  position_secs: number;
  duration_secs: number;
  volume_percent: number;
  is_muted: boolean;
  repeat_mode: 'off' | 'all' | 'one';
  shuffle: boolean;
  active_stream: AudioStreamInfo | null;
  available_streams: AudioStreamInfo[];
  queue: TrackItem[];
  queue_index: number;
  sponsor_segments: SponsorSegment[];
  error_message: string | null;
}

export interface LyricWord {
  time_ms: number;
  end_ms: number;
  word: string;
}

export interface LyricLine {
  time_ms: number;
  duration_ms: number;
  text: string;
  words: LyricWord[];
  romanized?: string | null;
}

export interface LyricsResult {
  provider: LyricsProviderId;
  title: string;
  artist: string;
  synced: boolean;
  inexact: boolean;
  instrumental: boolean;
  lines: LyricLine[];
  plain_text: string | null;
  romanized_plain_text?: string | null;
}

export interface AuthState {
  is_logged_in: boolean;
  account_name: string | null;
  account_handle: string | null;
  avatar_url: string | null;
}

export interface DeviceLoginPrompt {
  user_code: string;
  verification_url: string;
  expires_in_secs: number;
  poll_interval_secs: number;
}

export interface PrivacyStats {
  telemetry_blocked: number;
  params_stripped: number;
  ads_pruned: number;
}

export interface SponsorSkipEvent {
  category: string;
  from_secs: number;
  to_secs: number;
  uuid: string;
}

export type DeepLinkKind = 'track' | 'playlist' | 'album' | 'artist';

export interface DeepLinkTarget {
  kind: DeepLinkKind;
  id: string;
}

export interface UpdateCheckResult {
  available: boolean;
  current_version: string;
  version: string | null;
  notes: string | null;
  pub_date: string | null;
}

export interface UpdateProgressEvent {
  downloaded: number;
  total: number | null;
}
