// @vitest-environment happy-dom
import { act, cleanup, createEvent, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppConfig, TrackItem } from '@/types/bragi';

const mockSetZoom = vi.fn(async () => {});
const mockListen = vi.fn(async () => () => {});

vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: () => ({
    setZoom: mockSetZoom,
  }),
}));

vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    isMaximized: async () => false,
    onResized: async () => () => {},
    onFocusChanged: async () => () => {},
    isVisible: async () => true,
    isMinimized: async () => false,
    minimize: async () => {},
    toggleMaximize: async () => {},
    close: async () => {},
  }),
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: mockListen,
}));

vi.mock('@tauri-apps/plugin-opener', () => ({
  openUrl: vi.fn(async () => {}),
}));

vi.mock('@/lib/tauri', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/tauri')>();
  return {
    ...actual,
    bragiApi: {
      ...actual.bragiApi,
      getAudioCacheStats: vi.fn(async () => ({
        entry_count: 0,
        total_bytes: 0,
        max_bytes: 512 * 1024 * 1024,
        cache_dir: 'C:\\cache',
      })),
      listAudioOutputDevices: vi.fn(async () => []),
      getLibraryData: vi.fn(async () => ({
        liked_tracks: [],
        playlists: [],
        history: [],
        local_recent: [],
        sync_notice: null,
      })),
    },
  };
});

const { useAppStore } = await import('@/stores/appStore');
const { default: App } = await import('@/App');

const SAMPLE_TRACK: TrackItem = {
  video_id: 'appVid001',
  title: 'App Stage Track',
  artist: 'App Artist',
  album: 'App Album',
  duration_secs: 200,
  thumbnail_url: '',
};

