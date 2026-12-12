// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AppConfig, LyricsResult, TrackItem } from '@/types/bragi';

const mockResolveAmbientVideo = vi.fn(async () => null);
const mockGetSyncedLyrics = vi.fn(async () => null);
const mockSeekTo = vi.fn(async () => {});
const mockLoadLyrics = vi.fn(async () => {});
const mockTogglePlayPause = vi.fn(async () => {});
const mockPlayNext = vi.fn(async () => {});
const mockPlayPrev = vi.fn(async () => {});
const mockToggleShuffle = vi.fn(async () => {});
const mockCycleRepeat = vi.fn(async () => {});
const mockToggleLikeTrack = vi.fn(async () => {});
const mockCopyShareLink = vi.fn(async () => {});
const mockUpdateConfig = vi.fn(async () => {});

vi.mock('@/lib/tauri', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/tauri')>();
  return {
    ...actual,
    bragiApi: {
      ...actual.bragiApi,
      resolveAmbientVideo: mockResolveAmbientVideo,
      getSyncedLyrics: mockGetSyncedLyrics,
    },
  };
});

const { useAppStore } = await import('@/stores/appStore');
const { LyricsStage } = await import('@/components/overlays/LyricsStage');

const TRACK: TrackItem = {
  video_id: 'HBuKgYt4aeM',
  title: 'DUNE',
  artist: 'Hachi',
  album: 'VOCALOID',
  duration_secs: 240,
  thumbnail_url: 'https://i.ytimg.com/vi/HBuKgYt4aeM/hqdefault.jpg',
};

