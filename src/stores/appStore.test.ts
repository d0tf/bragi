import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type {
  AppConfig,
  AuthState,
  EqualizerConfig,
  LyricsResult,
  PlayerControlsPatch,
  PlayerStateSnapshot,
  TrackItem,
} from '@/types/bragi';

type EventHandler<T = unknown> = (event: { payload: T }) => void;

const eventHandlers = new Map<string, EventHandler>();
const unlistenSpy = vi.fn();

const mockListen = vi.fn(async (eventName: string, handler: EventHandler) => {
  eventHandlers.set(eventName, handler);
  return unlistenSpy;
});

const mockBragiApi = {
  getConfig: vi.fn(),
  getBuiltinEqPresets: vi.fn(),
  updateConfig: vi.fn(),
  updateEqualizer: vi.fn(),
  getAuthState: vi.fn(),
  startYtmWebviewLogin: vi.fn(),
  cancelYtmLogin: vi.fn(),
  loginWithCookie: vi.fn(),
  logout: vi.fn(),
  getHomeFeed: vi.fn(),
  getLibraryData: vi.fn(),
  searchMusic: vi.fn(),
  getCollectionDetail: vi.fn(),
  resolveAmbientVideo: vi.fn(),
  getPlayerState: vi.fn(),
  playTrack: vi.fn(),
  playNextTrack: vi.fn(),
  playPreviousTrack: vi.fn(),
  loadMoreRadio: vi.fn(),
  enqueueTrack: vi.fn(),
  removeFromQueue: vi.fn(),
  reorderQueue: vi.fn(),
  clearUpcomingQueue: vi.fn(),
  setTrackLike: vi.fn(),
  togglePlayPause: vi.fn(),
  seekTo: vi.fn(),
  setVolume: vi.fn(),
  stepPreciseVolume: vi.fn(),
  undoSponsorSkip: vi.fn(),
  switchAudioQuality: vi.fn(),
  setRepeatShuffle: vi.fn(),
  getSyncedLyrics: vi.fn(),
  takePendingDeepLink: vi.fn(),
  resolveTrackMetadata: vi.fn(),
  checkForUpdate: vi.fn(),
  installUpdate: vi.fn(),
};

vi.mock('@tauri-apps/api/event', () => ({
  listen: mockListen,
}));

vi.mock('@/lib/tauri', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/tauri')>();
  return {
    ...actual,
    bragiApi: mockBragiApi,
  };
});

const { cleanArtistName, primaryArtistName } = await import('@/lib/tauri');
const { useAppStore } = await import('@/stores/appStore');

const TRACK_A: TrackItem = {
  video_id: 'vid-a',
  title: 'Track A',
  artist: 'Artist A',
  album: 'Album A',
  duration_secs: 200,
  thumbnail_url: 'https://img.example/a.jpg',
};

const TRACK_B: TrackItem = {
  video_id: 'vid-b',
  title: 'Track B',
  artist: 'Artist B',
  album: 'Album B',
  duration_secs: 210,
  thumbnail_url: 'https://img.example/b.jpg',
};

const TRACK_C: TrackItem = {
  video_id: 'vid-c',
  title: 'Track C',
  artist: 'Artist C',
  album: 'Album C',
  duration_secs: 220,
  thumbnail_url: 'https://img.example/c.jpg',
};

function makeControlsPatch(overrides: Partial<PlayerControlsPatch> = {}): PlayerControlsPatch {
  return {
    is_playing: false,
    is_buffering: false,
    position_secs: 0,
    duration_secs: 0,
    volume_percent: 65,
    is_muted: false,
    repeat_mode: 'off',
    shuffle: false,
    error_message: null,
    ...overrides,
  };
}

function makePlayer(overrides: Partial<PlayerStateSnapshot> = {}): PlayerStateSnapshot {
  return {
    current_track: null,
    is_playing: false,
    is_buffering: false,
    position_secs: 0,
    duration_secs: 0,
    volume_percent: 65,
    is_muted: false,
    repeat_mode: 'off',
    shuffle: false,
    active_stream: null,
    available_streams: [],
    queue: [],
    queue_index: 0,
    sponsor_segments: [],
    error_message: null,
    ...overrides,
  };
}

function makeConfig(theme: 'skald-dark' | 'vellum-light' = 'skald-dark'): AppConfig {
  return {
    general: {
      minimize_to_tray: false,
      close_to_tray: false,
      start_at_login: false,
      resume_last_session: true,
      auto_discover_radio: true,
    },
    appearance: { theme },
    equalizer: {
      enabled: false,
      bypass: false,
      pro_mode: false,
      preamp_db: 0,
      limiter_enabled: true,
      auto_preamp: false,
      active_preset: 'Flat',
      bands: [],
      custom_presets: [],
    },
    precise_volume: {
      enabled: true,
      step_percent: 2,
      exponential_curve: true,
      arrows_shortcut: true,
      global_volume_up: '',
      global_volume_down: '',
      saved_volume: 65,
    },
    quality_changer: {
      preference: 'auto',
      codec_preference: 'auto',
      yt_dlp_fallback: true,
      yt_dlp_path: '',
    },
    sponsorblock: {
      enabled: true,
      api_url: 'https://sponsor.ajay.app',
      categories: ['sponsor'],
      show_skip_toast: true,
    },
    synced_lyrics: {
      enabled: true,
      preferred_provider: 'lrclib',
      show_time_codes: false,
      show_inexact: true,
      ambient_backdrop: false,
      show_romanization: true,
    },
    discord: {
      enabled: false,
      auto_reconnect: true,
      hide_duration_left: false,
      activity_timeout_enabled: true,
      clear_on_pause_timeout_secs: 600,
      status_display_type: 'title',
      show_listen_button: true,
    },
    do_not_track: {
      enabled: true,
      send_dnt_headers: true,
      strip_tracking_params: true,
      use_sponsorblock_hash_prefix: true,
    },
  };
}

const DEFAULT_AUTH: AuthState = {
  is_logged_in: false,
  account_name: null,
  account_handle: null,
  avatar_url: null,
};

const documentStub = {
  documentElement: {
    dataset: {} as Record<string, string | undefined>,
  },
};

