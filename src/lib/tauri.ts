import { invoke } from '@tauri-apps/api/core';
import type {
  AmbientVideoInfo,
  AppConfig,
  AudioCacheStats,
  AudioOutputDevice,
  AuthState,
  CollectionDetail,
  DeepLinkTarget,
  DeviceLoginPrompt,
  EqPreset,
  EqualizerConfig,
  HomeShelf,
  LyricsProviderId,
  LyricsResult,
  PlayerControlsPatch,
  PlayerStateSnapshot,
  PrivacyStats,
  QualityPreference,
  ShelfItem,
  TrackItem,
  UpdateCheckResult,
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

  getHomeFeed: (force = false) => invoke<HomeShelf[]>('get_home_feed', { force }),
  searchMusic: (query: string, force = false) =>
    invoke<[TrackItem[], ShelfItem[]]>('search_music', { query, force }),
  getCollectionDetail: (id: string, kind: string, force = false) =>
    invoke<CollectionDetail>('get_collection_detail', { id, kind, force }),
  resolveAmbientVideo: (videoId: string, title: string, artist: string) =>
    invoke<AmbientVideoInfo | null>('resolve_ambient_video', { videoId, title, artist }),
  getLibraryData: (force = false) => invoke<LibraryData>('get_library_data', { force }),

  getPlayerState: () => invoke<PlayerStateSnapshot>('get_player_state'),
  playTrack: (track: TrackItem, queue?: TrackItem[], queueIndex?: number) =>
    invoke<PlayerStateSnapshot>('play_track', {
      track,
      queue: queue ?? null,
      queueIndex: queueIndex ?? null,
    }),
  playNextTrack: () => invoke<PlayerStateSnapshot>('play_next_track'),
  playPreviousTrack: () => invoke<PlayerStateSnapshot>('play_previous_track'),
  loadMoreRadio: () => invoke<PlayerStateSnapshot>('load_more_radio'),
  enqueueTrack: (track: TrackItem, playNext: boolean) =>
    invoke<PlayerStateSnapshot>('enqueue_track', { track, playNext }),
  removeFromQueue: (index: number) =>
    invoke<PlayerStateSnapshot>('remove_from_queue', { index }),
  reorderQueue: (fromIndex: number, toIndex: number) =>
    invoke<PlayerStateSnapshot>('reorder_queue', { fromIndex, toIndex }),
  clearUpcomingQueue: () => invoke<PlayerStateSnapshot>('clear_upcoming_queue'),
  setTrackLike: (videoId: string, liked: boolean) =>
    invoke<boolean>('set_track_like', { videoId, liked }),
  togglePlayPause: () => invoke<PlayerControlsPatch>('toggle_play_pause'),
  seekTo: (seconds: number) => invoke<PlayerControlsPatch>('seek_to', { seconds }),
  setVolume: (volumePercent: number, muted?: boolean) =>
    invoke<PlayerControlsPatch>('set_volume', {
      volumePercent,
      muted: muted ?? null,
    }),
  stepPreciseVolume: (increase: boolean) =>
    invoke<PlayerControlsPatch>('step_precise_volume', { increase }),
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

  getAudioCacheStats: () => invoke<AudioCacheStats>('get_audio_cache_stats'),
  clearAudioCache: () => invoke<AudioCacheStats>('clear_audio_cache'),
  listAudioOutputDevices: () => invoke<AudioOutputDevice[]>('list_audio_output_devices'),
  takePendingDeepLink: () => invoke<DeepLinkTarget | null>('take_pending_deep_link'),
  resolveTrackMetadata: (videoId: string) =>
    invoke<TrackItem>('resolve_track_metadata', { videoId }),
  checkForUpdate: () => invoke<UpdateCheckResult>('check_for_update'),
  installUpdate: () => invoke<void>('install_update'),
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

/**
 * Returns `true` iff `hostname` is an exact or subdomain match for Google's
 * artwork CDN hosts (`googleusercontent.com` or `ggpht.com`).
 */
export function isGoogleArtworkHost(hostname: string): boolean {
  const host = hostname.trim().toLowerCase().replace(/\.$/, '');
  if (!host) return false;
  return (
    host === 'googleusercontent.com' ||
    host.endsWith('.googleusercontent.com') ||
    host === 'ggpht.com' ||
    host.endsWith('.ggpht.com')
  );
}

function hasAsciiControlChars(value: string): boolean {
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if (code <= 0x1f || code === 0x7f) {
      return true;
    }
  }
  return false;
}

