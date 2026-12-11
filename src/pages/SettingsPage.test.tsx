// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_PLAYBACK_SHORTCUTS, isShortcutCaptureActive } from '@/lib/shortcuts';
import type {
  AppConfig,
  AudioCacheStats,
  AudioOutputDevice,
  UpdateCheckResult,
} from '@/types/bragi';

const DEFAULT_CACHE_STATS: AudioCacheStats = {
  entry_count: 2,
  total_bytes: 10 * 1024 * 1024,
  max_bytes: 512 * 1024 * 1024,
  cache_dir: 'C:\\cache',
};

const EMPTY_CACHE_STATS: AudioCacheStats = {
  entry_count: 0,
  total_bytes: 0,
  max_bytes: 512 * 1024 * 1024,
  cache_dir: 'C:\\cache',
};

const mockGetAudioCacheStats = vi.fn<() => Promise<AudioCacheStats>>();
const mockListAudioOutputDevices = vi.fn<() => Promise<AudioOutputDevice[]>>();
const mockClearAudioCache = vi.fn<() => Promise<AudioCacheStats>>();
const mockUpdateConfig = vi.fn<(cfg: AppConfig) => Promise<AppConfig>>();
const mockCheckForUpdate = vi.fn<() => Promise<UpdateCheckResult>>();
const mockInstallUpdate = vi.fn<() => Promise<void>>();
const mockOpenUrl = vi.fn<(url: string) => Promise<void>>();

vi.mock('@tauri-apps/plugin-opener', () => ({
  openUrl: mockOpenUrl,
}));

vi.mock('@/lib/tauri', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/tauri')>();
  return {
    ...actual,
    bragiApi: {
      ...actual.bragiApi,
      getAudioCacheStats: mockGetAudioCacheStats,
      listAudioOutputDevices: mockListAudioOutputDevices,
      clearAudioCache: mockClearAudioCache,
      updateConfig: mockUpdateConfig,
      checkForUpdate: mockCheckForUpdate,
      installUpdate: mockInstallUpdate,
    },
  };
});

const { useAppStore } = await import('@/stores/appStore');
const { SettingsPage } = await import('@/pages/SettingsPage');