describe('useAppStore', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.clearAllMocks();
    eventHandlers.clear();
    documentStub.documentElement.dataset = {};
    Object.defineProperty(globalThis, 'document', {
      value: documentStub,
      configurable: true,
      writable: true,
    });

    useAppStore.setState({
      initialized: false,
      activeTab: 'home',
      navHistory: [{ activeTab: 'home', activeCollection: null }],
      navIndex: 0,
      lyricsOpen: false,
      stageMode: 'lyrics',
      queueOpen: false,
      authModalOpen: false,
      sidebarCollapsed: false,
      uiZoom: 1,
      zoomHudValue: null,
      config: null,
      builtinPresets: [],
      auth: DEFAULT_AUTH,
      player: makePlayer(),
      homeShelves: [],
      homeLoading: false,
      homeSyncError: null,
      activeCollection: null,
      collectionLoading: false,
      libraryData: null,
      libraryHydrated: false,
      libraryLoading: false,
      libraryFilter: 'all',
      librarySearchQuery: '',
      libraryVisibleCounts: { liked: 60, history: 60, recent: 60 },
      searchQuery: '',
      recentSearches: [],
      searchCache: {},
      lyrics: null,
      lyricsLoading: false,
      shareToast: null,
      sponsorToast: null,
      seekPreviewSecs: null,
      contextMenuTarget: null,
      updateStatus: 'idle',
      availableUpdate: null,
      updateProgress: null,
      updateError: null,
      dismissedUpdateVersion: null,
    });

    mockBragiApi.getConfig.mockResolvedValue(makeConfig());
    mockBragiApi.getBuiltinEqPresets.mockResolvedValue([]);
    mockBragiApi.getAuthState.mockResolvedValue(DEFAULT_AUTH);
    mockBragiApi.startYtmWebviewLogin.mockResolvedValue(undefined);
    mockBragiApi.cancelYtmLogin.mockResolvedValue(undefined);
    mockBragiApi.loginWithCookie.mockResolvedValue(DEFAULT_AUTH);
    mockBragiApi.logout.mockResolvedValue(DEFAULT_AUTH);
    mockBragiApi.getPlayerState.mockResolvedValue(makePlayer());
    mockBragiApi.loadMoreRadio.mockResolvedValue(makePlayer());
    mockBragiApi.resolveAmbientVideo.mockResolvedValue(null);
    mockBragiApi.takePendingDeepLink.mockResolvedValue(null);
    mockBragiApi.resolveTrackMetadata.mockImplementation(async (videoId: string) => ({
      ...TRACK_A,
      video_id: videoId,
    }));
    mockBragiApi.checkForUpdate.mockResolvedValue({
      available: false,
      current_version: '0.1.0',
      version: null,
      notes: null,
      pub_date: null,
    });
    mockBragiApi.installUpdate.mockResolvedValue(undefined);
    mockBragiApi.getHomeFeed.mockResolvedValue([]);
    mockBragiApi.getLibraryData.mockResolvedValue({
      liked_tracks: [],
      playlists: [],
      history: [],
      local_recent: [],
      sync_notice: null,
    });
    mockBragiApi.getSyncedLyrics.mockResolvedValue(null);
    mockBragiApi.playTrack.mockImplementation(
      async (track: TrackItem, queue?: TrackItem[], queueIndex?: number) =>
        makePlayer({
          ...useAppStore.getState().player,
          current_track: track,
          is_playing: true,
          queue: queue ?? [track],
          queue_index: queueIndex ?? 0,
        }),
    );
    mockBragiApi.playNextTrack.mockImplementation(async () => useAppStore.getState().player);
    mockBragiApi.playPreviousTrack.mockImplementation(async () => useAppStore.getState().player);
    mockBragiApi.seekTo.mockImplementation(async (seconds: number) =>
      makeControlsPatch({
        is_playing: useAppStore.getState().player.is_playing,
        is_buffering: useAppStore.getState().player.is_buffering,
        position_secs: seconds,
        duration_secs: useAppStore.getState().player.duration_secs,
        volume_percent: useAppStore.getState().player.volume_percent,
        is_muted: useAppStore.getState().player.is_muted,
        repeat_mode: useAppStore.getState().player.repeat_mode,
        shuffle: useAppStore.getState().player.shuffle,
        error_message: useAppStore.getState().player.error_message,
      }),
    );
    mockBragiApi.togglePlayPause.mockImplementation(async () =>
      makeControlsPatch({
        is_playing: !useAppStore.getState().player.is_playing,
        is_buffering: useAppStore.getState().player.is_buffering,
        position_secs: useAppStore.getState().player.position_secs,
        duration_secs: useAppStore.getState().player.duration_secs,
        volume_percent: useAppStore.getState().player.volume_percent,
        is_muted: useAppStore.getState().player.is_muted,
        repeat_mode: useAppStore.getState().player.repeat_mode,
        shuffle: useAppStore.getState().player.shuffle,
        error_message: useAppStore.getState().player.error_message,
      }),
    );
    mockBragiApi.setVolume.mockImplementation(async (volumePercent: number, muted?: boolean) =>
      makeControlsPatch({
        is_playing: useAppStore.getState().player.is_playing,
        is_buffering: useAppStore.getState().player.is_buffering,
        position_secs: useAppStore.getState().player.position_secs,
        duration_secs: useAppStore.getState().player.duration_secs,
        volume_percent: volumePercent,
        is_muted: muted ?? useAppStore.getState().player.is_muted,
        repeat_mode: useAppStore.getState().player.repeat_mode,
        shuffle: useAppStore.getState().player.shuffle,
        error_message: useAppStore.getState().player.error_message,
      }),
    );
    mockBragiApi.stepPreciseVolume.mockImplementation(async (increase: boolean) =>
      makeControlsPatch({
        is_playing: useAppStore.getState().player.is_playing,
        is_buffering: useAppStore.getState().player.is_buffering,
        position_secs: useAppStore.getState().player.position_secs,
        duration_secs: useAppStore.getState().player.duration_secs,
        volume_percent: Math.max(
          0,
          Math.min(100, useAppStore.getState().player.volume_percent + (increase ? 2 : -2)),
        ),
        is_muted: false,
        repeat_mode: useAppStore.getState().player.repeat_mode,
        shuffle: useAppStore.getState().player.shuffle,
        error_message: useAppStore.getState().player.error_message,
      }),
    );
    mockBragiApi.setRepeatShuffle.mockImplementation(
      async (repeatMode?: 'off' | 'all' | 'one', shuffle?: boolean) =>
        makePlayer({
          ...useAppStore.getState().player,
          repeat_mode: repeatMode ?? useAppStore.getState().player.repeat_mode,
          shuffle: shuffle ?? useAppStore.getState().player.shuffle,
        }),
    );
    mockBragiApi.updateConfig.mockImplementation(async (next: AppConfig) => next);
  });

  afterEach(() => {
    vi.clearAllTimers();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('bootstraps config theme and subscribes to backend events in init()', async () => {
    mockBragiApi.getConfig.mockResolvedValue(makeConfig('vellum-light'));

    await useAppStore.getState().init();

    expect(documentStub.documentElement.dataset.theme).toBe('vellum-light');
    expect(mockListen).toHaveBeenCalled();
    expect(eventHandlers.has('player:tick')).toBe(true);

    eventHandlers.get('player:tick')?.({
      payload: {
        position_secs: 42,
        duration_secs: 200,
        is_playing: true,
        is_buffering: false,
      },
    });
    expect(useAppStore.getState().player.position_secs).toBe(42);
    expect(useAppStore.getState().player.is_playing).toBe(true);
  });

  it('playNext delegates to Rust play_next_track IPC and updates snapshot & lyrics on track change', async () => {
    const queue = [TRACK_A, TRACK_B, TRACK_C];
    useAppStore.setState({
      player: makePlayer({
        current_track: TRACK_A,
        queue,
        queue_index: 0,
        repeat_mode: 'off',
        shuffle: false,
      }),
      lyrics: {
        provider: 'lrclib',
        title: TRACK_A.title,
        artist: TRACK_A.artist,
        synced: true,
        inexact: false,
        instrumental: false,
        lines: [],
        plain_text: 'Track A lyrics',
      },
    });

    mockBragiApi.playNextTrack.mockResolvedValueOnce(
      makePlayer({
        current_track: TRACK_B,
        is_playing: true,
        queue,
        queue_index: 1,
      }),
    );

    await useAppStore.getState().playNext();
    expect(mockBragiApi.playNextTrack).toHaveBeenCalledTimes(1);
    expect(mockBragiApi.playTrack).not.toHaveBeenCalled();
    expect(useAppStore.getState().player.current_track).toEqual(TRACK_B);
    expect(useAppStore.getState().player.queue_index).toBe(1);
    expect(mockBragiApi.getSyncedLyrics).toHaveBeenCalledTimes(1);

    // When backend returns the same track (e.g. stopped at end of queue), lyrics are preserved and not refetched
    mockBragiApi.getSyncedLyrics.mockClear();
    mockBragiApi.playNextTrack.mockResolvedValueOnce(useAppStore.getState().player);
    await useAppStore.getState().playNext();
    expect(mockBragiApi.playNextTrack).toHaveBeenCalledTimes(2);
    expect(mockBragiApi.getSyncedLyrics).not.toHaveBeenCalled();
  });

  it('playPrev delegates to Rust play_previous_track IPC for both rewind and previous track', async () => {
    const queue = [TRACK_A, TRACK_B];
    useAppStore.setState({
      player: makePlayer({
        current_track: TRACK_B,
        queue,
        queue_index: 1,
        position_secs: 12.4,
      }),
    });

    // Backend rewinds same track to 0.0 -> does not trigger fresh lyrics fetch
    mockBragiApi.playPreviousTrack.mockResolvedValueOnce(
      makePlayer({
        current_track: TRACK_B,
        queue,
        queue_index: 1,
        position_secs: 0,
      }),
    );
    await useAppStore.getState().playPrev();
    expect(mockBragiApi.playPreviousTrack).toHaveBeenCalledTimes(1);
    expect(mockBragiApi.seekTo).not.toHaveBeenCalled();
    expect(mockBragiApi.playTrack).not.toHaveBeenCalled();
    expect(useAppStore.getState().player.position_secs).toBe(0);
    expect(mockBragiApi.getSyncedLyrics).not.toHaveBeenCalled();

    // Backend steps back to TRACK_A -> updates snapshot and loads lyrics
    mockBragiApi.playPreviousTrack.mockResolvedValueOnce(
      makePlayer({
        current_track: TRACK_A,
        is_playing: true,
        queue,
        queue_index: 0,
        position_secs: 0,
      }),
    );
    await useAppStore.getState().playPrev();
    expect(mockBragiApi.playPreviousTrack).toHaveBeenCalledTimes(2);
    expect(useAppStore.getState().player.current_track).toEqual(TRACK_A);
    expect(useAppStore.getState().player.queue_index).toBe(0);
    expect(mockBragiApi.getSyncedLyrics).toHaveBeenCalledTimes(1);
  });

  it('cycleRepeat cycles off -> all -> one -> off', async () => {
    useAppStore.setState({
      player: makePlayer({ repeat_mode: 'off' }),
    });

    await useAppStore.getState().cycleRepeat();
    expect(mockBragiApi.setRepeatShuffle).toHaveBeenLastCalledWith('all', undefined);
    expect(useAppStore.getState().player.repeat_mode).toBe('all');

    await useAppStore.getState().cycleRepeat();
    expect(mockBragiApi.setRepeatShuffle).toHaveBeenLastCalledWith('one', undefined);
    expect(useAppStore.getState().player.repeat_mode).toBe('one');

    await useAppStore.getState().cycleRepeat();
    expect(mockBragiApi.setRepeatShuffle).toHaveBeenLastCalledWith('off', undefined);
    expect(useAppStore.getState().player.repeat_mode).toBe('off');
  });

  it('loadLyrics ignores a stale track response when current_track changes mid-flight', async () => {
    let resolveLyrics!: (value: LyricsResult | null) => void;
    mockBragiApi.getSyncedLyrics.mockImplementationOnce(
      () =>
        new Promise<LyricsResult | null>((resolve) => {
          resolveLyrics = resolve;
        }),
    );

    useAppStore.setState({
      player: makePlayer({ current_track: TRACK_A }),
      lyrics: null,
    });

    const pending = useAppStore.getState().loadLyrics();
    expect(useAppStore.getState().lyricsLoading).toBe(true);

    // Track changes before Track A lyrics resolve.
    useAppStore.setState({
      player: makePlayer({ current_track: TRACK_B }),
    });

    resolveLyrics({
      provider: 'lrclib',
      title: TRACK_A.title,
      artist: TRACK_A.artist,
      synced: true,
      inexact: false,
      instrumental: false,
      lines: [{ time_ms: 0, duration_ms: 1000, text: 'Old lyric', words: [] }],
      plain_text: 'Old lyric',
    });

    await pending;
    expect(useAppStore.getState().lyrics).toBeNull();
    expect(useAppStore.getState().lyricsLoading).toBe(false);
  });

  it('leaves track advancement solely to Rust (no player:ended or player:media-key JS listeners) and syncs lyrics on backend player:state track change', async () => {
    await useAppStore.getState().init();
    expect(eventHandlers.has('player:ended')).toBe(false);
    expect(eventHandlers.has('player:media-key')).toBe(false);
    expect(eventHandlers.has('player:state')).toBe(true);

    useAppStore.setState({
      lyricsOpen: true,
      player: makePlayer({
        current_track: TRACK_A,
        queue: [TRACK_A, TRACK_B],
        queue_index: 0,
        is_playing: true,
      }),
      lyrics: {
        provider: 'lrclib',
        title: TRACK_A.title,
        artist: TRACK_A.artist,
        synced: true,
        inexact: false,
        instrumental: false,
        lines: [],
        plain_text: 'Old track lyrics',
      },
    });

    eventHandlers.get('player:state')?.({
      payload: makePlayer({
        current_track: TRACK_B,
        queue: [TRACK_A, TRACK_B],
        queue_index: 1,
        is_playing: true,
      }),
    });

    expect(useAppStore.getState().player.current_track).toEqual(TRACK_B);
    expect(useAppStore.getState().lyrics).toBeNull();
    expect(mockBragiApi.getSyncedLyrics).toHaveBeenCalledWith(
      expect.objectContaining({ videoId: TRACK_B.video_id }),
    );
  });

  it('persists activeTab and queueOpen to localStorage for seamless tray reopen', () => {
    const storeMap = new Map<string, string>();
    const storageStub = {
      getItem: (k: string) => storeMap.get(k) ?? null,
      setItem: (k: string, v: string) => {
        storeMap.set(k, v);
      },
      removeItem: (k: string) => {
        storeMap.delete(k);
      },
      clear: () => storeMap.clear(),
      key: () => null,
      length: 0,
    };
    const prevWindow = (globalThis as { window?: unknown }).window;
    Object.defineProperty(globalThis, 'window', {
      value: { localStorage: storageStub },
      configurable: true,
      writable: true,
    });
    try {
      useAppStore.getState().setActiveTab('library');
      expect(storeMap.get('bragi-active-tab')).toBe('library');

      useAppStore.getState().setQueueOpen(true);
      expect(storeMap.get('bragi-queue-open')).toBe('1');

      useAppStore.getState().setQueueOpen(false);
      expect(storeMap.get('bragi-queue-open')).toBe('0');

      useAppStore.getState().navigateBack();
      expect(storeMap.get('bragi-active-tab')).toBe('home');
    } finally {
      Object.defineProperty(globalThis, 'window', {
        value: prevWindow,
        configurable: true,
        writable: true,
      });
    }
  });

  it('toggles sidebar visibility and clamps UI zoom levels cleanly', () => {
    expect(useAppStore.getState().sidebarCollapsed).toBe(false);
    useAppStore.getState().toggleSidebar();
    expect(useAppStore.getState().sidebarCollapsed).toBe(true);
    useAppStore.getState().toggleSidebar();
    expect(useAppStore.getState().sidebarCollapsed).toBe(false);

    useAppStore.getState().stepUiZoom(0.1);
    expect(useAppStore.getState().uiZoom).toBe(1.1);
    expect(useAppStore.getState().zoomHudValue).toBe(110);

    useAppStore.getState().setUiZoom(2.5);
    expect(useAppStore.getState().uiZoom).toBe(1.5);

    useAppStore.getState().setUiZoom(0.2);
    expect(useAppStore.getState().uiZoom).toBe(0.8);

    useAppStore.getState().resetUiZoom();
    expect(useAppStore.getState().uiZoom).toBe(1);
    expect(useAppStore.getState().zoomHudValue).toBe(100);

    useAppStore.getState().addRecentSearch('Joji');
    useAppStore.getState().addRecentSearch('Creep');
    useAppStore.getState().addRecentSearch('joji');
    expect(useAppStore.getState().recentSearches).toEqual(['joji', 'Creep']);
    useAppStore.getState().removeRecentSearch('Creep');
    expect(useAppStore.getState().recentSearches).toEqual(['joji']);
    useAppStore.getState().clearRecentSearches();
    expect(useAppStore.getState().recentSearches).toEqual([]);
  });

  it('optimistically toggles liked tracks, rolls back on error, and switches stage modes', async () => {
    // Guest click prompts AuthModal
    await useAppStore.getState().toggleLikeTrack(TRACK_A);
    expect(useAppStore.getState().authModalOpen).toBe(true);
    expect(mockBragiApi.setTrackLike).not.toHaveBeenCalled();

    // Signed-in optimistic like & unlike
    useAppStore.setState({
      authModalOpen: false,
      auth: { ...DEFAULT_AUTH, is_logged_in: true },
      libraryData: {
        liked_tracks: [],
        playlists: [],
        history: [],
        local_recent: [],
        sync_notice: null,
      },
    });
    mockBragiApi.setTrackLike.mockResolvedValueOnce(true);
    await useAppStore.getState().toggleLikeTrack(TRACK_A);
    expect(mockBragiApi.setTrackLike).toHaveBeenLastCalledWith(TRACK_A.video_id, true);
    expect(useAppStore.getState().libraryData?.liked_tracks).toEqual([TRACK_A]);

    // Failure rolls back cleanly
    mockBragiApi.setTrackLike.mockRejectedValueOnce(new Error('network down'));
    await useAppStore.getState().toggleLikeTrack(TRACK_A);
    expect(useAppStore.getState().libraryData?.liked_tracks).toEqual([TRACK_A]);
    expect(useAppStore.getState().homeSyncError).toBe('network down');

    // Stage mode transitions
    useAppStore.getState().openStage('cover');
    expect(useAppStore.getState().lyricsOpen).toBe(true);
    expect(useAppStore.getState().stageMode).toBe('cover');
    useAppStore.getState().openStage('lyrics');
    expect(useAppStore.getState().stageMode).toBe('lyrics');

    // Navigation history: overlays close first on navigateBack, then tabs traverse back/forward
    useAppStore.getState().navigateBack();
    expect(useAppStore.getState().lyricsOpen).toBe(false);

    useAppStore.getState().setActiveTab('search');
    useAppStore.getState().setActiveTab('library');
    expect(useAppStore.getState().activeTab).toBe('library');

    useAppStore.getState().navigateBack();
    expect(useAppStore.getState().activeTab).toBe('search');

    useAppStore.getState().navigateBack();
    expect(useAppStore.getState().activeTab).toBe('home');

    useAppStore.getState().navigateForward();
    expect(useAppStore.getState().activeTab).toBe('search');

    useAppStore.getState().navigateForward();
    expect(useAppStore.getState().activeTab).toBe('library');
  });

  it('cleans artist metadata and resolves artist navigation directly, via search, or search fallback', async () => {
    expect(cleanArtistName('moshc0re • 58K plays')).toBe('moshc0re');
    expect(cleanArtistName('Song • Joji · 14M views')).toBe('Joji');
    expect(primaryArtistName('Don Toliver, CHASE B & SoFaygo • 14M plays')).toBe('Don Toliver');

    const artistDetail = {
      id: 'UC_moshc0re_01',
      title: 'moshc0re',
      subtitle: 'Artist • Top Songs',
      thumbnail_url: 'https://img.example/mosh.jpg',
      kind: 'artist' as const,
      tracks: [TRACK_A],
    };

    // 1. Direct artist_id navigation closes LyricsStage and opens the Artist collection while preserving activeTab
    mockBragiApi.getCollectionDetail.mockResolvedValueOnce(artistDetail);
    useAppStore.setState({ lyricsOpen: true, stageMode: 'lyrics', activeTab: 'library' });
    await useAppStore.getState().openArtist('moshc0re • 58K plays', 'UC_moshc0re_01');
    expect(mockBragiApi.getCollectionDetail).toHaveBeenLastCalledWith('UC_moshc0re_01', 'artist');
    expect(useAppStore.getState().lyricsOpen).toBe(false);
    expect(useAppStore.getState().activeTab).toBe('library');
    expect(useAppStore.getState().activeCollection?.id).toBe('UC_moshc0re_01');

    // 2. Without artist_id, searches cleaned artist name and opens matching artist channel
    mockBragiApi.searchMusic.mockResolvedValueOnce([
      [],
      [
        {
          id: 'UC_moshc0re_01',
          title: 'moshc0re',
          subtitle: 'Artist',
          thumbnail_url: 'https://img.example/mosh.jpg',
          kind: 'artist',
        },
      ],
    ]);
    mockBragiApi.getCollectionDetail.mockResolvedValueOnce(artistDetail);
    useAppStore.setState({ activeCollection: null, lyricsOpen: true });
    await useAppStore.getState().openArtist('moshc0re • 58K plays', null);
    expect(mockBragiApi.searchMusic).toHaveBeenLastCalledWith('moshc0re');
    expect(useAppStore.getState().activeCollection?.title).toBe('moshc0re');
    expect(useAppStore.getState().lyricsOpen).toBe(false);

    // 3. When no artist channel exists, gracefully falls back to SearchPage for that artist
    mockBragiApi.searchMusic.mockResolvedValueOnce([[], []]);
    await useAppStore.getState().openArtist('Obscure Indie Act', null);
    expect(useAppStore.getState().activeTab).toBe('search');
    expect(useAppStore.getState().searchQuery).toBe('Obscure Indie Act');

    // 4. Failing album fetch keeps user on current tab (never dumps to Home) and navigateBack cancels in-flight loading
    useAppStore.setState({ activeTab: 'search', activeCollection: null, searchQuery: 'slayr' });
    mockBragiApi.getCollectionDetail.mockRejectedValueOnce(new Error('timeout'));
    await useAppStore.getState().openCollection('MPREb_bad', 'album');
    expect(useAppStore.getState().activeTab).toBe('search');
    expect(useAppStore.getState().collectionLoading).toBe(false);
    expect(useAppStore.getState().activeCollection).toBeNull();

    let resolveSlow!: (v: typeof artistDetail) => void;
    mockBragiApi.getCollectionDetail.mockImplementationOnce(
      () => new Promise((r) => { resolveSlow = r; }),
    );
    const pending = useAppStore.getState().openCollection('MPREb_slow', 'album');
    expect(useAppStore.getState().collectionLoading).toBe(true);
    useAppStore.getState().navigateBack();
    expect(useAppStore.getState().collectionLoading).toBe(false);
    expect(useAppStore.getState().activeTab).toBe('search');
    resolveSlow(artistDetail);
    await pending;
    expect(useAppStore.getState().activeCollection).toBeNull();
  });

  it('ignores stale loadLyrics response and preserves lyricsLoading when switching provider on same track', async () => {
    let resolveFirst!: (value: LyricsResult | null) => void;
    let resolveSecond!: (value: LyricsResult | null) => void;
    const firstDeferred = new Promise<LyricsResult | null>((resolve) => {
      resolveFirst = resolve;
    });
    const secondDeferred = new Promise<LyricsResult | null>((resolve) => {
      resolveSecond = resolve;
    });

    mockBragiApi.getSyncedLyrics
      .mockImplementationOnce(() => firstDeferred)
      .mockImplementationOnce(() => secondDeferred);

    useAppStore.setState({
      player: makePlayer({ current_track: TRACK_A }),
      lyrics: null,
      lyricsLoading: false,
    });

    const p1 = useAppStore.getState().loadLyrics(null);
    const p2 = useAppStore.getState().loadLyrics('ytmusic');
    expect(useAppStore.getState().lyricsLoading).toBe(true);

    resolveFirst({
      provider: 'lrclib',
      title: TRACK_A.title,
      artist: TRACK_A.artist,
      synced: true,
      inexact: false,
      instrumental: false,
      lines: [{ time_ms: 0, duration_ms: 1000, text: 'LRCLIB line', words: [] }],
      plain_text: 'LRCLIB line',
    });
    await p1;

    expect(useAppStore.getState().lyricsLoading).toBe(true);
    expect(useAppStore.getState().lyrics).toBeNull();

    resolveSecond({
      provider: 'ytmusic',
      title: TRACK_A.title,
      artist: TRACK_A.artist,
      synced: false,
      inexact: false,
      instrumental: false,
      lines: [],
      plain_text: 'YT Music lyrics',
    });
    await p2;

    expect(useAppStore.getState().lyricsLoading).toBe(false);
    expect(useAppStore.getState().lyrics?.provider).toBe('ytmusic');
    expect(useAppStore.getState().lyrics?.plain_text).toBe('YT Music lyrics');
  });

  it('prevents in-flight player:tick from bouncing position_secs backward during seekTo', async () => {
    await useAppStore.getState().init();
    useAppStore.setState({
      player: makePlayer({
        current_track: TRACK_A,
        position_secs: 20,
        duration_secs: 200,
        is_playing: true,
      }),
    });

    let resolveSeek!: (value: PlayerControlsPatch) => void;
    mockBragiApi.seekTo.mockImplementationOnce(
      () =>
        new Promise<PlayerControlsPatch>((resolve) => {
          resolveSeek = resolve;
        }),
    );

    const seekPromise = useAppStore.getState().seekTo(120);
    expect(useAppStore.getState().player.position_secs).toBe(120);

    eventHandlers.get('player:tick')?.({
      payload: {
        position_secs: 20.08,
        duration_secs: 200,
        is_playing: true,
        is_buffering: false,
      },
    });
    expect(useAppStore.getState().player.position_secs).toBe(120);

    resolveSeek(
      makeControlsPatch({
        position_secs: 120,
        duration_secs: 200,
        is_playing: true,
      }),
    );
    await seekPromise;
    expect(useAppStore.getState().player.position_secs).toBe(120);
  });

  it('playNextInQueue and addToQueue start playback when idle and enqueue via IPC when active', async () => {
    // Idle: playNextInQueue starts playback via playTrack
    useAppStore.setState({ player: makePlayer({ current_track: null, queue: [] }) });
    await useAppStore.getState().playNextInQueue(TRACK_A);
    expect(mockBragiApi.playTrack).toHaveBeenCalledWith(TRACK_A, undefined, undefined);
    expect(mockBragiApi.enqueueTrack).not.toHaveBeenCalled();

    // Idle: addToQueue also starts playback via playTrack
    mockBragiApi.playTrack.mockClear();
    useAppStore.setState({ player: makePlayer({ current_track: null, queue: [] }) });
    await useAppStore.getState().addToQueue(TRACK_B);
    expect(mockBragiApi.playTrack).toHaveBeenCalledWith(TRACK_B, undefined, undefined);
    expect(mockBragiApi.enqueueTrack).not.toHaveBeenCalled();

    // Active playback: playNextInQueue calls enqueueTrack(track, true)
    mockBragiApi.playTrack.mockClear();
    const activePlayer = makePlayer({
      current_track: TRACK_A,
      is_playing: true,
      queue: [TRACK_A, TRACK_C],
      queue_index: 0,
    });
    useAppStore.setState({ player: activePlayer });

    const afterPlayNext = makePlayer({
      ...activePlayer,
      queue: [TRACK_A, TRACK_B, TRACK_C],
    });
    mockBragiApi.enqueueTrack.mockResolvedValueOnce(afterPlayNext);

    await useAppStore.getState().playNextInQueue(TRACK_B);
    expect(mockBragiApi.playTrack).not.toHaveBeenCalled();
    expect(mockBragiApi.enqueueTrack).toHaveBeenCalledWith(TRACK_B, true);
    expect(useAppStore.getState().player.queue).toEqual([TRACK_A, TRACK_B, TRACK_C]);

    // Active playback: addToQueue calls enqueueTrack(track, false)
    const afterAddToQueue = makePlayer({
      ...afterPlayNext,
      queue: [TRACK_A, TRACK_B, TRACK_C, TRACK_B],
    });
    mockBragiApi.enqueueTrack.mockResolvedValueOnce(afterAddToQueue);

    await useAppStore.getState().addToQueue(TRACK_B);
    expect(mockBragiApi.enqueueTrack).toHaveBeenLastCalledWith(TRACK_B, false);
    expect(useAppStore.getState().player.queue).toEqual([TRACK_A, TRACK_B, TRACK_C, TRACK_B]);
  });

  it('removeFromQueue, reorderQueue, and clearUpcomingQueue update player snapshot cleanly', async () => {
    const initial = makePlayer({
      current_track: TRACK_A,
      is_playing: true,
      queue: [TRACK_A, TRACK_B, TRACK_C],
      queue_index: 0,
    });
    useAppStore.setState({ player: initial });

    // No-op reorder does not call IPC
    await useAppStore.getState().reorderQueue(1, 1);
    expect(mockBragiApi.reorderQueue).not.toHaveBeenCalled();

    // Reorder updates store snapshot
    const reordered = makePlayer({
      ...initial,
      queue: [TRACK_A, TRACK_C, TRACK_B],
    });
    mockBragiApi.reorderQueue.mockResolvedValueOnce(reordered);
    await useAppStore.getState().reorderQueue(2, 1);
    expect(mockBragiApi.reorderQueue).toHaveBeenCalledWith(2, 1);
    expect(useAppStore.getState().player.queue).toEqual([TRACK_A, TRACK_C, TRACK_B]);

    // Remove updates store snapshot
    const removed = makePlayer({
      ...reordered,
      queue: [TRACK_A, TRACK_B],
    });
    mockBragiApi.removeFromQueue.mockResolvedValueOnce(removed);
    await useAppStore.getState().removeFromQueue(1);
    expect(mockBragiApi.removeFromQueue).toHaveBeenCalledWith(1);
    expect(useAppStore.getState().player.queue).toEqual([TRACK_A, TRACK_B]);

    // Clear upcoming updates store snapshot
    const cleared = makePlayer({
      ...removed,
      queue: [TRACK_A],
    });
    mockBragiApi.clearUpcomingQueue.mockResolvedValueOnce(cleared);
    await useAppStore.getState().clearUpcomingQueue();
    expect(mockBragiApi.clearUpcomingQueue).toHaveBeenCalledTimes(1);
    expect(useAppStore.getState().player.queue).toEqual([TRACK_A]);
  });

  it('setVolume and player:state keep config.precise_volume.saved_volume synced to prevent stale volume jumps', async () => {
    const initialConfig = makeConfig();
    expect(initialConfig.precise_volume.saved_volume).toBe(65);
    mockBragiApi.getConfig.mockResolvedValue(initialConfig);
    mockBragiApi.setVolume.mockResolvedValueOnce(makeControlsPatch({ volume_percent: 28 }));

    await useAppStore.getState().init();
    await useAppStore.getState().setVolume(28);

    expect(useAppStore.getState().player.volume_percent).toBe(28);
    expect(useAppStore.getState().config?.precise_volume.saved_volume).toBe(28);

    // Subsequent player:state volume changes (e.g. global shortcut / wheel) also stay synced
    eventHandlers.get('player:state')?.({
      payload: makePlayer({ volume_percent: 42 }),
    });
    expect(useAppStore.getState().config?.precise_volume.saved_volume).toBe(42);
  });

  it('preserves library filter, search query, and pagination counts across tab switches and supports forced reload', async () => {
    useAppStore.getState().setLibraryFilter('liked');
    useAppStore.getState().setLibrarySearchQuery('yeat');
    useAppStore.getState().expandLibrarySection('liked', 100);
    expect(useAppStore.getState().libraryVisibleCounts.liked).toBe(160);

    useAppStore.getState().setActiveTab('home');
    useAppStore.getState().setActiveTab('library');
    expect(useAppStore.getState().libraryFilter).toBe('liked');
    expect(useAppStore.getState().librarySearchQuery).toBe('yeat');
    expect(useAppStore.getState().libraryVisibleCounts.liked).toBe(160);

    await useAppStore.getState().loadLibrary();
    expect(mockBragiApi.getLibraryData).toHaveBeenCalledTimes(1);
    expect(mockBragiApi.getLibraryData).toHaveBeenLastCalledWith(false);

    // Second non-forced loadLibrary is a no-op once libraryData is cached
    await useAppStore.getState().loadLibrary();
    expect(mockBragiApi.getLibraryData).toHaveBeenCalledTimes(1);

    // Forced loadLibrary bypasses cache
    await useAppStore.getState().loadLibrary(true);
    expect(mockBragiApi.getLibraryData).toHaveBeenCalledTimes(2);
    expect(mockBragiApi.getLibraryData).toHaveBeenLastCalledWith(true);
  });

  it('refreshCurrentView dispatches force refresh for lyrics, collection, home, library, and search', async () => {
    // 1. Lyrics open -> refreshes lyrics only
    useAppStore.setState({
      lyricsOpen: true,
      player: makePlayer({ current_track: TRACK_A }),
    });
    await useAppStore.getState().refreshCurrentView();
    expect(mockBragiApi.getSyncedLyrics).toHaveBeenCalledTimes(1);
    expect(mockBragiApi.getHomeFeed).not.toHaveBeenCalled();

    // 2. Active collection -> force refreshes detail and updates navHistory in place without growing history
    const oldDetail = {
      id: 'PL123',
      kind: 'playlist' as const,
      title: 'Old Playlist',
      subtitle: '1 track',
      thumbnail_url: '',
      tracks: [TRACK_A],
    };
    const freshDetail = {
      ...oldDetail,
      title: 'Fresh Playlist',
      tracks: [TRACK_A, TRACK_B],
    };
    mockBragiApi.getCollectionDetail.mockResolvedValueOnce(freshDetail);
    useAppStore.setState({
      lyricsOpen: false,
      activeTab: 'library',
      activeCollection: oldDetail,
      navHistory: [
        { activeTab: 'library', activeCollection: null },
        { activeTab: 'library', activeCollection: oldDetail },
      ],
      navIndex: 1,
    });
    await useAppStore.getState().refreshCurrentView();
    expect(mockBragiApi.getCollectionDetail).toHaveBeenCalledWith('PL123', 'playlist', true);
    expect(useAppStore.getState().activeCollection?.title).toBe('Fresh Playlist');
    expect(useAppStore.getState().navHistory).toHaveLength(2);
    expect(useAppStore.getState().navHistory[1].activeCollection?.title).toBe('Fresh Playlist');

    // 3. Home tab
    useAppStore.setState({ activeTab: 'home', activeCollection: null });
    await useAppStore.getState().refreshCurrentView();
    expect(mockBragiApi.getHomeFeed).toHaveBeenCalledTimes(1);

    // 4. Library tab
    useAppStore.setState({ activeTab: 'library', activeCollection: null });
    await useAppStore.getState().refreshCurrentView();
    expect(mockBragiApi.getLibraryData).toHaveBeenLastCalledWith(true);

    // 5. Search tab
    mockBragiApi.searchMusic.mockResolvedValueOnce([[TRACK_C], []]);
    useAppStore.setState({
      activeTab: 'search',
      activeCollection: null,
      searchQuery: '  Yeat  ',
    });
    await useAppStore.getState().refreshCurrentView();
    expect(mockBragiApi.searchMusic).toHaveBeenCalledWith('Yeat', true);
    expect(useAppStore.getState().searchCache['yeat']?.tracks).toEqual([TRACK_C]);
  });

  it('refreshCurrentView handles search refresh failures cleanly without throwing', async () => {
    mockBragiApi.searchMusic.mockRejectedValueOnce(new Error('offline'));
    useAppStore.setState({
      activeTab: 'search',
      activeCollection: null,
      searchQuery: 'Yeat',
      searchCache: { yeat: { tracks: [TRACK_A], collections: [] } },
      homeSyncError: null,
    });

    await expect(useAppStore.getState().refreshCurrentView()).resolves.toBeUndefined();
    expect(useAppStore.getState().homeSyncError).toBeTruthy();
    expect(useAppStore.getState().searchCache['yeat']?.tracks).toEqual([TRACK_A]);
  });

  it('updateConfig rolls back optimistic config and theme on backend rejection and switchQuality surfaces errors', async () => {
    const initial = makeConfig('skald-dark');
    useAppStore.setState({ config: initial, homeSyncError: null });
    documentStub.documentElement.dataset.theme = 'skald-dark';

    mockBragiApi.updateConfig.mockRejectedValueOnce('Invalid SponsorBlock URL');
    await expect(
      useAppStore.getState().updateConfig(makeConfig('vellum-light')),
    ).resolves.toBeUndefined();

    expect(useAppStore.getState().config?.appearance.theme).toBe('skald-dark');
    expect(documentStub.documentElement.dataset.theme).toBe('skald-dark');
    expect(useAppStore.getState().homeSyncError).toBe('Invalid SponsorBlock URL');

    mockBragiApi.switchAudioQuality.mockRejectedValueOnce('Stream reload failed');
    await expect(useAppStore.getState().switchQuality('high')).resolves.toBeUndefined();
    expect(useAppStore.getState().homeSyncError).toBe('Stream reload failed');
  });

  it('updateEqualizer rolls back optimistic state on IPC failure and ignores stale out-of-order rejections', async () => {
    const initial = makeConfig('skald-dark');
    useAppStore.setState({ config: initial, homeSyncError: null });

    const eq1: EqualizerConfig = {
      ...initial.equalizer,
      enabled: true,
      active_preset: 'Warm',
      preamp_db: -1.5,
    };
    const savedEq1: EqualizerConfig = {
      ...eq1,
      preamp_db: -2,
    };

    // (a) Success: resolves to true, applies backend response, preserves unrelated config fields
    mockBragiApi.updateEqualizer.mockResolvedValueOnce(savedEq1);
    await expect(useAppStore.getState().updateEqualizer(eq1)).resolves.toBe(true);
    expect(useAppStore.getState().config?.equalizer).toEqual(savedEq1);
    expect(useAppStore.getState().config?.appearance.theme).toBe('skald-dark');
    expect(useAppStore.getState().homeSyncError).toBeNull();

    // (b) Failure: resolves to false, rolls back to prevEq, populates homeSyncError
    const badEq: EqualizerConfig = {
      ...savedEq1,
      active_preset: 'Broken Preset',
      preamp_db: 6,
    };
    mockBragiApi.updateEqualizer.mockRejectedValueOnce(new Error('Invalid EQ band configuration'));
    await expect(useAppStore.getState().updateEqualizer(badEq)).resolves.toBe(false);
    expect(useAppStore.getState().config?.equalizer).toEqual(savedEq1);
    expect(useAppStore.getState().homeSyncError).toBe('Invalid EQ band configuration');

    // (c) Out-of-order rejection: newer resolved update must not be overwritten by stale failure
    useAppStore.setState({ homeSyncError: null });
    let rejectReq1!: (reason?: unknown) => void;
    const deferredReq1 = new Promise<EqualizerConfig>((_resolve, reject) => {
      rejectReq1 = reject;
    });
    const staleEq: EqualizerConfig = {
      ...savedEq1,
      active_preset: 'Stale',
      preamp_db: -4,
    };
    const eq2: EqualizerConfig = {
      ...savedEq1,
      active_preset: 'Latest',
      preamp_db: 1.5,
    };

    mockBragiApi.updateEqualizer.mockImplementationOnce(() => deferredReq1);
    const req1Promise = useAppStore.getState().updateEqualizer(staleEq);
    expect(useAppStore.getState().config?.equalizer).toEqual(staleEq);

    mockBragiApi.updateEqualizer.mockResolvedValueOnce(eq2);
    await expect(useAppStore.getState().updateEqualizer(eq2)).resolves.toBe(true);
    expect(useAppStore.getState().config?.equalizer).toEqual(eq2);

    rejectReq1(new Error('Stale EQ save failed'));
    await expect(req1Promise).resolves.toBe(false);
    expect(useAppStore.getState().config?.equalizer).toEqual(eq2);
    expect(useAppStore.getState().homeSyncError).toBeNull();
  });

  it('deduplicates loadLyrics when player:state and playNext both observe the same track change with lyricsOpen', async () => {
    await useAppStore.getState().init();
    const queue = [TRACK_A, TRACK_B];
    useAppStore.setState({
      lyricsOpen: true,
      player: makePlayer({
        current_track: TRACK_A,
        queue,
        queue_index: 0,
        is_playing: true,
      }),
    });
    mockBragiApi.getSyncedLyrics.mockClear();

    const nextSnap = makePlayer({
      current_track: TRACK_B,
      queue,
      queue_index: 1,
      is_playing: true,
    });
    mockBragiApi.playNextTrack.mockImplementationOnce(async () => {
      // Simulate Rust emitting player:state immediately while IPC is still resolving
      eventHandlers.get('player:state')?.({ payload: nextSnap });
      return nextSnap;
    });

    await useAppStore.getState().playNext();
    expect(mockBragiApi.getSyncedLyrics).toHaveBeenCalledTimes(1);

    // Explicit forced provider refresh must still re-fetch
    await useAppStore.getState().loadLyrics('ytmusic');
    expect(mockBragiApi.getSyncedLyrics).toHaveBeenCalledTimes(2);
  });

  it('clears stale sponsorToast when player:state transitions to a different track', async () => {
    await useAppStore.getState().init();
    useAppStore.setState({
      player: makePlayer({
        current_track: TRACK_A,
        queue: [TRACK_A, TRACK_B],
        queue_index: 0,
        is_playing: true,
      }),
    });

    eventHandlers.get('sponsorblock:skipped')?.({
      payload: {
        category: 'music_offtopic',
        from_secs: 0,
        to_secs: 6,
        uuid: 'seg-a-intro',
      },
    });
    expect(useAppStore.getState().sponsorToast?.uuid).toBe('seg-a-intro');

    // Same-track state updates keep the toast visible
    eventHandlers.get('player:state')?.({
      payload: makePlayer({
        current_track: TRACK_A,
        queue: [TRACK_A, TRACK_B],
        queue_index: 0,
        is_playing: false,
      }),
    });
    expect(useAppStore.getState().sponsorToast?.uuid).toBe('seg-a-intro');

    // Switching to another track immediately clears the stale toast
    eventHandlers.get('player:state')?.({
      payload: makePlayer({
        current_track: TRACK_B,
        queue: [TRACK_A, TRACK_B],
        queue_index: 1,
        is_playing: true,
      }),
    });
    expect(useAppStore.getState().sponsorToast).toBeNull();
  });

  it('attaches all event listeners before getAuthState() during init() and tolerates a single listener failure', async () => {
    const callOrder: string[] = [];
    mockListen.mockImplementationOnce(async () => {
      callOrder.push('listen:rejected');
      throw new Error('listener attach failed');
    });
    mockListen.mockImplementation(async (eventName: string, handler: EventHandler) => {
      callOrder.push(`listen:${eventName}`);
      eventHandlers.set(eventName, handler);
      return unlistenSpy;
    });
    mockBragiApi.getAuthState.mockImplementationOnce(async () => {
      callOrder.push('getAuthState');
      return DEFAULT_AUTH;
    });

    await useAppStore.getState().init();

    const authIdx = callOrder.indexOf('getAuthState');
    expect(authIdx).toBeGreaterThan(0);
    expect(callOrder.slice(0, authIdx).every((entry) => entry.startsWith('listen:'))).toBe(true);
    expect(eventHandlers.has('auth:state-changed')).toBe(true);
    expect(useAppStore.getState().config).not.toBeNull();
  });

  it('ignores out-of-order loadLibrary, loadHome, updateConfig, and checkForAppUpdate responses', async () => {
    // 1. Out-of-order loadLibrary
    let resolveLib1!: (v: {
      liked_tracks: TrackItem[];
      playlists: [];
      history: TrackItem[];
      local_recent: TrackItem[];
      sync_notice: null;
    }) => void;
    let resolveLib2!: (v: {
      liked_tracks: TrackItem[];
      playlists: [];
      history: TrackItem[];
      local_recent: TrackItem[];
      sync_notice: null;
    }) => void;
    mockBragiApi.getLibraryData
      .mockImplementationOnce(() => new Promise((r) => { resolveLib1 = r; }))
      .mockImplementationOnce(() => new Promise((r) => { resolveLib2 = r; }));

    const pLib1 = useAppStore.getState().loadLibrary(true);
    const pLib2 = useAppStore.getState().loadLibrary(true);
    expect(useAppStore.getState().libraryLoading).toBe(true);

    resolveLib1({
      liked_tracks: [TRACK_A],
      playlists: [],
      history: [],
      local_recent: [],
      sync_notice: null,
    });
    await pLib1;
    // Stale lib1 must not clear libraryLoading or populate libraryData while lib2 is in flight
    expect(useAppStore.getState().libraryLoading).toBe(true);
    expect(useAppStore.getState().libraryData).toBeNull();

    resolveLib2({
      liked_tracks: [TRACK_B],
      playlists: [],
      history: [],
      local_recent: [],
      sync_notice: null,
    });
    await pLib2;
    expect(useAppStore.getState().libraryLoading).toBe(false);
    expect(useAppStore.getState().libraryData?.liked_tracks).toEqual([TRACK_B]);

    // 2. Out-of-order loadHome
    let resolveHome1!: (v: { title: string; items: [] }[]) => void;
    let resolveHome2!: (v: { title: string; items: [] }[]) => void;
    mockBragiApi.getHomeFeed
      .mockImplementationOnce(() => new Promise((r) => { resolveHome1 = r; }))
      .mockImplementationOnce(() => new Promise((r) => { resolveHome2 = r; }));

    const pHome1 = useAppStore.getState().loadHome(true);
    const pHome2 = useAppStore.getState().loadHome(true);
    resolveHome2([{ title: 'Fresh Shelf', items: [] }]);
    await pHome2;
    resolveHome1([{ title: 'Stale Shelf', items: [] }]);
    await pHome1;
    expect(useAppStore.getState().homeShelves.map((s) => s.title)).toEqual(['Fresh Shelf']);

    // 3. Out-of-order updateConfig rejection does not overwrite newer successful updateConfig
    const initial = makeConfig('skald-dark');
    const light = makeConfig('vellum-light');
    const dark = makeConfig('skald-dark');
    useAppStore.setState({ config: initial, homeSyncError: null });

    let rejectCfg1!: (reason?: unknown) => void;
    mockBragiApi.updateConfig
      .mockImplementationOnce(
        () => new Promise<AppConfig>((_res, rej) => { rejectCfg1 = rej; }),
      )
      .mockResolvedValueOnce(dark);

    const pCfg1 = useAppStore.getState().updateConfig(light);
    const pCfg2 = useAppStore.getState().updateConfig(dark);
    await pCfg2;
    expect(useAppStore.getState().config?.appearance.theme).toBe('skald-dark');

    rejectCfg1(new Error('Stale config save failed'));
    await pCfg1;
    expect(useAppStore.getState().config?.appearance.theme).toBe('skald-dark');
    expect(documentStub.documentElement.dataset.theme).toBe('skald-dark');
    expect(useAppStore.getState().homeSyncError).toBeNull();

    // 4. checkForAppUpdate must not clobber 'downloading' state on late resolve or late reject
    let resolveUpd!: (v: {
      available: boolean;
      current_version: string;
      version: string | null;
      notes: string | null;
      pub_date: string | null;
      download_url: string | null;
    }) => void;
    mockBragiApi.checkForUpdate.mockImplementationOnce(
      () => new Promise((r) => { resolveUpd = r; }),
    );
    const pUpd = useAppStore.getState().checkForAppUpdate();
    useAppStore.setState({ updateStatus: 'downloading' });
    resolveUpd({
      available: true,
      current_version: '0.1.0',
      version: '0.2.0',
      notes: 'Release',
      pub_date: null,
      download_url: 'https://github.com/example/bragi/releases/tag/v0.2.0',
    });
    await pUpd;
    expect(useAppStore.getState().updateStatus).toBe('downloading');
  });

  it('toggleLikeTrack before library hydration keeps loadLibrary(false) active and rollback preserves concurrent likes', async () => {
    await useAppStore.getState().init();
    useAppStore.setState({
      auth: { ...DEFAULT_AUTH, is_logged_in: true },
      libraryData: null,
      libraryHydrated: false,
    });

    mockBragiApi.setTrackLike.mockResolvedValueOnce(true);
    await useAppStore.getState().toggleLikeTrack(TRACK_A);
    expect(useAppStore.getState().libraryData?.liked_tracks).toEqual([TRACK_A]);
    expect(useAppStore.getState().libraryHydrated).toBe(false);

    // Non-forced loadLibrary must still fetch from backend because libraryHydrated is false
    mockBragiApi.getLibraryData.mockClear();
    mockBragiApi.getLibraryData.mockResolvedValueOnce({
      liked_tracks: [TRACK_A, TRACK_C],
      playlists: [
        { id: 'PL1', title: 'My Mix', subtitle: 'Playlist', thumbnail_url: '', kind: 'playlist' },
      ],
      history: [TRACK_C],
      local_recent: [],
      sync_notice: null,
    });
    await useAppStore.getState().loadLibrary(false);
    expect(mockBragiApi.getLibraryData).toHaveBeenCalledTimes(1);
    expect(useAppStore.getState().libraryHydrated).toBe(true);
    expect(useAppStore.getState().libraryData?.playlists).toHaveLength(1);

    // Concurrent like + failed like rollback preserves concurrent update
    useAppStore.setState({
      libraryData: {
        liked_tracks: [TRACK_C],
        playlists: [],
        history: [],
        local_recent: [],
        sync_notice: null,
      },
      homeSyncError: null,
    });
    let rejectLikeA!: (reason?: unknown) => void;
    mockBragiApi.setTrackLike
      .mockImplementationOnce(() => new Promise((_res, rej) => { rejectLikeA = rej; }))
      .mockResolvedValueOnce(true);

    const pLikeA = useAppStore.getState().toggleLikeTrack(TRACK_A);
    const pLikeB = useAppStore.getState().toggleLikeTrack(TRACK_B);
    await pLikeB;
    rejectLikeA(new Error('like A failed'));
    await pLikeA;

    expect(useAppStore.getState().libraryData?.liked_tracks).toEqual([TRACK_B, TRACK_C]);
    expect(useAppStore.getState().homeSyncError).toBe('like A failed');

    // auth:state-changed resets libraryHydrated to false
    eventHandlers.get('auth:state-changed')?.({
      payload: { ...DEFAULT_AUTH, is_logged_in: false },
    });
    expect(useAppStore.getState().libraryHydrated).toBe(false);
  });

  it('resets seekPreviewSecs to null on player:state track change and catches fallible IPC errors cleanly', async () => {
    await useAppStore.getState().init();
    useAppStore.setState({
      seekPreviewSecs: 95,
      sponsorToast: { category: 'sponsor', from_secs: 10, to_secs: 20, uuid: 'u1' },
      player: makePlayer({ current_track: TRACK_A, position_secs: 15 }),
    });

    eventHandlers.get('player:state')?.({
      payload: makePlayer({ current_track: TRACK_B, position_secs: 0 }),
    });
    expect(useAppStore.getState().seekPreviewSecs).toBeNull();

    // Fallible IPC actions must swallow errors cleanly without unhandled rejections
    mockBragiApi.togglePlayPause.mockRejectedValueOnce(new Error('ipc closed'));
    mockBragiApi.seekTo.mockRejectedValueOnce(new Error('ipc closed'));
    mockBragiApi.setVolume.mockRejectedValueOnce(new Error('ipc closed'));
    mockBragiApi.stepPreciseVolume.mockRejectedValueOnce(new Error('ipc closed'));
    mockBragiApi.setRepeatShuffle.mockRejectedValue(new Error('ipc closed'));
    mockBragiApi.undoSponsorSkip.mockRejectedValueOnce(new Error('ipc closed'));
    mockBragiApi.getSyncedLyrics.mockRejectedValueOnce(new Error('ipc closed'));

    await expect(useAppStore.getState().togglePlayPause()).resolves.toBeUndefined();
    await expect(useAppStore.getState().seekTo(30)).resolves.toBeUndefined();
    await expect(useAppStore.getState().setVolume(50)).resolves.toBeUndefined();
    await expect(useAppStore.getState().stepVolume(true)).resolves.toBeUndefined();
    await expect(useAppStore.getState().toggleShuffle()).resolves.toBeUndefined();
    await expect(useAppStore.getState().cycleRepeat()).resolves.toBeUndefined();
    useAppStore.setState({
      sponsorToast: { category: 'sponsor', from_secs: 10, to_secs: 20, uuid: 'u2' },
    });
    await expect(useAppStore.getState().undoSponsorSkip()).resolves.toBeUndefined();
    await expect(useAppStore.getState().loadLyrics()).resolves.toBeUndefined();
  });

  it('skips duplicate home/library reload on identical auth:state-changed and force-reloads on real auth transitions', async () => {
    const signedIn: AuthState = {
      is_logged_in: true,
      account_name: 'Tester',
      account_handle: '@tester',
      avatar_url: null,
    };
    mockBragiApi.getAuthState.mockResolvedValueOnce(signedIn);

    await useAppStore.getState().init();
    await vi.waitFor(() => {
      expect(mockBragiApi.getHomeFeed).toHaveBeenCalledTimes(1);
      expect(mockBragiApi.getLibraryData).toHaveBeenCalledTimes(1);
    });
    expect(mockBragiApi.getHomeFeed).toHaveBeenLastCalledWith(false);
    expect(mockBragiApi.getLibraryData).toHaveBeenLastCalledWith(false);
    expect(useAppStore.getState().libraryHydrated).toBe(true);

    // Identical auth identity (even with updated metadata like avatar_url) does NOT trigger duplicate reload
    eventHandlers.get('auth:state-changed')?.({
      payload: {
        ...signedIn,
        avatar_url: 'https://lh3.googleusercontent.com/avatar.jpg',
      },
    });
    expect(mockBragiApi.getHomeFeed).toHaveBeenCalledTimes(1);
    expect(mockBragiApi.getLibraryData).toHaveBeenCalledTimes(1);
    expect(useAppStore.getState().libraryHydrated).toBe(true);
    expect(useAppStore.getState().auth.avatar_url).toBe(
      'https://lh3.googleusercontent.com/avatar.jpg',
    );

    // Real logout transition resets libraryHydrated and force-reloads both home and library
    eventHandlers.get('auth:state-changed')?.({
      payload: DEFAULT_AUTH,
    });
    expect(useAppStore.getState().libraryHydrated).toBe(false);
    expect(mockBragiApi.getHomeFeed).toHaveBeenCalledTimes(2);
    expect(mockBragiApi.getHomeFeed).toHaveBeenLastCalledWith(true);
    expect(mockBragiApi.getLibraryData).toHaveBeenCalledTimes(2);
    expect(mockBragiApi.getLibraryData).toHaveBeenLastCalledWith(true);

    // Real login transition also force-reloads both
    eventHandlers.get('auth:state-changed')?.({
      payload: { ...signedIn, account_handle: '@other' },
    });
    expect(mockBragiApi.getHomeFeed).toHaveBeenCalledTimes(3);
    expect(mockBragiApi.getHomeFeed).toHaveBeenLastCalledWith(true);
    expect(mockBragiApi.getLibraryData).toHaveBeenCalledTimes(3);
    expect(mockBragiApi.getLibraryData).toHaveBeenLastCalledWith(true);
  });

  it('still runs initial home/library fetch once when identical guest auth:state-changed arrives during init()', async () => {
    let resolveAuth!: (v: AuthState) => void;
    mockBragiApi.getAuthState.mockImplementationOnce(
      () => new Promise<AuthState>((r) => { resolveAuth = r; }),
    );

    const initPromise = useAppStore.getState().init();
    await vi.waitFor(() => expect(mockBragiApi.getAuthState).toHaveBeenCalledTimes(1));

    // Identical guest auth event during Promise.all must not suppress initial loadHome/loadLibrary
    eventHandlers.get('auth:state-changed')?.({ payload: DEFAULT_AUTH });
    expect(mockBragiApi.getHomeFeed).not.toHaveBeenCalled();
    expect(mockBragiApi.getLibraryData).not.toHaveBeenCalled();

    resolveAuth(DEFAULT_AUTH);
    await initPromise;

    expect(mockBragiApi.getHomeFeed).toHaveBeenCalledTimes(1);
    expect(mockBragiApi.getLibraryData).toHaveBeenCalledTimes(1);
  });

  it('player:controls and scalar controls commands update scalar fields while keeping player.queue strictly referentially identical', async () => {
    const initialQueue = [TRACK_A, TRACK_B, TRACK_C];
    mockBragiApi.getPlayerState.mockResolvedValueOnce(
      makePlayer({
        current_track: TRACK_A,
        queue: initialQueue,
        queue_index: 0,
        duration_secs: 200,
        volume_percent: 65,
      }),
    );

    await useAppStore.getState().init();
    expect(eventHandlers.has('player:controls')).toBe(true);
    expect(useAppStore.getState().player.queue).toBe(initialQueue);

    // 1. player:controls backend event updates scalar fields & config volume without replacing queue ref
    eventHandlers.get('player:controls')?.({
      payload: makeControlsPatch({
        is_playing: true,
        is_buffering: false,
        position_secs: 42.5,
        duration_secs: 200,
        volume_percent: 33.5,
        is_muted: true,
        repeat_mode: 'all',
        shuffle: true,
        error_message: null,
      }),
    });
    expect(useAppStore.getState().player.is_playing).toBe(true);
    expect(useAppStore.getState().player.position_secs).toBe(42.5);
    expect(useAppStore.getState().player.volume_percent).toBe(33.5);
    expect(useAppStore.getState().player.is_muted).toBe(true);
    expect(useAppStore.getState().player.repeat_mode).toBe('all');
    expect(useAppStore.getState().player.shuffle).toBe(true);
    expect(useAppStore.getState().config?.precise_volume.saved_volume).toBe(33.5);
    expect(useAppStore.getState().player.queue).toBe(initialQueue);

    // 2. setVolume / seekTo / togglePlayPause / stepVolume all preserve exact queue reference identity
    await useAppStore.getState().setVolume(72, false);
    expect(useAppStore.getState().player.volume_percent).toBe(72);
    expect(useAppStore.getState().player.is_muted).toBe(false);
    expect(useAppStore.getState().player.queue).toBe(initialQueue);

    await useAppStore.getState().seekTo(95);
    expect(useAppStore.getState().player.position_secs).toBe(95);
    expect(useAppStore.getState().player.queue).toBe(initialQueue);

    await useAppStore.getState().togglePlayPause();
    expect(useAppStore.getState().player.is_playing).toBe(false);
    expect(useAppStore.getState().player.queue).toBe(initialQueue);

    await useAppStore.getState().stepVolume(true);
    expect(useAppStore.getState().player.volume_percent).toBe(74);
    expect(useAppStore.getState().player.queue).toBe(initialQueue);
  });

  it('drains startup deep link, triggers 4s silent update check, and reacts to bragi:deep-link events', async () => {
    mockBragiApi.takePendingDeepLink
      .mockResolvedValueOnce({ kind: 'track', id: 'startupVid01' })
      .mockResolvedValueOnce({ kind: 'playlist', id: 'PL_DEEP_01' });
    mockBragiApi.resolveTrackMetadata.mockResolvedValueOnce({
      ...TRACK_A,
      video_id: 'startupVid01',
      title: 'Startup Deep Link Track',
    });
    mockBragiApi.getCollectionDetail.mockResolvedValueOnce({
      id: 'PL_DEEP_01',
      title: 'Deep Playlist',
      subtitle: 'Playlist',
      thumbnail_url: '',
      kind: 'playlist',
      tracks: [TRACK_B],
    });

    await useAppStore.getState().init();
    await Promise.resolve();
    await Promise.resolve();

    expect(mockBragiApi.takePendingDeepLink).toHaveBeenCalledTimes(1);
    expect(mockBragiApi.resolveTrackMetadata).toHaveBeenCalledWith('startupVid01');
    expect(useAppStore.getState().player.current_track?.video_id).toBe('startupVid01');
    expect(mockBragiApi.checkForUpdate).not.toHaveBeenCalled();

    // Advance past the 4s startup update check timer
    await vi.advanceTimersByTimeAsync(4000);
    expect(mockBragiApi.checkForUpdate).toHaveBeenCalledTimes(1);

    // Incoming bragi:deep-link event drains pending target
    useAppStore.setState({ lyricsOpen: true });
    eventHandlers.get('bragi:deep-link')?.({ payload: undefined });
    await vi.waitFor(() => {
      expect(useAppStore.getState().activeCollection?.id).toBe('PL_DEEP_01');
    });
    expect(useAppStore.getState().lyricsOpen).toBe(false);
    expect(mockBragiApi.getCollectionDetail).toHaveBeenCalledWith('PL_DEEP_01', 'playlist');
  });

  it('handleDeepLink ignores blank IDs, falls back on metadata error, and drops stale track resolves', async () => {
    await useAppStore.getState().handleDeepLink({ kind: 'track', id: '   ' });
    expect(mockBragiApi.resolveTrackMetadata).not.toHaveBeenCalled();
    expect(mockBragiApi.playTrack).not.toHaveBeenCalled();

    // Fallback track when resolveTrackMetadata rejects
    mockBragiApi.resolveTrackMetadata.mockRejectedValueOnce(new Error('offline'));
    await useAppStore.getState().handleDeepLink({ kind: 'track', id: 'dQw4w9WgXcQ' });
    expect(mockBragiApi.playTrack).toHaveBeenCalledWith(
      expect.objectContaining({
        video_id: 'dQw4w9WgXcQ',
        title: 'YouTube Music Track',
        artist: 'YouTube Music',
        thumbnail_url: 'https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg',
      }),
      expect.any(Array),
      0,
    );

    // Superseded track deep link is ignored when a newer deep link starts
    mockBragiApi.playTrack.mockClear();
    let resolveFirst!: (t: TrackItem) => void;
    mockBragiApi.resolveTrackMetadata
      .mockImplementationOnce(() => new Promise<TrackItem>((r) => { resolveFirst = r; }))
      .mockResolvedValueOnce({ ...TRACK_B, video_id: 'newerVid002' });

    const first = useAppStore.getState().handleDeepLink({ kind: 'track', id: 'olderVid001' });
    const second = useAppStore.getState().handleDeepLink({ kind: 'track', id: 'newerVid002' });
    await second;
    resolveFirst({ ...TRACK_A, video_id: 'olderVid001' });
    await first;

    expect(mockBragiApi.playTrack).toHaveBeenCalledTimes(1);
    expect(useAppStore.getState().player.current_track?.video_id).toBe('newerVid002');
  });

  it('checkForAppUpdate, installAppUpdate, and updater:progress manage update lifecycle cleanly', async () => {
    await useAppStore.getState().init();
    expect(eventHandlers.has('updater:progress')).toBe(true);

    // 1. Silent up-to-date check keeps status idle; silent error stays idle
    await useAppStore.getState().checkForAppUpdate({ silent: true });
    expect(useAppStore.getState().updateStatus).toBe('idle');

    mockBragiApi.checkForUpdate.mockRejectedValueOnce(new Error('network error'));
    await useAppStore.getState().checkForAppUpdate({ silent: true });
    expect(useAppStore.getState().updateStatus).toBe('idle');
    expect(useAppStore.getState().updateError).toBeNull();

    // 2. Manual up-to-date & error states
    await useAppStore.getState().checkForAppUpdate();
    expect(useAppStore.getState().updateStatus).toBe('up-to-date');

    mockBragiApi.checkForUpdate.mockRejectedValueOnce('Release feed unreachable');
    await useAppStore.getState().checkForAppUpdate();
    expect(useAppStore.getState().updateStatus).toBe('error');
    expect(useAppStore.getState().updateError).toBe('Release feed unreachable');

    // 3. Available update -> install -> progress event -> duplicate install guard
    const updateInfo = {
      available: true,
      current_version: '0.1.0',
      version: '0.2.0',
      notes: 'Bug fixes',
      pub_date: '2026-12-12',
    };
    mockBragiApi.checkForUpdate.mockResolvedValueOnce(updateInfo);
    await useAppStore.getState().checkForAppUpdate();
    expect(useAppStore.getState().updateStatus).toBe('available');
    expect(useAppStore.getState().availableUpdate).toEqual(updateInfo);

    let resolveInstall!: () => void;
    mockBragiApi.installUpdate.mockImplementationOnce(
      () => new Promise<void>((r) => { resolveInstall = r; }),
    );
    const installPromise = useAppStore.getState().installAppUpdate();
    expect(useAppStore.getState().updateStatus).toBe('downloading');
    expect(useAppStore.getState().updateProgress).toEqual({ downloaded: 0, total: null });

    // Re-entrant check or install while downloading is ignored
    mockBragiApi.checkForUpdate.mockClear();
    await useAppStore.getState().checkForAppUpdate();
    await useAppStore.getState().installAppUpdate();
    expect(mockBragiApi.checkForUpdate).not.toHaveBeenCalled();
    expect(mockBragiApi.installUpdate).toHaveBeenCalledTimes(1);

    eventHandlers.get('updater:progress')?.({
      payload: { downloaded: 5120, total: 10240 },
    });
    expect(useAppStore.getState().updateProgress).toEqual({ downloaded: 5120, total: 10240 });

    resolveInstall();
    await installPromise;

    // 4. Dismissing update toast suppresses the current version until a newer version or manual recheck
    useAppStore.setState({ updateStatus: 'available', availableUpdate: updateInfo });
    useAppStore.getState().dismissUpdateToast();
    expect(useAppStore.getState().dismissedUpdateVersion).toBe('0.2.0');

    // Silent recheck for same version preserves dismissal
    mockBragiApi.checkForUpdate.mockResolvedValueOnce(updateInfo);
    await useAppStore.getState().checkForAppUpdate({ silent: true });
    expect(useAppStore.getState().dismissedUpdateVersion).toBe('0.2.0');

    // Silent check discovering a newer version clears dismissal
    const newerUpdateInfo = { ...updateInfo, version: '0.2.1' };
    mockBragiApi.checkForUpdate.mockResolvedValueOnce(newerUpdateInfo);
    await useAppStore.getState().checkForAppUpdate({ silent: true });
    expect(useAppStore.getState().dismissedUpdateVersion).toBeNull();
    expect(useAppStore.getState().availableUpdate?.version).toBe('0.2.1');

    // 5. Failed install surfaces error and clears progress
    useAppStore.setState({ updateStatus: 'available' });
    mockBragiApi.installUpdate.mockRejectedValueOnce(new Error('Checksum mismatch'));
    await useAppStore.getState().installAppUpdate();
    expect(useAppStore.getState().updateStatus).toBe('error');
    expect(useAppStore.getState().updateProgress).toBeNull();
    expect(useAppStore.getState().updateError).toBe('Checksum mismatch');
  });

  it('prefers auth:state-changed payload emitted mid-init over stale initial getAuthState()', async () => {
    let resolveAuth!: (v: AuthState) => void;
    mockBragiApi.getAuthState.mockImplementationOnce(
      () => new Promise<AuthState>((r) => { resolveAuth = r; }),
    );

    const initPromise = useAppStore.getState().init();
    await vi.waitFor(() => expect(mockBragiApi.getAuthState).toHaveBeenCalledTimes(1));

    const freshAuth: AuthState = {
      is_logged_in: true,
      account_name: 'Skald',
      account_handle: '@skald',
      avatar_url: null,
    };
    eventHandlers.get('auth:state-changed')?.({ payload: freshAuth });

    // Resolving initial guest auth afterwards must not clobber freshAuth
    resolveAuth(DEFAULT_AUTH);
    await initPromise;

    expect(useAppStore.getState().auth).toEqual(freshAuth);
    expect(mockBragiApi.getHomeFeed).toHaveBeenCalledWith(true);
    expect(mockBragiApi.getLibraryData).toHaveBeenCalledWith(true);
  });
});
