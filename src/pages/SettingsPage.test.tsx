// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_PLAYBACK_SHORTCUTS } from '@/lib/shortcuts';
import type { AppConfig, AudioCacheStats, AudioOutputDevice } from '@/types/bragi';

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
});
