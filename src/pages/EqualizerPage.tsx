import { useMemo, useState } from 'react';
import {
  RotateCcw,
  Plus,
  Trash2,
  Shield,
  Sliders,
  Power,
  SplitSquareHorizontal,
} from 'lucide-react';
import {
  Badge,
  Button,
  Card,
  Heading,
  Input,
  Label,
  Switch,
  Text,
} from '@/components/ui';
import { useAppStore } from '@/stores/appStore';
import type { EqBandConfig, EqPreset, FilterType } from '@/types/bragi';

const SAMPLE_RATE = 48000;

function computeBiquadMagDb(
  band: EqBandConfig,
  freqHz: number,
  sampleRate: number,
): number {
  const gainDb = band.gain_db;
  if (Math.abs(gainDb) < 1e-4) return 0;
  const fc = Math.max(20, Math.min(band.freq_hz, sampleRate * 0.47));
  const q = Math.max(0.25, Math.min(band.q_factor, 12));
  const a = Math.pow(10, gainDb / 40);
  const w0 = (2 * Math.PI * fc) / sampleRate;
  const cosW0 = Math.cos(w0);
  const sinW0 = Math.sin(w0);
  const alpha = sinW0 / (2 * q);

  let b0 = 1,
    b1 = 0,
    b2 = 0,
    a0 = 1,
    a1 = 0,
    a2 = 0;

  if (band.filter_type === 'peaking') {
    b0 = 1 + alpha * a;
    b1 = -2 * cosW0;
    b2 = 1 - alpha * a;
    a0 = 1 + alpha / a;
    a1 = -2 * cosW0;
    a2 = 1 - alpha / a;
  } else if (band.filter_type === 'lowshelf') {
    const t = 2 * Math.sqrt(a) * alpha;
    b0 = a * (a + 1 - (a - 1) * cosW0 + t);
    b1 = 2 * a * (a - 1 - (a + 1) * cosW0);
    b2 = a * (a + 1 - (a - 1) * cosW0 - t);
    a0 = a + 1 + (a - 1) * cosW0 + t;
    a1 = -2 * (a - 1 + (a + 1) * cosW0);
    a2 = a + 1 + (a - 1) * cosW0 - t;
  } else {
    const t = 2 * Math.sqrt(a) * alpha;
    b0 = a * (a + 1 + (a - 1) * cosW0 + t);
    b1 = -2 * a * (a - 1 + (a + 1) * cosW0);
    b2 = a * (a + 1 + (a - 1) * cosW0 - t);
    a0 = a + 1 - (a - 1) * cosW0 + t;
    a1 = 2 * (a - 1 - (a + 1) * cosW0);
    a2 = a + 1 - (a - 1) * cosW0 - t;
  }

  b0 /= a0;
  b1 /= a0;
  b2 /= a0;
  a1 /= a0;
  a2 /= a0;

  const w = (2 * Math.PI * freqHz) / sampleRate;
  const c1 = Math.cos(w),
    s1 = Math.sin(w),
    c2 = Math.cos(2 * w),
    s2 = Math.sin(2 * w);
  const numRe = b0 + b1 * c1 + b2 * c2;
  const numIm = -(b1 * s1 + b2 * s2);
  const denRe = 1 + a1 * c1 + a2 * c2;
  const denIm = -(a1 * s1 + a2 * s2);
  const magSq = (numRe * numRe + numIm * numIm) / Math.max(1e-20, denRe * denRe + denIm * denIm);
  return 10 * Math.log10(Math.max(1e-20, magSq));
}

function formatFreq(hz: number): string {
  return hz >= 1000 ? `${(hz / 1000).toFixed(hz % 1000 === 0 ? 0 : 1)}k` : `${Math.round(hz)}`;
}