/**
 * Returns `true` iff `raw` is a safe local relative asset path (`/assets/...`)
 * or an HTTPS URL without userinfo/port on an allowlisted Google/YouTube CDN host
 * matching Tauri's `img-src` CSP.
 */
export function isAllowedArtworkUrl(raw: string | null | undefined): boolean {
  const clean = (raw ?? '').trim();
  if (!clean || hasAsciiControlChars(clean)) return false;

  if (clean.startsWith('/')) {
    if (clean.startsWith('//') || clean.startsWith('/\\')) return false;
    try {
      return new URL(clean, 'https://bragi.invalid').origin === 'https://bragi.invalid';
    } catch {
      return false;
    }
  }

  let parsed: URL;
  try {
    parsed = new URL(clean);
  } catch {
    return false;
  }

  if (parsed.protocol !== 'https:') return false;
  if (parsed.username || parsed.password) return false;
  if (parsed.port) return false;

  const host = parsed.hostname.toLowerCase().replace(/\.$/, '');
  return isGoogleArtworkHost(host) || host === 'ytimg.com' || host.endsWith('.ytimg.com');
}

/**
 * Upgrade YouTube Music / Google CDN low-res thumbnails (e.g. `=w120-h120-l90-rj`)
 * to crisp high-resolution artwork (`1200x1200` for full-stage Cover/Lyrics, `600x600` for headers).
 */
export function upgradeArtworkUrl(url: string | null | undefined, size = 1200): string {
  const clean = (url ?? '').trim();
  if (!clean || !isAllowedArtworkUrl(clean)) return '';
  if (clean.startsWith('/')) return clean;

  let parsed: URL;
  try {
    parsed = new URL(clean);
  } catch {
    return '';
  }

  // Google/YTM CDN (lh3.googleusercontent.com, yt3.ggpht.com, yt3.googleusercontent.com)
  if (isGoogleArtworkHost(parsed.hostname)) {
    if (/=w\d+-h\d+[^&]*/i.test(clean)) {
      return clean.replace(/=w\d+-h\d+[^&]*/i, `=w${size}-h${size}-l90-rj`);
    }
    if (/=s\d+[^&]*/i.test(clean)) {
      return clean.replace(/=s\d+[^&]*/i, `=w${size}-h${size}-l90-rj`);
    }
  }

  // YouTube video thumbnail upgrade (paired with MediaCover fallbackSrc in case maxresdefault 404s)
  const host = parsed.hostname.toLowerCase().replace(/\.$/, '');
  if (
    size >= 600 &&
    host === 'i.ytimg.com' &&
    /^\/vi\/[^/]+\/(hqdefault|mqdefault|default)\.jpg$/i.test(parsed.pathname)
  ) {
    return clean.replace(/\/(hqdefault|mqdefault|default)\.jpg(\?.*)?$/i, '/maxresdefault.jpg$2');
  }

  return clean;
}

const YOUTUBE_VIDEO_ID_RE = /^[A-Za-z0-9_-]{1,64}$/;

/**
 * Cross-CDN fallback thumbnail on `i.ytimg.com` for any YouTube Music track.
 * Used when Google's `googleusercontent.com` cover CDN transiently rate-limits (HTTP 429).
 */
export function trackThumbnailFallbackUrl(videoId: string | null | undefined): string {
  const id = (videoId ?? '').trim();
  if (!YOUTUBE_VIDEO_ID_RE.test(id)) return '';
  return `https://i.ytimg.com/vi/${id}/hqdefault.jpg`;
}

/**
 * Build the Windows WebView2 custom-protocol URL for a resolved ambient music video.
 */
export function buildAmbientVideoUrl(key: string): string {
  return `http://bragi-media.localhost/video/${encodeURIComponent(key)}`;
}

/**
 * Format large counts (e.g. artist subscribers) compactly: `2450000 -> "2.5M"`.
 */
export function formatCompactCount(n: number | null | undefined): string {
  if (typeof n !== 'number' || !Number.isFinite(n) || n <= 0) return '';
  if (n >= 1_000_000_000) return `${(n / 1_000_000_000).toFixed(1).replace(/\.0$/, '')}B`;
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1).replace(/\.0$/, '')}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1).replace(/\.0$/, '')}K`;
  return String(Math.round(n));
}
