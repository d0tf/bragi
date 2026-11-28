import { invoke } from '@tauri-apps/api/core';
import type {
  AppConfig,
  AuthState,
  CollectionDetail,
  DeviceLoginPrompt,
  EqPreset,
  EqualizerConfig,
  HomeShelf,
  LyricsProviderId,
  LyricsResult,
  PlayerStateSnapshot,
  PrivacyStats,
  QualityPreference,
  ShelfItem,
  TrackItem,
} from '@/types/bragi';

export interface LibraryData {
  liked_tracks: TrackItem[];
  playlists: ShelfItem[];
  history: TrackItem[];
  local_recent: TrackItem[];
  sync_notice: string | null;
}

export const bragiApi = {
  getConfig: () => invoke<AppConfig>('get_config'),
  getBuiltinEqPresets: () => invoke<EqPreset[]>('get_builtin_eq_presets'),
  updateConfig: (newConfig: AppConfig) =>
    invoke<AppConfig>('update_config', { newConfig }),
  updateEqualizer: (eq: EqualizerConfig) =>
    invoke<EqualizerConfig>('update_equalizer', { eq }),

  getAuthState: () => invoke<AuthState>('get_auth_state'),
  startYtmWebviewLogin: () => invoke<void>('start_ytm_webview_login'),
  cancelYtmLogin: () => invoke<void>('cancel_ytm_login'),
  loginWithCookie: (cookieInput: string) =>
    invoke<AuthState>('login_with_cookie', { cookieInput }),
  startBrowserLogin: () => invoke<DeviceLoginPrompt>('start_browser_login'),
  pollBrowserLogin: () => invoke<AuthState | null>('poll_browser_login'),
  cancelBrowserLogin: () => invoke<void>('cancel_browser_login'),
  logout: () => invoke<AuthState>('logout'),

  getHomeFeed: () => invoke<HomeShelf[]>('get_home_feed'),
  searchMusic: (query: string) =>
    invoke<[TrackItem[], ShelfItem[]]>('search_music', { query }),
  getCollectionDetail: (id: string, kind: string) =>
    invoke<CollectionDetail>('get_collection_detail', { id, kind }),
  getLibraryData: () => invoke<LibraryData>('get_library_data'),

  getPlayerState: () => invoke<PlayerStateSnapshot>('get_player_state'),
  playTrack: (track: TrackItem, queue?: TrackItem[], queueIndex?: number) =>
    invoke<PlayerStateSnapshot>('play_track', {
      track,
      queue: queue ?? null,
      queueIndex: queueIndex ?? null,
    }),
  loadMoreRadio: () => invoke<PlayerStateSnapshot>('load_more_radio'),
  setTrackLike: (videoId: string, liked: boolean) =>
    invoke<boolean>('set_track_like', { videoId, liked }),
  togglePlayPause: () => invoke<PlayerStateSnapshot>('toggle_play_pause'),
  seekTo: (seconds: number) => invoke<PlayerStateSnapshot>('seek_to', { seconds }),
  setVolume: (volumePercent: number, muted?: boolean) =>
    invoke<PlayerStateSnapshot>('set_volume', {
      volumePercent,
      muted: muted ?? null,
    }),
  stepPreciseVolume: (increase: boolean) =>
    invoke<number>('step_precise_volume', { increase }),
  undoSponsorSkip: (uuid: string, fromSecs: number) =>
    invoke<void>('undo_sponsor_skip', { uuid, fromSecs }),
  switchAudioQuality: (preference: QualityPreference) =>
    invoke<PlayerStateSnapshot>('switch_audio_quality', { preference }),
  setRepeatShuffle: (repeatMode?: string, shuffle?: boolean) =>
    invoke<PlayerStateSnapshot>('set_repeat_shuffle', {
      repeatMode: repeatMode ?? null,
      shuffle: shuffle ?? null,
    }),

  getSyncedLyrics: (params: {
    videoId: string;
    title: string;
    artist: string;
    album?: string | null;
    durationSecs: number;
    forcedProvider?: LyricsProviderId | null;
  }) =>
    invoke<LyricsResult | null>('get_synced_lyrics', {
      videoId: params.videoId,
      title: params.title,
      artist: params.artist,
      album: params.album ?? null,
      durationSecs: params.durationSecs,
      forcedProvider: params.forcedProvider ?? null,
    }),

  getPrivacyStats: () => invoke<PrivacyStats>('get_privacy_stats'),
  sanitizeShareUrl: (url: string) => invoke<string>('sanitize_share_url', { url }),
};

export function formatTime(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return '0:00';
  const total = Math.floor(seconds);
  const mins = Math.floor(total / 60);
  const secs = total % 60;
  return `${mins}:${secs.toString().padStart(2, '0')}`;
}

const TRACK_PREFIX_LABELS = new Set(['song', 'video', 'single', 'episode', 'track', 'album', 'ep']);
const METADATA_SUFFIX_RE = /\b(plays|views|subscribers|monthly audience|listeners|songs|tracks)$/i;

/**
 * Strip YouTube Music card type prefixes ("Song • ") and trailing view/play counts
 * ("• 58K plays", "• 1.2M views") so artist names display cleanly and resolve accurately.
 */
export function cleanArtistName(raw: string | null | undefined): string {
  const input = (raw ?? '').trim();
  if (!input) return '';

  const parts = input
    .split(/[•·]/)
    .map((p) => p.trim())
    .filter(Boolean);

  while (parts.length > 0 && TRACK_PREFIX_LABELS.has(parts[0].toLowerCase())) {
    parts.shift();
  }

  const kept = parts.filter((p) => !METADATA_SUFFIX_RE.test(p) && !/^\d{4}$/.test(p));
  if (kept.length > 0) {
    return kept.join(' · ');
  }
  return parts.join(' · ') || input;
}

/**
 * Extract the lead artist name for search resolution when a track credits multiple artists
 * (e.g. "Don Toliver, CHASE B & SoFaygo" -> "Don Toliver").
 */
export function primaryArtistName(raw: string | null | undefined): string {
  const cleaned = cleanArtistName(raw);
  if (!cleaned) return '';
  const lead = cleaned.split(/\s*(?:,|&|feat\.?|ft\.?|x|·)\s*/i)[0]?.trim();
  return lead || cleaned;
}