function makeConfig(): AppConfig {
  return {
    general: {
      minimize_to_tray: false,
      close_to_tray: false,
      start_at_login: false,
      resume_last_session: true,
      auto_discover_radio: true,
    },
    appearance: { theme: 'skald-dark' },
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

describe('App', () => {
  const origActions = {
    init: useAppStore.getState().init,
    refreshCurrentView: useAppStore.getState().refreshCurrentView,
    loadHome: useAppStore.getState().loadHome,
    loadLibrary: useAppStore.getState().loadLibrary,
  };

  beforeEach(() => {
    vi.clearAllMocks();
    document.documentElement.removeAttribute('data-shortcut-capture');
    window.matchMedia = vi.fn().mockImplementation((query: string) => ({
      matches: query.includes('prefers-reduced-motion'),
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }));

    useAppStore.setState({
      initialized: true,
      activeTab: 'home',
      navHistory: [{ activeTab: 'home', activeCollection: null }],
      navIndex: 0,
      activeCollection: null,
      collectionLoading: false,
      lyricsOpen: false,
      stageMode: 'lyrics',
      queueOpen: false,
      authModalOpen: false,
      sidebarCollapsed: false,
      uiZoom: 1,
      zoomHudValue: null,
      shareToast: null,
      homeSyncError: null,
      sponsorToast: null,
      config: makeConfig(),
      auth: {
        is_logged_in: false,
        account_name: null,
        account_handle: null,
        avatar_url: null,
      },
      homeShelves: [
        {
          title: 'Quick picks',
          subtitle: 'Start radio',
          items: [
            {
              id: SAMPLE_TRACK.video_id,
              title: SAMPLE_TRACK.title,
              subtitle: SAMPLE_TRACK.artist,
              thumbnail_url: '',
              kind: 'track',
              video_id: SAMPLE_TRACK.video_id,
            },
          ],
        },
      ],
      homeLoading: false,
      libraryData: {
        liked_tracks: [],
        playlists: [],
        history: [],
        local_recent: [],
        sync_notice: null,
      },
      player: {
        ...useAppStore.getState().player,
        current_track: SAMPLE_TRACK,
        queue: [SAMPLE_TRACK],
        queue_index: 0,
        error_message: null,
      },
      init: vi.fn(async () => {}),
      refreshCurrentView: vi.fn(async () => {}),
      loadHome: vi.fn(async () => {}),
      loadLibrary: vi.fn(async () => {}),
    });
  });

  afterEach(() => {
    document.documentElement.removeAttribute('data-shortcut-capture');
    useAppStore.setState(origActions);
    cleanup();
    vi.restoreAllMocks();
  });

  it('calls init on mount, syncs zoom, and handles global keyboard/mouse shortcuts', async () => {
    const initSpy = vi.fn(async () => {});
    const refreshSpy = vi.fn(async () => {});
    useAppStore.setState({ init: initSpy, refreshCurrentView: refreshSpy });

    render(<App />);
    expect(initSpy).toHaveBeenCalledTimes(1);
    expect(screen.getAllByText('App Stage Track').length).toBeGreaterThan(0);

    // Ctrl+B toggles sidebar
    fireEvent.keyDown(window, { key: 'b', code: 'KeyB', ctrlKey: true });
    expect(useAppStore.getState().sidebarCollapsed).toBe(true);

    // Ctrl+= / Ctrl+- / Ctrl+0 control uiZoom and show Zoom HUD
    fireEvent.keyDown(window, { key: '=', code: 'Equal', ctrlKey: true });
    expect(useAppStore.getState().uiZoom).toBe(1.1);
    expect(screen.getByText('Zoom 110%')).toBeTruthy();
    await waitFor(() => expect(mockSetZoom).toHaveBeenCalledWith(1.1));

    fireEvent.keyDown(window, { key: '0', code: 'Digit0', ctrlKey: true });
    expect(useAppStore.getState().uiZoom).toBe(1);
    expect(screen.getByText('Zoom 100%')).toBeTruthy();

    // Ctrl+R calls refreshCurrentView
    fireEvent.keyDown(window, { key: 'r', code: 'KeyR', ctrlKey: true });
    expect(refreshSpy).toHaveBeenCalledTimes(1);

    // Ctrl+, closes lyrics and navigates to lazy-loaded SettingsPage
    act(() => {
      useAppStore.setState({ lyricsOpen: true });
    });
    fireEvent.keyDown(window, { key: ',', code: 'Comma', ctrlKey: true });
    expect(useAppStore.getState().activeTab).toBe('settings');
    expect(useAppStore.getState().lyricsOpen).toBe(false);
    expect(await screen.findByRole('heading', { name: 'Settings' })).toBeTruthy();

    // Alt+ArrowLeft / Mouse5 navigate back and forward in navHistory
    fireEvent.keyDown(window, { key: 'ArrowLeft', altKey: true });
    expect(useAppStore.getState().activeTab).toBe('home');

    fireEvent.mouseUp(window, { button: 4 });
    expect(useAppStore.getState().activeTab).toBe('settings');

    // Ctrl+Wheel prevents native WebView2 zoom
    const ctrlWheel = createEvent.wheel(window, { deltaY: -100, bubbles: true, cancelable: true });
    Object.defineProperty(ctrlWheel, 'ctrlKey', { value: true });
    fireEvent(window, ctrlWheel);
    expect(ctrlWheel.defaultPrevented).toBe(true);

    // Shortcut capture suppresses global app shortcuts
    document.documentElement.setAttribute('data-shortcut-capture', 'true');
    const prevCollapsed = useAppStore.getState().sidebarCollapsed;
    fireEvent.keyDown(window, { key: 'b', code: 'KeyB', ctrlKey: true });
    expect(useAppStore.getState().sidebarCollapsed).toBe(prevCollapsed);
  });

  it('resolves React.lazy routes and overlays cleanly inside Suspense and displays status banners', async () => {
    render(<App />);

    // Error banner, shareToast, and homeSyncError status regions
    act(() => {
      useAppStore.setState({
        player: { ...useAppStore.getState().player, error_message: 'Playback stalled' },
        shareToast: 'Link copied',
        homeSyncError: 'Sync timed out',
      });
    });
    expect(screen.getByText('Playback stalled')).toBeTruthy();
    expect(screen.getByText('Link copied')).toBeTruthy();
    expect(screen.getByText('Sync timed out')).toBeTruthy();

    // Lazy LibraryPage
    act(() => {
      useAppStore.getState().setActiveTab('library');
    });
    expect(await screen.findByRole('heading', { name: 'Library' })).toBeTruthy();

    // Lazy CollectionPage
    act(() => {
      useAppStore.setState({
        activeCollection: {
          id: 'MPREb_LAZY',
          title: 'Lazy Loaded Album',
          subtitle: 'Lazy Artist',
          thumbnail_url: '',
          kind: 'album',
          tracks: [SAMPLE_TRACK],
        },
      });
    });
    expect(await screen.findByRole('heading', { name: 'Lazy Loaded Album' })).toBeTruthy();

    // Lazy AuthModal
    act(() => {
      useAppStore.setState({ authModalOpen: true });
    });
    expect(await screen.findByRole('button', { name: /sign in with youtube music/i })).toBeTruthy();

    // Lazy LyricsStage
    act(() => {
      useAppStore.setState({ authModalOpen: false, lyricsOpen: true, stageMode: 'lyrics' });
    });
    expect(await screen.findByRole('dialog', { name: 'Lyrics stage' })).toBeTruthy();
  });
});