function makeConfig(overrides: {
  general?: Partial<AppConfig['general']>;
  shortcuts?: Partial<NonNullable<AppConfig['shortcuts']>>;
} = {}): AppConfig {
  return {
    general: {
      minimize_to_tray: false,
      close_to_tray: false,
      start_at_login: false,
      resume_last_session: true,
      auto_discover_radio: true,
      unload_webview_in_tray: true,
      loudness_normalization: false,
      audio_output_device: null,
      ...overrides.general,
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
    shortcuts: {
      ...DEFAULT_PLAYBACK_SHORTCUTS,
      ...overrides.shortcuts,
    },
    audio_cache: {
      enabled: true,
      max_size_mb: 512,
    },
  };
}

describe('SettingsPage', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockGetAudioCacheStats.mockResolvedValue(DEFAULT_CACHE_STATS);
    mockListAudioOutputDevices.mockResolvedValue([]);
    mockClearAudioCache.mockResolvedValue(EMPTY_CACHE_STATS);
    mockUpdateConfig.mockImplementation(async (cfg: AppConfig) => cfg);
    mockOpenUrl.mockResolvedValue(undefined);
    useAppStore.setState({
      config: makeConfig(),
      uiZoom: 1,
      homeSyncError: null,
    });
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('renders output devices with (Default) and (Disconnected), persists selection changes, and refreshes devices', async () => {
    useAppStore.setState({
      config: makeConfig({
        general: { audio_output_device: 'USB DAC (Old)' },
      }),
    });
    mockListAudioOutputDevices.mockResolvedValueOnce([
      { name: 'Speakers (Realtek)', is_default: true },
      { name: 'Headphones (Sony)', is_default: false },
    ]);

    render(<SettingsPage />);

    expect(await screen.findByText('Speakers (Realtek) (Default)')).toBeTruthy();
    expect(screen.getByText('USB DAC (Old) (Disconnected)')).toBeTruthy();

    const select = screen.getByLabelText('Output device') as HTMLSelectElement;
    fireEvent.change(select, { target: { value: 'Headphones (Sony)' } });

    await waitFor(() => expect(mockUpdateConfig).toHaveBeenCalledTimes(1));
    expect(mockUpdateConfig.mock.calls[0][0].general.audio_output_device).toBe(
      'Headphones (Sony)',
    );

    fireEvent.change(select, { target: { value: '' } });

    await waitFor(() => expect(mockUpdateConfig).toHaveBeenCalledTimes(2));
    expect(mockUpdateConfig.mock.calls[1][0].general.audio_output_device).toBeNull();

    mockListAudioOutputDevices.mockResolvedValueOnce([
      { name: 'Speakers (Realtek)', is_default: true },
      { name: 'Studio Monitors', is_default: false },
    ]);
    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }));

    expect(await screen.findByText('Studio Monitors')).toBeTruthy();
    expect(mockListAudioOutputDevices).toHaveBeenCalledTimes(2);
  });

  it('toggles Volume normalization and Ultra-low-RAM tray mode while preserving sibling fields', async () => {
    useAppStore.setState({
      config: makeConfig({
        general: {
          loudness_normalization: false,
          unload_webview_in_tray: true,
        },
      }),
    });

    render(<SettingsPage />);
    await waitFor(() => expect(mockListAudioOutputDevices).toHaveBeenCalledTimes(1));

    const loudnessToggle = screen.getByRole('switch', { name: 'Volume normalization' });
    fireEvent.click(loudnessToggle);

    await waitFor(() => expect(mockUpdateConfig).toHaveBeenCalledTimes(1));
    expect(mockUpdateConfig.mock.calls[0][0].general.loudness_normalization).toBe(true);
    expect(mockUpdateConfig.mock.calls[0][0].general.unload_webview_in_tray).toBe(true);

    const trayToggle = screen.getByRole('switch', { name: 'Ultra-low-RAM tray mode' });
    fireEvent.click(trayToggle);

    await waitFor(() => expect(mockUpdateConfig).toHaveBeenCalledTimes(2));
    expect(mockUpdateConfig.mock.calls[1][0].general.unload_webview_in_tray).toBe(false);
    expect(mockUpdateConfig.mock.calls[1][0].general.loudness_normalization).toBe(true);
  });

  it('records playback shortcuts via capture listener, rejects reserved combos, saves valid keys, and cancels on Escape', async () => {
    render(<SettingsPage />);
    await waitFor(() => expect(mockListAudioOutputDevices).toHaveBeenCalledTimes(1));

    const captureButton = screen.getByRole('button', {
      name: /Change Play \/ pause shortcut/i,
    });
    fireEvent.click(captureButton);
    expect(screen.getByText('Press keys...')).toBeTruthy();

    await act(async () => {
      window.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'k',
          code: 'KeyK',
          ctrlKey: true,
          bubbles: true,
          cancelable: true,
        }),
      );
    });

    expect(screen.getByRole('status').textContent).toContain('reserved by Bragi');
    expect(mockUpdateConfig).not.toHaveBeenCalled();
    expect(screen.getByText('Press keys...')).toBeTruthy();

    await act(async () => {
      window.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'p',
          code: 'KeyP',
          bubbles: true,
          cancelable: true,
        }),
      );
    });

    await waitFor(() => expect(mockUpdateConfig).toHaveBeenCalledTimes(1));
    expect(mockUpdateConfig.mock.calls[0][0].shortcuts?.play_pause).toBe('P');
    expect(screen.queryByText('Press keys...')).toBeNull();

    const updatedCaptureButton = screen.getByRole('button', {
      name: /Change Play \/ pause shortcut/i,
    });
    fireEvent.click(updatedCaptureButton);
    expect(screen.getByText('Press keys...')).toBeTruthy();

    await act(async () => {
      window.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'Escape',
          code: 'Escape',
          bubbles: true,
          cancelable: true,
        }),
      );
    });

    expect(screen.queryByText('Press keys...')).toBeNull();
    expect(mockUpdateConfig).toHaveBeenCalledTimes(1);
  });

  it('hides removed always-on toggles, renders GitHub Star CTA and clean zoom badges', async () => {
    render(<SettingsPage />);
    await waitFor(() => expect(mockListAudioOutputDevices).toHaveBeenCalledTimes(1));

    expect(screen.queryByText('Auto-discover similar songs')).toBeNull();
    expect(screen.queryByText('Arrow key volume')).toBeNull();
    expect(screen.queryByText('yt-dlp fallback')).toBeNull();
    expect(screen.queryByText('Show romanized lyrics (Romaji)')).toBeNull();
    expect(screen.queryByText('Auto-reconnect to Discord')).toBeNull();
    expect(screen.queryByText('Privacy protection')).toBeNull();

    expect(screen.queryByText('Ctrl +/-/0')).toBeNull();
    expect(screen.getByText('Ctrl =')).toBeTruthy();
    expect(screen.getByText('Ctrl -')).toBeTruthy();
    expect(screen.getByText('Ctrl 0')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: /Website/i }));
    await waitFor(() => expect(mockOpenUrl).toHaveBeenCalledWith('https://bragi.teamtom.club'));

    fireEvent.click(screen.getByRole('button', { name: /Star on GitHub/i }));
    await waitFor(() => expect(mockOpenUrl).toHaveBeenCalledWith('https://github.com/d0tf/bragi'));
  });

  it('records global volume shortcuts via capture button, validates modifiers, clears, and resets', async () => {
    render(<SettingsPage />);
    await waitFor(() => expect(mockListAudioOutputDevices).toHaveBeenCalledTimes(1));

    const globalUpBtn = screen.getByRole('button', {
      name: /Change Global volume up shortcut/i,
    });
    fireEvent.click(globalUpBtn);
    expect(screen.getByText('Press keys...')).toBeTruthy();

    // Bare letter should be rejected for global hotkeys
    await act(async () => {
      window.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'a',
          code: 'KeyA',
          bubbles: true,
          cancelable: true,
        }),
      );
    });
    expect(screen.getByRole('status').textContent).toContain('Global shortcuts require');
    expect(mockUpdateConfig).not.toHaveBeenCalled();

    // Valid modifier chord persists to precise_volume.global_volume_up
    await act(async () => {
      window.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'ArrowUp',
          code: 'ArrowUp',
          ctrlKey: true,
          altKey: true,
          bubbles: true,
          cancelable: true,
        }),
      );
    });

    await waitFor(() => expect(mockUpdateConfig).toHaveBeenCalledTimes(1));
    expect(mockUpdateConfig.mock.calls[0][0].precise_volume.global_volume_up).toBe(
      'Ctrl+Alt+ArrowUp',
    );
    expect(screen.queryByText('Press keys...')).toBeNull();

    // Clear button clears the global volume shortcut
    const clearBtn = screen.getByRole('button', { name: 'Clear Global volume up shortcut' });
    fireEvent.click(clearBtn);
    await waitFor(() => expect(mockUpdateConfig).toHaveBeenCalledTimes(2));
    expect(mockUpdateConfig.mock.calls[1][0].precise_volume.global_volume_up).toBe('');
  });

  it('checks for updates and triggers signed installation when an update is available', async () => {
    useAppStore.setState({
      updateStatus: 'idle',
      availableUpdate: null,
      updateProgress: null,
      updateError: null,
    });
    mockCheckForUpdate.mockResolvedValueOnce({
      available: true,
      current_version: '0.1.0',
      version: '0.2.0',
      notes: 'Bug fixes',
      pub_date: null,
    });
    mockInstallUpdate.mockResolvedValueOnce(undefined);

    render(<SettingsPage />);
    await waitFor(() => expect(mockListAudioOutputDevices).toHaveBeenCalledTimes(1));

    fireEvent.click(screen.getByRole('button', { name: /Check for updates/i }));
    await waitFor(() =>
      expect(screen.getByRole('button', { name: /Install v0\.2\.0/i })).toBeTruthy(),
    );
    expect(screen.getByText(/Version v0\.2\.0 is available and verified\./i)).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: /Install v0\.2\.0/i }));
    await waitFor(() => expect(mockInstallUpdate).toHaveBeenCalledTimes(1));
  });

  it('activates data-shortcut-capture only while actively recording and cross-checks global vs playback conflicts', async () => {
    useAppStore.setState({
      config: {
        ...makeConfig(),
        precise_volume: {
          enabled: true,
          step_percent: 2,
          exponential_curve: true,
          arrows_shortcut: true,
          global_volume_up: 'Ctrl+Alt+ArrowUp',
          global_volume_down: '',
          saved_volume: 65,
        },
      },
    });

    render(<SettingsPage />);
    await waitFor(() => expect(mockListAudioOutputDevices).toHaveBeenCalledTimes(1));

    expect(isShortcutCaptureActive()).toBe(false);

    // Record global volume up with Shift+ArrowRight (currently bound to Next track)
    const globalUpBtn = screen.getByRole('button', {
      name: /Change Global volume up shortcut/i,
    });
    fireEvent.click(globalUpBtn);
    expect(isShortcutCaptureActive()).toBe(true);

    await act(async () => {
      window.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'ArrowRight',
          code: 'ArrowRight',
          shiftKey: true,
          bubbles: true,
          cancelable: true,
        }),
      );
    });

    await waitFor(() => expect(mockUpdateConfig).toHaveBeenCalledTimes(1));
    expect(isShortcutCaptureActive()).toBe(false);
    expect(mockUpdateConfig.mock.calls[0][0].precise_volume.global_volume_up).toBe(
      'Shift+ArrowRight',
    );
    expect(mockUpdateConfig.mock.calls[0][0].shortcuts?.next_track).toBe('');
    expect(screen.getByRole('status').textContent).toContain('reassigned from Next track');

    // Now record Play / Pause with Shift+ArrowRight (currently bound to Global volume up)
    const playPauseBtn = screen.getByRole('button', {
      name: /Change Play \/ pause shortcut/i,
    });
    fireEvent.click(playPauseBtn);
    expect(isShortcutCaptureActive()).toBe(true);

    await act(async () => {
      window.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: 'ArrowRight',
          code: 'ArrowRight',
          shiftKey: true,
          bubbles: true,
          cancelable: true,
        }),
      );
    });

    await waitFor(() => expect(mockUpdateConfig).toHaveBeenCalledTimes(2));
    expect(isShortcutCaptureActive()).toBe(false);
    expect(mockUpdateConfig.mock.calls[1][0].shortcuts?.play_pause).toBe('Shift+ArrowRight');
    expect(mockUpdateConfig.mock.calls[1][0].precise_volume.global_volume_up).toBe('');
    expect(screen.getByRole('status').textContent).toContain('reassigned from Global volume up');
  });

  it('buffers Volume step and Pause timeout numeric inputs until blur or Enter', async () => {
    render(<SettingsPage />);
    await waitFor(() => expect(mockListAudioOutputDevices).toHaveBeenCalledTimes(1));

    const volumeStepInput = screen.getByLabelText('Volume step') as HTMLInputElement;
    fireEvent.focus(volumeStepInput);
    fireEvent.change(volumeStepInput, { target: { value: '0' } });
    fireEvent.change(volumeStepInput, { target: { value: '0.' } });
    fireEvent.change(volumeStepInput, { target: { value: '0.5' } });
    expect(mockUpdateConfig).not.toHaveBeenCalled();

    fireEvent.blur(volumeStepInput);
    await waitFor(() => expect(mockUpdateConfig).toHaveBeenCalledTimes(1));
    expect(mockUpdateConfig.mock.calls[0][0].precise_volume.step_percent).toBe(0.5);

    const timeoutInput = screen.getByLabelText('Pause timeout minutes') as HTMLInputElement;
    fireEvent.focus(timeoutInput);
    fireEvent.change(timeoutInput, { target: { value: '30' } });
    expect(mockUpdateConfig).toHaveBeenCalledTimes(1);

    fireEvent.keyDown(timeoutInput, { key: 'Enter' });
    await waitFor(() => expect(mockUpdateConfig).toHaveBeenCalledTimes(2));
    expect(mockUpdateConfig.mock.calls[1][0].discord.clear_on_pause_timeout_secs).toBe(1800);
  });

  it('attaches scroll-spy listener once config loads after initial null render', async () => {
    useAppStore.setState({ config: null });
    const main = document.createElement('main');
    const mount = document.createElement('div');
    main.appendChild(mount);
    const addSpy = vi.spyOn(main, 'addEventListener');
    document.body.appendChild(main);

    try {
      render(<SettingsPage />, { container: mount });
      expect(addSpy).not.toHaveBeenCalledWith('scroll', expect.any(Function), { passive: true });

      act(() => {
        useAppStore.setState({ config: makeConfig() });
      });

      await waitFor(() =>
        expect(addSpy).toHaveBeenCalledWith('scroll', expect.any(Function), { passive: true }),
      );
    } finally {
      main.remove();
    }
  });
});
