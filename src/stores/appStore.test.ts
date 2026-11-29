import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type {
  AppConfig,
  AuthState,
  LyricsResult,
  PlayerStateSnapshot,
  PrivacyStats,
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
  getHomeFeed: vi.fn(),
  searchMusic: vi.fn(),
  getCollectionDetail: vi.fn(),
  getPlayerState: vi.fn(),
  playTrack: vi.fn(),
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
  getPrivacyStats: vi.fn(),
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

const DEFAULT_PRIVACY: PrivacyStats = {
  telemetry_blocked: 0,
  params_stripped: 0,
  ads_pruned: 0,
};

const documentStub = {
  documentElement: {
    dataset: {} as Record<string, string | undefined>,
  },
};

describe('useAppStore', () => {
  beforeEach(() => {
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
      privacyStats: DEFAULT_PRIVACY,
      homeShelves: [],
      homeLoading: false,
      homeSyncError: null,
      activeCollection: null,
      collectionLoading: false,
      libraryData: null,
      libraryLoading: false,
      searchQuery: '',
      recentSearches: [],
      searchCache: {},
      lyrics: null,
      lyricsLoading: false,
      volumeHudValue: null,
      sponsorToast: null,
      contextMenuTarget: null,
    });

    mockBragiApi.getConfig.mockResolvedValue(makeConfig());
    mockBragiApi.getBuiltinEqPresets.mockResolvedValue([]);
    mockBragiApi.getAuthState.mockResolvedValue(DEFAULT_AUTH);
    mockBragiApi.getPlayerState.mockResolvedValue(makePlayer());
    mockBragiApi.getPrivacyStats.mockResolvedValue(DEFAULT_PRIVACY);
    mockBragiApi.getHomeFeed.mockResolvedValue([]);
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
    mockBragiApi.seekTo.mockImplementation(async (seconds: number) =>
      makePlayer({
        ...useAppStore.getState().player,
        position_secs: seconds,
      }),
    );
    mockBragiApi.togglePlayPause.mockImplementation(async () =>
      makePlayer({
        ...useAppStore.getState().player,
        is_playing: !useAppStore.getState().player.is_playing,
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

  it('playNext advances sequentially, wraps on repeat all, stops at end on repeat off, and avoids same index when shuffling 2 tracks', async () => {
    const queue = [TRACK_A, TRACK_B, TRACK_C];
    useAppStore.setState({
      player: makePlayer({
        current_track: TRACK_A,
        queue,
        queue_index: 0,
        repeat_mode: 'off',
        shuffle: false,
      }),
    });

    await useAppStore.getState().playNext();
    expect(mockBragiApi.playTrack).toHaveBeenLastCalledWith(TRACK_B, queue, 1);
    expect(useAppStore.getState().player.queue_index).toBe(1);

    await useAppStore.getState().playNext();
    expect(mockBragiApi.playTrack).toHaveBeenLastCalledWith(TRACK_C, queue, 2);
    expect(useAppStore.getState().player.queue_index).toBe(2);

    // At end of queue with repeat_mode === 'off': stops and does not call playTrack again.
    mockBragiApi.playTrack.mockClear();
    await useAppStore.getState().playNext();
    expect(mockBragiApi.playTrack).not.toHaveBeenCalled();
    expect(useAppStore.getState().player.queue_index).toBe(2);

    // At end of queue with repeat_mode === 'all': wraps to 0.
    useAppStore.setState({
      player: makePlayer({
        current_track: TRACK_C,
        queue,
        queue_index: 2,
        repeat_mode: 'all',
        shuffle: false,
      }),
    });
    await useAppStore.getState().playNext();
    expect(mockBragiApi.playTrack).toHaveBeenLastCalledWith(TRACK_A, queue, 0);
    expect(useAppStore.getState().player.queue_index).toBe(0);

    // Shuffle on a 2-track queue never picks the current index even if Math.random() lands on it.
    const twoQueue = [TRACK_A, TRACK_B];
    useAppStore.setState({
      player: makePlayer({
        current_track: TRACK_A,
        queue: twoQueue,
        queue_index: 0,
        shuffle: true,
      }),
    });
    const randomSpy = vi.spyOn(Math, 'random');
    randomSpy.mockReturnValueOnce(0.0); // floor(0 * 2) === 0 -> bumped to 1
    await useAppStore.getState().playNext();
    expect(useAppStore.getState().player.queue_index).toBe(1);

    randomSpy.mockReturnValueOnce(0.99); // floor(0.99 * 2) === 1 -> bumped to 0
    await useAppStore.getState().playNext();
    expect(useAppStore.getState().player.queue_index).toBe(0);
  });

  it('playPrev seeks to 0 when position_secs > 3.5 and otherwise moves to queue_index - 1', async () => {
    const queue = [TRACK_A, TRACK_B];
    useAppStore.setState({
      player: makePlayer({
        current_track: TRACK_B,
        queue,
        queue_index: 1,
        position_secs: 12.4,
      }),
    });

    await useAppStore.getState().playPrev();
    expect(mockBragiApi.seekTo).toHaveBeenCalledWith(0);
    expect(mockBragiApi.playTrack).not.toHaveBeenCalled();
    expect(useAppStore.getState().player.position_secs).toBe(0);

    mockBragiApi.seekTo.mockClear();
    useAppStore.setState({
      player: makePlayer({
        current_track: TRACK_B,
        queue,
        queue_index: 1,
        position_secs: 2.0,
      }),
    });

    await useAppStore.getState().playPrev();
    expect(mockBragiApi.seekTo).not.toHaveBeenCalled();
    expect(mockBragiApi.playTrack).toHaveBeenCalledWith(TRACK_A, queue, 0);
    expect(useAppStore.getState().player.queue_index).toBe(0);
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

  it('repeat_one_seeks_to_zero_and_resumes_when_paused_at_eof', async () => {
    await useAppStore.getState().init();
    const queue = [TRACK_A, TRACK_B];
    useAppStore.setState({
      player: makePlayer({
        current_track: TRACK_A,
        queue,
        queue_index: 0,
        repeat_mode: 'one',
        is_playing: false,
        position_secs: TRACK_A.duration_secs,
      }),
    });

    eventHandlers.get('player:ended')?.({ payload: undefined });

    await vi.waitFor(() => {
      expect(mockBragiApi.togglePlayPause).toHaveBeenCalledTimes(1);
    });

    expect(mockBragiApi.seekTo).toHaveBeenCalledTimes(1);
    expect(mockBragiApi.seekTo).toHaveBeenCalledWith(0);
    expect(mockBragiApi.seekTo.mock.invocationCallOrder[0]).toBeLessThan(
      mockBragiApi.togglePlayPause.mock.invocationCallOrder[0],
    );
    expect(useAppStore.getState().player.position_secs).toBe(0);
    expect(useAppStore.getState().player.is_playing).toBe(true);
  });

  it('repeat_one_does_not_double_toggle_if_already_playing', async () => {
    await useAppStore.getState().init();
    const queue = [TRACK_A];
    useAppStore.setState({
      player: makePlayer({
        current_track: TRACK_A,
        queue,
        queue_index: 0,
        repeat_mode: 'one',
        is_playing: false,
        position_secs: TRACK_A.duration_secs,
      }),
    });

    mockBragiApi.seekTo.mockResolvedValueOnce(
      makePlayer({
        current_track: TRACK_A,
        queue,
        queue_index: 0,
        repeat_mode: 'one',
        is_playing: true,
        position_secs: 0,
      }),
    );

    eventHandlers.get('player:ended')?.({ payload: undefined });

    await vi.waitFor(() => {
      expect(mockBragiApi.seekTo).toHaveBeenCalledWith(0);
    });
    await new Promise((resolve) => setTimeout(resolve, 0));

    expect(mockBragiApi.togglePlayPause).not.toHaveBeenCalled();
    expect(useAppStore.getState().player.is_playing).toBe(true);
  });

  it('repeat_off_advances_to_next_track_on_player_ended', async () => {
    await useAppStore.getState().init();
    const queue = [TRACK_A, TRACK_B];
    useAppStore.setState({
      player: makePlayer({
        current_track: TRACK_A,
        queue,
        queue_index: 0,
        repeat_mode: 'off',
        is_playing: false,
        position_secs: TRACK_A.duration_secs,
      }),
    });

    eventHandlers.get('player:ended')?.({ payload: undefined });

    await vi.waitFor(() => {
      expect(mockBragiApi.playTrack).toHaveBeenCalledWith(TRACK_B, queue, 1);
    });

    expect(mockBragiApi.seekTo).not.toHaveBeenCalled();
    expect(mockBragiApi.togglePlayPause).not.toHaveBeenCalled();
    expect(useAppStore.getState().player.current_track).toEqual(TRACK_B);
    expect(useAppStore.getState().player.queue_index).toBe(1);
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

    let resolveSeek!: (value: PlayerStateSnapshot) => void;
    mockBragiApi.seekTo.mockImplementationOnce(
      () =>
        new Promise<PlayerStateSnapshot>((resolve) => {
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
      makePlayer({
        current_track: TRACK_A,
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
    mockBragiApi.setVolume.mockResolvedValueOnce(makePlayer({ volume_percent: 28 }));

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
});
