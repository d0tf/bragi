// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { STANDARD_EQ_FREQS } from '@/lib/eqPresets';
import { DEFAULT_PLAYBACK_SHORTCUTS } from '@/lib/shortcuts';
import type { AppConfig, EqBandConfig, EqualizerConfig } from '@/types/bragi';

const mockUpdateEqualizer = vi.fn<(eq: EqualizerConfig) => Promise<EqualizerConfig>>();

vi.mock('@/lib/tauri', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/tauri')>();
  return {
    ...actual,
    bragiApi: {
      ...actual.bragiApi,
      updateEqualizer: mockUpdateEqualizer,
    },
  };
});

const { useAppStore } = await import('@/stores/appStore');
const { EqualizerPage, designBiquadCoeffs, evalBiquadMagDb } = await import(
  '@/pages/EqualizerPage'
);

const DEFAULT_BANDS: EqBandConfig[] = STANDARD_EQ_FREQS.map((freq_hz, idx) => ({
  freq_hz,
  gain_db: 0,
  q_factor: idx === 0 || idx === STANDARD_EQ_FREQS.length - 1 ? 0.707 : 1.414,
  filter_type:
    idx === 0 ? 'lowshelf' : idx === STANDARD_EQ_FREQS.length - 1 ? 'highshelf' : 'peaking',
}));

function makeConfig(): AppConfig {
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
      bands: DEFAULT_BANDS.map((b) => ({ ...b })),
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
    shortcuts: { ...DEFAULT_PLAYBACK_SHORTCUTS },
    audio_cache: {
      enabled: true,
      max_size_mb: 512,
    },
  };
}

function createPresetFile(content: string, name: string, overrideSize?: number): File {
  const file = new File([content], name, { type: 'text/plain' });
  Object.defineProperty(file, 'text', { value: async () => content });
  if (overrideSize !== undefined) {
    Object.defineProperty(file, 'size', { value: overrideSize });
  }
  return file;
}