export function EqualizerPage() {
  const config = useAppStore((s) => s.config);
  const builtinPresets = useAppStore((s) => s.builtinPresets);
  const updateEqualizer = useAppStore((s) => s.updateEqualizer);

  const [newPresetName, setNewPresetName] = useState('');
  const [savingPreset, setSavingPreset] = useState(false);

  const eq = config?.equalizer;

  const allPresets: EqPreset[] = useMemo(() => {
    if (!eq) return builtinPresets;
    return [...builtinPresets, ...eq.custom_presets];
  }, [builtinPresets, eq]);

  // 1:1 immediate mathematical SVG response curve (unanimated per Emil's functional data rule)
  const { curvePath, fillPath, bandDots } = useMemo(() => {
    if (!eq) return { curvePath: '', fillPath: '', bandDots: [] as { x: number; y: number }[] };
    const W = 760;
    const H = 190;
    const minLog = Math.log10(20);
    const maxLog = Math.log10(20000);
    const toX = (f: number) =>
      ((Math.log10(Math.max(20, Math.min(20000, f))) - minLog) / (maxLog - minLog)) * W;
    const toY = (db: number) => H / 2 - (Math.max(-14, Math.min(14, db)) / 14) * (H / 2 - 14);

    const active = eq.enabled && !eq.bypass;
    const points: [number, number][] = [];
    const samples = 140;

    for (let i = 0; i <= samples; i++) {
      const f = Math.pow(10, minLog + (i / samples) * (maxLog - minLog));
      let db = 0;
      if (active) {
        db = eq.preamp_db;
        for (const band of eq.bands) {
          db += computeBiquadMagDb(band, f, SAMPLE_RATE);
        }
      }
      points.push([toX(f), toY(db)]);
    }

    const line = points
      .map(([x, y], idx) => `${idx === 0 ? 'M' : 'L'}${x.toFixed(1)},${y.toFixed(1)}`)
      .join(' ');
    const area = `${line} L${W},${H / 2} L0,${H / 2} Z`;

    const dots = eq.bands.map((b) => {
      let db = 0;
      if (active) {
        db = eq.preamp_db;
        for (const other of eq.bands) {
          db += computeBiquadMagDb(other, b.freq_hz, SAMPLE_RATE);
        }
      }
      return { x: toX(b.freq_hz), y: toY(db) };
    });

    return { curvePath: line, fillPath: area, bandDots: dots };
  }, [eq]);

  if (!eq) return null;

  const setBand = (index: number, patch: Partial<EqBandConfig>) => {
    const nextBands = eq.bands.map((b, i) => (i === index ? { ...b, ...patch } : b));
    void updateEqualizer({
      ...eq,
      active_preset: 'Custom',
      bands: nextBands,
    });
  };

  const applyPreset = (preset: EqPreset) => {
    void updateEqualizer({
      ...eq,
      enabled: true,
      bypass: false,
      active_preset: preset.name,
      preamp_db: preset.preamp_db,
      bands: preset.bands.map((b) => ({ ...b })),
    });
  };

  const resetFlat = () => {
    const flat = builtinPresets.find((p) => p.name === 'Flat');
    if (flat) applyPreset(flat);
  };

  const handleSaveCustomPreset = () => {
    const trimmed = newPresetName.trim();
    if (!trimmed) return;
    const preset: EqPreset = {
      name: trimmed,
      preamp_db: eq.preamp_db,
      bands: eq.bands.map((b) => ({ ...b })),
      builtin: false,
    };
    const filtered = eq.custom_presets.filter((p) => p.name !== trimmed);
    void updateEqualizer({
      ...eq,
      active_preset: trimmed,
      custom_presets: [...filtered, preset],
    });
    setNewPresetName('');
    setSavingPreset(false);
  };

  const deleteCustomPreset = (name: string) => {
    void updateEqualizer({
      ...eq,
      custom_presets: eq.custom_presets.filter((p) => p.name !== name),
      active_preset: eq.active_preset === name ? 'Custom' : eq.active_preset,
    });
  };

  const isProcessing = eq.enabled && !eq.bypass;

  return (
    <div className="p-6 max-w-[1180px] mx-auto space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div className="space-y-1">
          <div className="flex items-center gap-2.5">
            <Heading level={1}>Equalizer Studio</Heading>
            <Badge variant={isProcessing ? 'accent' : 'neutral'} mono>
              {isProcessing ? '64-bit Cascaded Biquad' : eq.bypass ? 'A/B Bypass' : 'Disabled'}
            </Badge>
          </div>
          <Text size="sm" tone="secondary">
            Zero-pop 10-band studio DSP running natively in Rust with soft-knee anti-clipping protection.
          </Text>
        </div>

        <div className="flex items-center gap-2">
          <Button
            variant={eq.bypass ? 'primary' : 'secondary'}
            size="sm"
            disabled={!eq.enabled}
            onClick={() => void updateEqualizer({ ...eq, bypass: !eq.bypass })}
          >
            <SplitSquareHorizontal size={14} strokeWidth={1.75} />
            {eq.bypass ? 'Bypass Active (Raw)' : 'A/B Bypass'}
          </Button>
          <Button
            variant={eq.pro_mode ? 'primary' : 'secondary'}
            size="sm"
            onClick={() => void updateEqualizer({ ...eq, pro_mode: !eq.pro_mode })}
          >
            <Sliders size={14} strokeWidth={1.75} />
            Pro Parametric
          </Button>
          <Button variant="secondary" size="sm" onClick={resetFlat}>
            <RotateCcw size={14} strokeWidth={1.75} />
            Flat
          </Button>
          <Button
            variant={eq.enabled ? 'secondary' : 'primary'}
            size="sm"
            onClick={() => void updateEqualizer({ ...eq, enabled: !eq.enabled })}
          >
            <Power size={14} strokeWidth={1.75} />
            {eq.enabled ? 'Enabled' : 'Turn On'}
          </Button>
        </div>
      </div>

      {/* Live Mathematical Frequency Response Curve */}
      <Card padding="md" className="space-y-3">
        <div className="flex items-center justify-between">
          <Text as="span" size="xs" tone="muted" weight="medium">
            Transfer Function Response (20 Hz – 20 kHz)
          </Text>
          <div className="flex items-center gap-3">
            <Badge variant={eq.limiter_enabled ? 'moss' : 'neutral'}>
              <Shield size={11} strokeWidth={1.75} />
              {eq.limiter_enabled ? 'Soft Limiter On' : 'Limiter Off'}
            </Badge>
            <Text as="span" size="xs" tone="muted" mono>
              Preamp {eq.preamp_db >= 0 ? `+${eq.preamp_db.toFixed(1)}` : eq.preamp_db.toFixed(1)} dB
            </Text>
          </div>
        </div>

        <div className="rounded-lg bg-bg-deep border border-border-hairline overflow-hidden p-3">
          <svg
            viewBox="0 0 760 190"
            className="w-full h-[180px] block"
            role="img"
            aria-label="Equalizer frequency response curve"
          >
            {[-12, -6, 0, 6, 12].map((db) => {
              const y = 95 - (db / 14) * (95 - 14);
              return (
                <g key={db}>
                  <line
                    x1={0}
                    y1={y}
                    x2={760}
                    y2={y}
                    stroke="currentColor"
                    className={db === 0 ? 'text-border-strong' : 'text-border-hairline'}
                    strokeDasharray={db === 0 ? undefined : '3 4'}
                    strokeWidth={1}
                  />
                  <text x={6} y={y - 3} className="fill-ink-muted font-mono text-[9px]">
                    {db > 0 ? `+${db}` : db} dB
                  </text>
                </g>
              );
            })}

            <path d={fillPath} className="fill-accent/14" />

            <path
              d={curvePath}
              fill="none"
              className={isProcessing ? 'stroke-accent' : 'stroke-ink-muted'}
              strokeWidth={2.25}
              strokeLinecap="round"
              strokeLinejoin="round"
            />

            {bandDots.map((pt, i) => (
              <circle
                key={i}
                cx={pt.x}
                cy={pt.y}
                r={3.5}
                className={
                  isProcessing
                    ? 'fill-bg-deep stroke-accent'
                    : 'fill-bg-deep stroke-ink-muted'
                }
                strokeWidth={2}
              />
            ))}
          </svg>
        </div>
      </Card>

      {/* Preset Bar */}
      <Card padding="md" className="space-y-3">
        <div className="flex items-center justify-between gap-3">
          <Text as="span" size="xs" tone="muted" weight="medium">
            Presets
          </Text>
          {savingPreset ? (
            <div className="flex items-center gap-2">
              <Input
                value={newPresetName}
                onChange={(e) => setNewPresetName(e.target.value)}
                placeholder="Preset name..."
                className="h-8 w-44"
                onKeyDown={(e) => {
                  if (e.key === 'Enter') handleSaveCustomPreset();
                }}
              />
              <Button variant="primary" size="sm" onClick={handleSaveCustomPreset}>
                Save
              </Button>
              <Button variant="ghost" size="sm" onClick={() => setSavingPreset(false)}>
                Cancel
              </Button>
            </div>
          ) : (
            <Button variant="ghost" size="sm" onClick={() => setSavingPreset(true)}>
              <Plus size={13} strokeWidth={1.75} />
              Save Custom Preset
            </Button>
          )}
        </div>

        <div className="flex flex-wrap gap-1.5">
          {allPresets.map((preset) => {
            const active = eq.active_preset === preset.name;
            return (
              <div key={preset.name} className="inline-flex items-center">
                <button
                  type="button"
                  onClick={() => applyPreset(preset)}
                  className={`bragi-pressable h-8 px-3 rounded-lg text-[12px] font-medium border cursor-pointer ${
                    active
                      ? 'bg-accent text-accent-ink border-accent'
                      : 'bg-bg-raised text-ink-secondary border-border-hairline hover:text-ink-primary hover:border-border-strong'
                  }`}
                >
                  {preset.name}
                </button>
                {!preset.builtin && (
                  <button
                    type="button"
                    aria-label={`Delete ${preset.name}`}
                    onClick={() => deleteCustomPreset(preset.name)}
                    className="bragi-pressable ml-1 h-7 w-7 rounded-md flex items-center justify-center text-ink-muted hover:text-ember hover:bg-ember-subtle cursor-pointer"
                  >
                    <Trash2 size={12} strokeWidth={1.75} />
                  </button>
                )}
              </div>
            );
          })}
        </div>
      </Card>

      {/* Main 10-Band Fader Bank + Preamp / Protection Controls */}
      <div className="grid grid-cols-1 lg:grid-cols-[220px_1fr] gap-4">
        <Card padding="md" className="space-y-4">
          <div className="space-y-2">
            <div className="flex items-center justify-between">
              <Label>Preamp Gain</Label>
              <Text as="span" size="xs" tone="accent" mono>
                {eq.preamp_db >= 0 ? `+${eq.preamp_db.toFixed(1)}` : eq.preamp_db.toFixed(1)} dB
              </Text>
            </div>
            <input
              type="range"
              aria-label="Preamp gain"
              min={-12}
              max={12}
              step={0.5}
              value={eq.preamp_db}
              onDoubleClick={() => void updateEqualizer({ ...eq, preamp_db: 0 })}
              onChange={(e) =>
                void updateEqualizer({ ...eq, preamp_db: Number(e.target.value) })
              }
              className="bragi-range w-full accent-accent"
            />
            <Text size="xs" tone="muted">
              Double-click slider to reset to 0.0 dB.
            </Text>
          </div>

          <div className="border-t border-border-hairline pt-3 space-y-3">
            <div className="flex items-center justify-between gap-3">
              <div>
                <Text size="xs" weight="medium" tone="primary">
                  Soft-Knee Limiter
                </Text>
                <Text size="xs" tone="muted">
                  Prevents distortion above -0.9 dBFS
                </Text>
              </div>
              <Switch
                label="Soft-Knee Limiter"
                checked={eq.limiter_enabled}
                onChange={(v) => void updateEqualizer({ ...eq, limiter_enabled: v })}
              />
            </div>

            <div className="flex items-center justify-between gap-3">
              <div>
                <Text size="xs" weight="medium" tone="primary">
                  Auto Headroom
                </Text>
                <Text size="xs" tone="muted">
                  Compensates heavy boosts
                </Text>
              </div>
              <Switch
                label="Auto Headroom"
                checked={eq.auto_preamp}
                onChange={(v) => void updateEqualizer({ ...eq, auto_preamp: v })}
              />
            </div>
          </div>
        </Card>

        <Card padding="md">
          <div className="grid grid-cols-5 sm:grid-cols-10 gap-2">
            {eq.bands.map((band, idx) => (
              <div
                key={idx}
                className="flex flex-col items-center gap-2 rounded-lg bg-bg-deep border border-border-hairline py-3 px-1.5"
              >
                <Text
                  as="span"
                  size="xs"
                  tone={Math.abs(band.gain_db) > 0.05 ? 'accent' : 'muted'}
                  mono
                >
                  {band.gain_db >= 0
                    ? `+${band.gain_db.toFixed(1)}`
                    : band.gain_db.toFixed(1)}
                </Text>

                <div className="h-36 w-8 flex items-center justify-center relative">
                  <div className="h-full w-1.5 rounded-full bg-bg-raised relative overflow-hidden">
                    <div
                      style={{
                        bottom: band.gain_db >= 0 ? '50%' : `${50 + (band.gain_db / 12) * 50}%`,
                        height: `${(Math.abs(band.gain_db) / 12) * 50}%`,
                      }}
                      className={`absolute left-0 right-0 rounded-full ${
                        isProcessing ? 'bg-accent' : 'bg-ink-muted'
                      }`}
                    />
                  </div>
                  <input
                    type="range"
                    aria-label={`${formatFreq(band.freq_hz)} Hz gain`}
                    min={-12}
                    max={12}
                    step={0.5}
                    value={band.gain_db}
                    onDoubleClick={() => setBand(idx, { gain_db: 0 })}
                    onChange={(e) => setBand(idx, { gain_db: Number(e.target.value) })}
                    className="bragi-range absolute w-36 h-8 -rotate-90 opacity-0 cursor-pointer"
                  />
                </div>

                <Text as="span" size="xs" weight="medium" tone="secondary" mono>
                  {formatFreq(band.freq_hz)}
                </Text>

                {eq.pro_mode && (
                  <div className="w-full pt-2 mt-1 border-t border-border-hairline space-y-1.5">
                    <input
                      type="number"
                      aria-label={`Band ${idx + 1} frequency Hz`}
                      min={20}
                      max={20000}
                      value={Math.round(band.freq_hz)}
                      onChange={(e) =>
                        setBand(idx, {
                          freq_hz: Math.max(20, Math.min(20000, Number(e.target.value) || 1000)),
                        })
                      }
                      className="w-full h-6 rounded-sm bg-bg-raised border border-border-hairline px-1 text-center font-mono text-[10px] text-ink-primary"
                      title="Center Frequency (Hz)"
                    />
                    <input
                      type="number"
                      aria-label={`Band ${idx + 1} Q factor`}
                      min={0.3}
                      max={10}
                      step={0.1}
                      value={Number(band.q_factor.toFixed(2))}
                      onChange={(e) =>
                        setBand(idx, {
                          q_factor: Math.max(0.3, Math.min(10, Number(e.target.value) || 1.41)),
                        })
                      }
                      className="w-full h-6 rounded-sm bg-bg-raised border border-border-hairline px-1 text-center font-mono text-[10px] text-ink-secondary"
                      title="Q-Factor (Bandwidth)"
                    />
                    <select
                      aria-label={`Band ${idx + 1} filter type`}
                      value={band.filter_type}
                      onChange={(e) =>
                        setBand(idx, { filter_type: e.target.value as FilterType })
                      }
                      className="w-full h-6 rounded-sm bg-bg-raised border border-border-hairline px-0.5 font-mono text-[9px] text-ink-muted"
                    >
                      <option value="lowshelf">LS</option>
                      <option value="peaking">PK</option>
                      <option value="highshelf">HS</option>
                    </select>
                  </div>
                )}
              </div>
            ))}
          </div>
        </Card>
      </div>
    </div>
  );
}