function makeConfig(overrides: Partial<AppConfig['synced_lyrics']> = {}): AppConfig {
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
      show_time_codes: true,
      show_inexact: true,
      ambient_backdrop: false,
      show_romanization: true,
      ...overrides,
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

const WORD_SYNCED_LYRICS: LyricsResult = {
  provider: 'lrclib',
  title: 'DUNE',
  artist: 'Hachi',
  synced: true,
  inexact: false,
  instrumental: false,
  plain_text: null,
  lines: [
    {
      time_ms: 10000,
      duration_ms: 4000,
      text: 'Suna no wakusei',
      romanized: 'Planet of sand',
      words: [
        { time_ms: 10000, end_ms: 11500, word: 'Suna' },
        { time_ms: 11500, end_ms: 12500, word: 'no' },
        { time_ms: 12500, end_ms: 14000, word: 'wakusei' },
      ],
    },
    {
      time_ms: 20000,
      duration_ms: 4000,
      text: 'Second verse line',
      romanized: null,
      words: [],
    },
  ],
};

describe('LyricsStage', () => {
  const origSeekTo = useAppStore.getState().seekTo;
  const origLoadLyrics = useAppStore.getState().loadLyrics;
  const origTogglePlayPause = useAppStore.getState().togglePlayPause;
  const origPlayNext = useAppStore.getState().playNext;
  const origPlayPrev = useAppStore.getState().playPrev;
  const origToggleShuffle = useAppStore.getState().toggleShuffle;
  const origCycleRepeat = useAppStore.getState().cycleRepeat;
  const origToggleLikeTrack = useAppStore.getState().toggleLikeTrack;
  const origCopyShareLink = useAppStore.getState().copyShareLink;
  const origUpdateConfig = useAppStore.getState().updateConfig;

  beforeEach(() => {
    vi.clearAllMocks();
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
      lyricsOpen: true,
      stageMode: 'lyrics',
      queueOpen: false,
      config: makeConfig(),
      libraryData: {
        liked_tracks: [],
        playlists: [],
        history: [],
        local_recent: [],
        sync_notice: null,
      },
      player: {
        ...useAppStore.getState().player,
        current_track: TRACK,
        is_playing: true,
        is_buffering: false,
        position_secs: 11,
        duration_secs: 240,
        repeat_mode: 'off',
        shuffle: false,
      },
      lyrics: WORD_SYNCED_LYRICS,
      lyricsLoading: false,
      seekPreviewSecs: null,
      seekTo: mockSeekTo,
      loadLyrics: mockLoadLyrics,
      togglePlayPause: mockTogglePlayPause,
      playNext: mockPlayNext,
      playPrev: mockPlayPrev,
      toggleShuffle: mockToggleShuffle,
      cycleRepeat: mockCycleRepeat,
      toggleLikeTrack: mockToggleLikeTrack,
      copyShareLink: mockCopyShareLink,
      updateConfig: mockUpdateConfig,
    });
  });

  afterEach(() => {
    useAppStore.setState({
      lyricsOpen: false,
      seekTo: origSeekTo,
      loadLyrics: origLoadLyrics,
      togglePlayPause: origTogglePlayPause,
      playNext: origPlayNext,
      playPrev: origPlayPrev,
      toggleShuffle: origToggleShuffle,
      cycleRepeat: origCycleRepeat,
      toggleLikeTrack: origToggleLikeTrack,
      copyShareLink: origCopyShareLink,
      updateConfig: origUpdateConfig,
    });
    cleanup();
    vi.restoreAllMocks();
  });

  it('renders nothing when closed or without a current track', () => {
    useAppStore.setState({ lyricsOpen: false });
    const { container, rerender } = render(<LyricsStage />);
    expect(container.firstChild).toBeNull();

    useAppStore.setState({
      lyricsOpen: true,
      player: { ...useAppStore.getState().player, current_track: null },
    });
    rerender(<LyricsStage />);
    expect(container.firstChild).toBeNull();
  });

  it('renders word-synced karaoke lines, romanization, seek-on-click, and manual scroll recovery', () => {
    const { container } = render(<LyricsStage />);

    expect(screen.getByRole('dialog', { name: 'Lyrics stage' })).toBeTruthy();
    expect(screen.getByText('Word-synced')).toBeTruthy();
    expect(screen.getByText('Suna')).toBeTruthy();
    expect(screen.getByText('wakusei')).toBeTruthy();
    expect(screen.getByText('Planet of sand')).toBeTruthy();
    expect(screen.getByText('0:10')).toBeTruthy();

    // Clicking a lyric line seeks directly to that line's timestamp
    fireEvent.click(screen.getByRole('button', { name: /second verse line/i }));
    expect(mockSeekTo).toHaveBeenCalledWith(20);

    // Manual wheel scroll pauses auto-scroll and shows "Back to live line"
    const scrollContainer = container.querySelector('[data-lyrics-scroll="true"]') as HTMLDivElement;
    fireEvent.wheel(scrollContainer);
    const backBtn = screen.getByRole('button', { name: 'Back to live line' });
    expect(backBtn).toBeTruthy();

    fireEvent.click(backBtn);
    expect(screen.queryByRole('button', { name: 'Back to live line' })).toBeNull();
  });

  it('switches between Cover and Lyrics modes, controls transport, and closes on Escape', () => {
    render(<LyricsStage />);

    // Switch to Cover mode
    fireEvent.click(screen.getByRole('button', { name: 'Cover' }));
    expect(useAppStore.getState().stageMode).toBe('cover');
    expect(screen.getByRole('dialog', { name: 'Now playing cover stage' })).toBeTruthy();

    // Cover mode exposes Shuffle & Repeat transport controls
    fireEvent.click(screen.getByRole('button', { name: 'Shuffle' }));
    expect(mockToggleShuffle).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole('button', { name: 'Repeat: off' }));
    expect(mockCycleRepeat).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole('button', { name: 'Add to liked songs' }));
    expect(mockToggleLikeTrack).toHaveBeenCalledWith(TRACK);

    fireEvent.click(screen.getByRole('button', { name: 'Copy link' }));
    expect(mockCopyShareLink).toHaveBeenCalledWith('https://bragi.teamtom.club/listen?v=HBuKgYt4aeM');

    // Escape closes stage cleanly
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(useAppStore.getState().lyricsOpen).toBe(false);
  });

  it('handles instrumental, plain-text, and missing-lyrics provider switching states', () => {
    useAppStore.setState({
      lyrics: {
        provider: 'lrclib',
        title: 'DUNE',
        artist: 'Hachi',
        synced: false,
        inexact: false,
        instrumental: true,
        lines: [],
        plain_text: null,
      },
    });
    render(<LyricsStage />);
    expect(screen.getByText('Instrumental track')).toBeTruthy();

    act(() => {
      useAppStore.setState({
        lyrics: {
          provider: 'ytmusic',
          title: 'DUNE',
          artist: 'Hachi',
          synced: false,
          inexact: false,
          instrumental: false,
          lines: [],
          plain_text: 'Plain line one\nPlain line two',
          romanized_plain_text: 'Romanized one\nRomanized two',
        },
      });
    });
    expect(screen.getByText('Plain lyrics')).toBeTruthy();
    expect(screen.getByText('Plain line one')).toBeTruthy();
    expect(screen.getByText('Romanized one')).toBeTruthy();

    act(() => {
      useAppStore.setState({ lyrics: null });
    });
    expect(screen.getByText('No lyrics found')).toBeTruthy();

    // Switch lyrics provider via toolbar
    fireEvent.click(screen.getByRole('button', { name: 'YouTube Music' }));
    expect(mockLoadLyrics).toHaveBeenCalledWith('ytmusic');
  });
});