describe('EqualizerPage', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockUpdateEqualizer.mockImplementation(async (eq: EqualizerConfig) => eq);
    useAppStore.setState({
      config: makeConfig(),
      builtinPresets: [
        {
          name: 'Flat',
          preamp_db: 0,
          bands: DEFAULT_BANDS.map((b) => ({ ...b })),
          builtin: true,
        },
      ],
      homeSyncError: null,
    });
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it('imports a valid AutoEQ .txt file, enables pro_mode for parametric overrides, and saves the custom preset', async () => {
    const { container } = render(<EqualizerPage />);
    const input = container.querySelector('input[type="file"]') as HTMLInputElement;
    const file = createPresetFile(
      'Preamp: -4.2 dB\nFilter 1: ON PK Fc 105 Hz Gain 3.5 dB Q 1.8',
      'HD600.txt',
    );

    fireEvent.change(input, { target: { files: [file] } });

    await waitFor(() => expect(mockUpdateEqualizer).toHaveBeenCalledTimes(1));
    const saved = mockUpdateEqualizer.mock.calls[0][0];
    expect(saved.enabled).toBe(true);
    expect(saved.bypass).toBe(false);
    expect(saved.pro_mode).toBe(true);
    expect(saved.active_preset).toBe('HD600');
    expect(saved.preamp_db).toBe(-4.2);
    expect(saved.custom_presets.some((p) => p.name === 'HD600')).toBe(true);
  });

  it('appends " (Imported)" when an imported preset name collides with a built-in preset', async () => {
    const { container } = render(<EqualizerPage />);
    const input = container.querySelector('input[type="file"]') as HTMLInputElement;
    const file = createPresetFile(
      'Preamp: -1.5 dB\nFilter 1: ON PK Fc 1000 Hz Gain 2.0 dB Q 1.414',
      'Flat.txt',
    );

    fireEvent.change(input, { target: { files: [file] } });

    await waitFor(() => expect(mockUpdateEqualizer).toHaveBeenCalledTimes(1));
    const saved = mockUpdateEqualizer.mock.calls[0][0];
    expect(saved.active_preset).toBe('Flat (Imported)');
    expect(saved.custom_presets.some((p) => p.name === 'Flat (Imported)')).toBe(true);
  });

  it('shows role="alert" for oversized (> 64 KiB) and malformed files without calling updateEqualizer', async () => {
    const { container } = render(<EqualizerPage />);
    const input = container.querySelector('input[type="file"]') as HTMLInputElement;

    const oversizedFile = createPresetFile(
      'Preamp: 0 dB\nFilter 1: ON PK Fc 1000 Hz Gain 1.0 dB Q 1.414',
      'Oversized.txt',
      65 * 1024,
    );
    fireEvent.change(input, { target: { files: [oversizedFile] } });

    const sizeAlert = await screen.findByRole('alert');
    expect(sizeAlert.textContent).toContain('64 KiB');
    expect(mockUpdateEqualizer).not.toHaveBeenCalled();

    cleanup();
    const { container: malformedContainer } = render(<EqualizerPage />);
    expect(screen.queryByRole('alert')).toBeNull();
    const malformedInput = malformedContainer.querySelector(
      'input[type="file"]',
    ) as HTMLInputElement;

    const malformedFile = createPresetFile('not a valid preset', 'Broken.txt');
    fireEvent.change(malformedInput, { target: { files: [malformedFile] } });

    const parseAlert = await screen.findByRole('alert');
    expect(parseAlert.textContent).toContain(
      'No enabled peaking or shelf filter bands found in preset.',
    );
    expect(parseAlert.textContent).not.toContain('64 KiB');
    expect(mockUpdateEqualizer).not.toHaveBeenCalled();
  });

  it('rolls back optimistic equalizer state and shows an alert when backend IPC save fails', async () => {
    mockUpdateEqualizer.mockRejectedValueOnce(new Error('IPC write failed'));

    const { container } = render(<EqualizerPage />);
    const input = container.querySelector('input[type="file"]') as HTMLInputElement;
    const file = createPresetFile(
      'Preamp: -2.0 dB\nFilter 1: ON PK Fc 1000 Hz Gain 2.5 dB Q 1.414',
      'BrokenSave.txt',
    );

    fireEvent.change(input, { target: { files: [file] } });

    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('Failed to save the imported equalizer preset.');

    const currentEq = useAppStore.getState().config?.equalizer;
    expect(currentEq?.active_preset).toBe('Flat');
    expect(currentEq?.custom_presets.some((p) => p.name === 'BrokenSave')).toBe(false);
  });

  it('defers URL.revokeObjectURL by 1000 ms when exporting an AutoEQ preset', () => {
    vi.useFakeTimers();
    try {
      const createObjectUrlSpy = vi
        .spyOn(URL, 'createObjectURL')
        .mockReturnValue('blob:bragi-test');
      const revokeObjectUrlSpy = vi
        .spyOn(URL, 'revokeObjectURL')
        .mockImplementation(() => {});
      const anchorClickSpy = vi
        .spyOn(HTMLAnchorElement.prototype, 'click')
        .mockImplementation(() => {});

      render(<EqualizerPage />);
      fireEvent.click(screen.getByRole('button', { name: /Export/i }));

      expect(createObjectUrlSpy).toHaveBeenCalledTimes(1);
      expect(anchorClickSpy).toHaveBeenCalledTimes(1);
      expect(revokeObjectUrlSpy).not.toHaveBeenCalled();

      vi.advanceTimersByTime(999);
      expect(revokeObjectUrlSpy).not.toHaveBeenCalled();

      vi.advanceTimersByTime(1);
      expect(revokeObjectUrlSpy).toHaveBeenCalledTimes(1);
      expect(revokeObjectUrlSpy).toHaveBeenCalledWith('blob:bragi-test');
    } finally {
      vi.useRealTimers();
    }
  });

  it('buffers Pro Parametric frequency and Q inputs until blur or Enter without premature clamping', async () => {
    const cfg = makeConfig();
    cfg.equalizer.pro_mode = true;
    useAppStore.setState({ config: cfg });

    render(<EqualizerPage />);

    const freqInput = screen.getByLabelText('Band 1 frequency Hz') as HTMLInputElement;
    fireEvent.focus(freqInput);
    fireEvent.change(freqInput, { target: { value: '1' } });
    expect(freqInput.value).toBe('1');
    expect(mockUpdateEqualizer).not.toHaveBeenCalled();

    fireEvent.change(freqInput, { target: { value: '12' } });
    fireEvent.change(freqInput, { target: { value: '120' } });
    expect(mockUpdateEqualizer).not.toHaveBeenCalled();

    fireEvent.blur(freqInput);
    await waitFor(() => expect(mockUpdateEqualizer).toHaveBeenCalledTimes(1));
    expect(mockUpdateEqualizer.mock.calls[0][0].bands[0].freq_hz).toBe(120);

    const qInput = screen.getByLabelText('Band 1 Q factor') as HTMLInputElement;
    fireEvent.focus(qInput);
    fireEvent.change(qInput, { target: { value: '0' } });
    fireEvent.change(qInput, { target: { value: '0.7' } });
    expect(mockUpdateEqualizer).toHaveBeenCalledTimes(1);

    fireEvent.keyDown(qInput, { key: 'Enter' });
    await waitFor(() => expect(mockUpdateEqualizer).toHaveBeenCalledTimes(2));
    expect(mockUpdateEqualizer.mock.calls[1][0].bands[0].q_factor).toBe(0.7);
  });

  it('rejects empty or built-in colliding custom preset names and deduplicates case-insensitively', async () => {
    const cfg = makeConfig();
    cfg.equalizer.custom_presets = [
      {
        name: 'Warm Studio',
        preamp_db: 0,
        bands: DEFAULT_BANDS.map((b) => ({ ...b })),
        builtin: false,
      },
    ];
    useAppStore.setState({
      config: cfg,
      builtinPresets: [
        {
          name: 'Flat',
          preamp_db: 0,
          bands: DEFAULT_BANDS.map((b) => ({ ...b })),
          builtin: true,
        },
        {
          name: 'Rock',
          preamp_db: 0,
          bands: DEFAULT_BANDS.map((b) => ({ ...b })),
          builtin: true,
        },
      ],
    });

    render(<EqualizerPage />);

    fireEvent.click(screen.getByRole('button', { name: /Save preset/i }));
    const nameInput = screen.getByPlaceholderText('Preset name...') as HTMLInputElement;
    expect(nameInput.maxLength).toBe(48);

    // Empty / whitespace name is rejected
    fireEvent.change(nameInput, { target: { value: '   ' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    const emptyAlert = await screen.findByRole('alert');
    expect(emptyAlert.textContent).toContain('Enter a preset name');
    expect(mockUpdateEqualizer).not.toHaveBeenCalled();

    // Built-in collision (case-insensitive)
    fireEvent.change(nameInput, { target: { value: 'rock' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    const collisionAlert = await screen.findByRole('alert');
    expect(collisionAlert.textContent).toContain('Rock');
    expect(collisionAlert.textContent).toContain('built-in');
    expect(mockUpdateEqualizer).not.toHaveBeenCalled();

    // Valid name matching existing custom preset case-insensitively replaces it cleanly
    fireEvent.change(nameInput, { target: { value: '  warm   studio  ' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => expect(mockUpdateEqualizer).toHaveBeenCalledTimes(1));
    const saved = mockUpdateEqualizer.mock.calls[0][0];
    expect(saved.active_preset).toBe('warm studio');
    expect(saved.custom_presets).toHaveLength(1);
    expect(saved.custom_presets[0].name).toBe('warm studio');
  });

  it('renders identical EQ frequency response SVG paths and dots using precomputed biquad coefficients', () => {
    const cfg = makeConfig();
    cfg.equalizer.enabled = true;
    cfg.equalizer.preamp_db = -1.5;
    cfg.equalizer.bands[0].gain_db = 4.5;
    cfg.equalizer.bands[3].gain_db = -3.0;
    cfg.equalizer.bands[9].gain_db = 2.5;
    useAppStore.setState({ config: cfg });

    const { container } = render(<EqualizerPage />);
    const svg = container.querySelector('svg[aria-label="Equalizer frequency response curve"]');
    expect(svg).not.toBeNull();
    const paths = svg!.querySelectorAll('path');
    const circles = svg!.querySelectorAll('circle');
    expect(paths).toHaveLength(2);
    expect(circles).toHaveLength(cfg.equalizer.bands.length);

    const W = 760;
    const H = 190;
    const minLog = Math.log10(20);
    const maxLog = Math.log10(20000);
    const toX = (f: number) =>
      ((Math.log10(Math.max(20, Math.min(20000, f))) - minLog) / (maxLog - minLog)) * W;
    const toY = (db: number) => H / 2 - (Math.max(-14, Math.min(14, db)) / 14) * (H / 2 - 14);
    const designed = cfg.equalizer.bands.map((b) => designBiquadCoeffs(b, 48000));
    const expectedLine = Array.from({ length: 141 }, (_, i) => {
      const f = Math.pow(10, minLog + (i / 140) * (maxLog - minLog));
      let db = cfg.equalizer.preamp_db;
      for (const c of designed) db += evalBiquadMagDb(c, f, 48000);
      return `${i === 0 ? 'M' : 'L'}${toX(f).toFixed(1)},${toY(db).toFixed(1)}`;
    }).join(' ');

    expect(paths[0].getAttribute('d')).toBe(`${expectedLine} L760,95 L0,95 Z`);
    expect(paths[1].getAttribute('d')).toBe(expectedLine);
    expect(Number(circles[0].getAttribute('cy'))).toBeLessThan(95);
    expect(Number(circles[3].getAttribute('cy'))).toBeGreaterThan(95);
  });
});
