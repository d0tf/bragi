// @vitest-environment happy-dom
import { act, cleanup, createEvent, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useAppStore } from '@/stores/appStore';
import { PlayerBar } from '@/components/player/PlayerBar';
import type { AppConfig, TrackItem } from '@/types/bragi';

const SAMPLE_TRACK: TrackItem = {
  video_id: 'dQw4w9WgXcQ',
  title: 'Isolated Tick Song',
  artist: 'Tick Artist • 1M plays',
  artist_id: 'UC_TICK_01',
  album: 'Tick Album',
  duration_secs: 200,
  thumbnail_url: '',
};

function makeConfig(overrides: {
  precise_volume?: Partial<AppConfig['precise_volume']>;
} = {}): AppConfig {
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
      ...overrides.precise_volume,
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

describe('PlayerBar', () => {
  const origState = {
    togglePlayPause: useAppStore.getState().togglePlayPause,
    playNext: useAppStore.getState().playNext,
    playPrev: useAppStore.getState().playPrev,
    seekTo: useAppStore.getState().seekTo,
    setVolume: useAppStore.getState().setVolume,
    stepVolume: useAppStore.getState().stepVolume,
    switchQuality: useAppStore.getState().switchQuality,
    toggleShuffle: useAppStore.getState().toggleShuffle,
    cycleRepeat: useAppStore.getState().cycleRepeat,
    setLyricsOpen: useAppStore.getState().setLyricsOpen,
    openStage: useAppStore.getState().openStage,
    setQueueOpen: useAppStore.getState().setQueueOpen,
    openArtist: useAppStore.getState().openArtist,
    toggleLikeTrack: useAppStore.getState().toggleLikeTrack,
    copyShareLink: useAppStore.getState().copyShareLink,
  };

  beforeEach(() => {
    vi.clearAllMocks();
    useAppStore.setState({
      seekPreviewSecs: null,
      authModalOpen: false,
      lyricsOpen: false,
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
        current_track: SAMPLE_TRACK,
        queue: [SAMPLE_TRACK],
        queue_index: 0,
        is_playing: true,
        is_buffering: false,
        position_secs: 10,
        duration_secs: 200,
        volume_percent: 50,
        is_muted: false,
        repeat_mode: 'off',
        shuffle: false,
        active_stream: {
          itag: 251,
          codec: 'opus',
          bitrate_kbps: 160,
          sample_rate: 48000,
          quality_label: 'High',
          source: 'rustypipe',
        },
        sponsor_segments: [],
      },
      ...origState,
    });
  });

  afterEach(() => {
    useAppStore.setState(origState);
    cleanup();
    vi.restoreAllMocks();
  });

  it('updates seekbar and time readout cleanly on player:tick position changes', () => {
    render(<PlayerBar />);

    expect(screen.getByText('Isolated Tick Song')).toBeTruthy();
    expect(screen.getByText('0:10 / 3:20')).toBeTruthy();
    const seekInput = screen.getByRole('slider', { name: 'Seek position' }) as HTMLInputElement;
    expect(seekInput.value).toBe('10');

    act(() => {
      const prev = useAppStore.getState().player;
      useAppStore.setState({
        player: {
          ...prev,
          position_secs: 45,
        },
      });
    });

    expect(screen.getByText('0:45 / 3:20')).toBeTruthy();
    expect(seekInput.value).toBe('45');
  });

  it('dispatches playback and volume shortcuts while suppressing editable and switch Space targets', () => {
    const togglePlayPauseSpy = vi.fn(async () => {});
    const playNextSpy = vi.fn(async () => {});
    const playPrevSpy = vi.fn(async () => {});
    const seekToSpy = vi.fn(async () => {});
    const setVolumeSpy = vi.fn(async () => {});
    const stepVolumeSpy = vi.fn(async () => {});
    const toggleShuffleSpy = vi.fn(async () => {});
    const cycleRepeatSpy = vi.fn(async () => {});
    const setLyricsOpenSpy = vi.fn();
    const openStageSpy = vi.fn();
    const setQueueOpenSpy = vi.fn();

    useAppStore.setState({
      togglePlayPause: togglePlayPauseSpy,
      playNext: playNextSpy,
      playPrev: playPrevSpy,
      seekTo: seekToSpy,
      setVolume: setVolumeSpy,
      stepVolume: stepVolumeSpy,
      toggleShuffle: toggleShuffleSpy,
      cycleRepeat: cycleRepeatSpy,
      setLyricsOpen: setLyricsOpenSpy,
      openStage: openStageSpy,
      setQueueOpen: setQueueOpenSpy,
    });

    render(
      <div>
        <input aria-label="Test input" />
        <button type="button" role="switch" aria-checked="false">
          Toggle switch
        </button>
        <PlayerBar />
      </div>,
    );

    // Space toggles play/pause on window
    fireEvent.keyDown(window, { key: ' ', code: 'Space' });
    expect(togglePlayPauseSpy).toHaveBeenCalledTimes(1);

    // Space on a switch role must NOT hijack togglePlayPause
    const switchBtn = screen.getByRole('switch');
    fireEvent.keyDown(switchBtn, { key: ' ', code: 'Space' });
    expect(togglePlayPauseSpy).toHaveBeenCalledTimes(1);

    // Shortcuts inside an editable input must be suppressed
    const input = screen.getByLabelText('Test input');
    fireEvent.keyDown(input, { key: 'm', code: 'KeyM' });
    expect(setVolumeSpy).not.toHaveBeenCalled();

    // Standard playback shortcuts work
    fireEvent.keyDown(window, { key: 'm', code: 'KeyM' });
    expect(setVolumeSpy).toHaveBeenCalledWith(50, true);

    fireEvent.keyDown(window, { key: 'ArrowRight', code: 'ArrowRight' });
    expect(seekToSpy).toHaveBeenCalledWith(15);

    fireEvent.keyDown(window, { key: 'ArrowLeft', code: 'ArrowLeft' });
    expect(seekToSpy).toHaveBeenCalledWith(5);

    fireEvent.keyDown(window, { key: 'ArrowRight', code: 'ArrowRight', shiftKey: true });
    expect(playNextSpy).toHaveBeenCalledTimes(1);

    fireEvent.keyDown(window, { key: 'ArrowLeft', code: 'ArrowLeft', shiftKey: true });
    expect(playPrevSpy).toHaveBeenCalledTimes(1);

    // KeyL opens Lyrics when closed, switches Cover -> Lyrics, and closes only when already on Lyrics
    fireEvent.keyDown(window, { key: 'l', code: 'KeyL' });
    expect(openStageSpy).toHaveBeenNthCalledWith(1, 'lyrics');
    expect(setLyricsOpenSpy).not.toHaveBeenCalled();

    useAppStore.setState({ lyricsOpen: true, stageMode: 'cover' });
    fireEvent.keyDown(window, { key: 'l', code: 'KeyL' });
    expect(openStageSpy).toHaveBeenNthCalledWith(2, 'lyrics');
    expect(setLyricsOpenSpy).not.toHaveBeenCalled();

    useAppStore.setState({ lyricsOpen: true, stageMode: 'lyrics' });
    fireEvent.keyDown(window, { key: 'l', code: 'KeyL' });
    expect(setLyricsOpenSpy).toHaveBeenCalledWith(false);
    useAppStore.setState({ lyricsOpen: false, stageMode: 'lyrics' });

    fireEvent.keyDown(window, { key: 'q', code: 'KeyQ' });
    expect(setQueueOpenSpy).toHaveBeenCalledWith(true);

    fireEvent.keyDown(window, { key: 's', code: 'KeyS' });
    expect(toggleShuffleSpy).toHaveBeenCalledTimes(1);

    fireEvent.keyDown(window, { key: 'r', code: 'KeyR' });
    expect(cycleRepeatSpy).toHaveBeenCalledTimes(1);

    // ArrowUp / ArrowDown step volume when arrows_shortcut is enabled
    fireEvent.keyDown(window, { key: 'ArrowUp', code: 'ArrowUp' });
    fireEvent.keyDown(window, { key: 'ArrowDown', code: 'ArrowDown' });
    expect(stepVolumeSpy).toHaveBeenNthCalledWith(1, true);
    expect(stepVolumeSpy).toHaveBeenNthCalledWith(2, false);

    // Suppress all shortcuts while AuthModal is open
    useAppStore.setState({ authModalOpen: true });
    fireEvent.keyDown(window, { key: ' ', code: 'Space' });
    expect(togglePlayPauseSpy).toHaveBeenCalledTimes(1);
  });

  it('handles wheel volume, quality menu selection/outside click, and stage/artist actions', () => {
    const stepVolumeSpy = vi.fn(async () => {});
    const switchQualitySpy = vi.fn(async () => {});
    const openStageSpy = vi.fn();
    const setLyricsOpenSpy = vi.fn();
    const openArtistSpy = vi.fn(async () => {});
    const toggleLikeSpy = vi.fn(async () => {});
    const copyShareSpy = vi.fn(async () => {});

    useAppStore.setState({
      stepVolume: stepVolumeSpy,
      switchQuality: switchQualitySpy,
      openStage: openStageSpy,
      setLyricsOpen: setLyricsOpenSpy,
      openArtist: openArtistSpy,
      toggleLikeTrack: toggleLikeSpy,
      copyShareLink: copyShareSpy,
    });

    const { container } = render(<PlayerBar />);
    const footer = container.querySelector('footer') as HTMLElement;

    // Wheel up/down steps volume; Ctrl+wheel and Meta+wheel are ignored
    fireEvent.wheel(footer, { deltaY: -100 });
    fireEvent.wheel(footer, { deltaY: 100 });
    const ctrlWheel = createEvent.wheel(footer, { deltaY: -100, bubbles: true, cancelable: true });
    Object.defineProperty(ctrlWheel, 'ctrlKey', { value: true });
    fireEvent(footer, ctrlWheel);
    const metaWheel = createEvent.wheel(footer, { deltaY: -100, bubbles: true, cancelable: true });
    Object.defineProperty(metaWheel, 'metaKey', { value: true });
    fireEvent(footer, metaWheel);
    expect(stepVolumeSpy).toHaveBeenCalledTimes(2);
    expect(stepVolumeSpy).toHaveBeenNthCalledWith(1, true);
    expect(stepVolumeSpy).toHaveBeenNthCalledWith(2, false);

    // Quality popover opens, closes on outside click, and invokes switchQuality on option click
    const qualityBtn = screen.getByRole('button', { name: 'Audio stream quality' });
    expect(screen.getByText('opus 160k')).toBeTruthy();
    fireEvent.click(qualityBtn);
    expect(screen.getByText('Audio quality')).toBeTruthy();

    fireEvent.mouseDown(document.body);
    expect(screen.queryByText('Audio quality')).toBeNull();

    fireEvent.click(qualityBtn);
    fireEvent.click(screen.getByText('Data saver'));
    expect(switchQualitySpy).toHaveBeenCalledWith('low');
    expect(screen.queryByText('Audio quality')).toBeNull();

    // Artist, Like, Share, and bar click -> Cover Stage
    fireEvent.click(screen.getByRole('button', { name: 'Tick Artist' }));
    expect(openArtistSpy).toHaveBeenCalledWith('Tick Artist • 1M plays', 'UC_TICK_01');

    fireEvent.click(screen.getByRole('button', { name: 'Add to liked songs' }));
    expect(toggleLikeSpy).toHaveBeenCalledWith(SAMPLE_TRACK);

    fireEvent.click(screen.getByRole('button', { name: 'Copy link' }));
    expect(copyShareSpy).toHaveBeenCalledWith('https://bragi.teamtom.club/listen?v=dQw4w9WgXcQ');

    fireEvent.click(footer);
    expect(openStageSpy).toHaveBeenCalledWith('cover');

    act(() => {
      useAppStore.setState({ lyricsOpen: true });
    });
    fireEvent.click(footer);
    expect(setLyricsOpenSpy).toHaveBeenCalledWith(false);
  });
});
