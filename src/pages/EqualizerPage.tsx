import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type ChangeEvent,
  type InputHTMLAttributes,
} from 'react';
import {
  RotateCcw,
  Plus,
  Trash2,
  Sliders,
  SplitSquareHorizontal,
  Upload,
  Download,
} from 'lucide-react';
import {
  Button,
  Card,
  Chip,
  Heading,
  IconButton,
  Input,
  Label,
  Mono,
  Text,
  Toggle,
} from '@/components/ui';
import {
  MAX_EQ_PRESET_FILE_BYTES,
  MAX_EQ_PRESET_NAME_LENGTH,
  hasParametricOverrides,
  parseEqPresetFile,
  sanitizePresetFileName,
  sanitizePresetName,
  serializeAutoEqText,
  truncateCodePoints,
} from '@/lib/eqPresets';
import { useAppStore } from '@/stores/appStore';
import type { EqBandConfig, EqPreset, FilterType } from '@/types/bragi';

const SAMPLE_RATE = 48000;

export interface BiquadCoeffs {
  b0: number;
  b1: number;
  b2: number;
  a1: number;
  a2: number;
}

const IDENTITY_BIQUAD: BiquadCoeffs = { b0: 1, b1: 0, b2: 0, a1: 0, a2: 0 };

export function designBiquadCoeffs(band: EqBandConfig, sampleRate: number): BiquadCoeffs {
  const gainDb = band.gain_db;
  if (Math.abs(gainDb) < 1e-4) return IDENTITY_BIQUAD;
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

  return {
    b0: b0 / a0,
    b1: b1 / a0,
    b2: b2 / a0,
    a1: a1 / a0,
    a2: a2 / a0,
  };
}

export function evalBiquadMagDb(
  coeffs: BiquadCoeffs,
  freqHz: number,
  sampleRate: number,
): number {
  const { b0, b1, b2, a1, a2 } = coeffs;
  if (b0 === 1 && b1 === 0 && b2 === 0 && a1 === 0 && a2 === 0) return 0;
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

function BufferedParametricInput({
  value,
  min,
  max,
  integer = false,
  onCommit,
  ...rest
}: Omit<
  InputHTMLAttributes<HTMLInputElement>,
  'value' | 'defaultValue' | 'onChange' | 'onFocus' | 'onBlur' | 'onKeyDown' | 'type'
> & {
  value: number;
  min: number;
  max: number;
  integer?: boolean;
  onCommit: (next: number) => void;
}) {
  const inputRef = useRef<HTMLInputElement>(null);
  const dirtyRef = useRef(false);

  useEffect(() => {
    if (!dirtyRef.current && inputRef.current) {
      inputRef.current.value = String(value);
    }
  }, [value]);

  const commit = () => {
    const el = inputRef.current;
    if (!el) return;
    dirtyRef.current = false;
    const raw = el.value.trim();
    const parsed = raw === '' ? Number.NaN : Number(raw);
    if (!Number.isFinite(parsed)) {
      el.value = String(value);
      return;
    }
    const normalized = integer ? Math.round(parsed) : parsed;
    const clamped = Math.max(min, Math.min(max, normalized));
    el.value = String(clamped);
    if (clamped !== value) {
      onCommit(clamped);
    }
  };

  return (
    <input
      ref={inputRef}
      type="number"
      min={min}
      max={max}
      defaultValue={String(value)}
      onFocus={() => {
        dirtyRef.current = true;
      }}
      onChange={() => {
        dirtyRef.current = true;
      }}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === 'Enter') {
          e.preventDefault();
          commit();
        } else if (e.key === 'Escape') {
          e.preventDefault();
          dirtyRef.current = false;
          if (inputRef.current) {
            inputRef.current.value = String(value);
          }
        }
      }}
      {...rest}
    />
  );
}

export function EqualizerPage() {
  const config = useAppStore((s) => s.config);
  const builtinPresets = useAppStore((s) => s.builtinPresets);
  const updateEqualizer = useAppStore((s) => s.updateEqualizer);

  const [newPresetName, setNewPresetName] = useState('');
  const [savingPreset, setSavingPreset] = useState(false);
  const [importError, setImportError] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (!importError) return;
    const timer = window.setTimeout(() => setImportError(null), 6000);
    return () => window.clearTimeout(timer);
  }, [importError]);

  const eq = config?.equalizer;

  const allPresets: EqPreset[] = useMemo(() => {
    if (!eq) return builtinPresets;
    return [...builtinPresets, ...eq.custom_presets];
  }, [builtinPresets, eq]);

  // 1:1 immediate mathematical SVG frequency response curve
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
    const designedBands = active ? eq.bands.map((b) => designBiquadCoeffs(b, SAMPLE_RATE)) : [];
    const maxBoostDb = eq.bands.reduce((max, b) => Math.max(max, b.gain_db), 0);
    const autoTrimDb = eq.auto_preamp && maxBoostDb > 1 ? -Math.min(maxBoostDb * 0.45, 6) : 0;
    const effectivePreampDb = Math.max(-18, Math.min(12, eq.preamp_db + autoTrimDb));
    const points: [number, number][] = [];
    const samples = 140;

    for (let i = 0; i <= samples; i++) {
      const f = Math.pow(10, minLog + (i / samples) * (maxLog - minLog));
      let db = 0;
      if (active) {
        db = effectivePreampDb;
        for (const coeffs of designedBands) {
          db += evalBiquadMagDb(coeffs, f, SAMPLE_RATE);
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
        db = effectivePreampDb;
        for (const coeffs of designedBands) {
          db += evalBiquadMagDb(coeffs, b.freq_hz, SAMPLE_RATE);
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
    setImportError(null);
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
    const cleanedRaw = newPresetName.replace(/[\u0000-\u001f\u007f]/g, ' ').trim();
    if (!cleanedRaw) {
      setImportError('Enter a preset name before saving.');
      return;
    }
    const name = sanitizePresetName(cleanedRaw, '__bragi_empty__');
    if (name === '__bragi_empty__') {
      setImportError('Enter a preset name before saving.');
      return;
    }
    const builtinCollision = builtinPresets.find(
      (b) => b.name.toLowerCase() === name.toLowerCase(),
    );
    if (builtinCollision) {
      setImportError(
        `"${builtinCollision.name}" is a built-in preset name. Choose a different name.`,
      );
      return;
    }
    setImportError(null);
    const preset: EqPreset = {
      name,
      preamp_db: eq.preamp_db,
      bands: eq.bands.map((b) => ({ ...b })),
      builtin: false,
    };
    const filtered = eq.custom_presets.filter(
      (p) => p.name.toLowerCase() !== name.toLowerCase(),
    );
    void updateEqualizer({
      ...eq,
      active_preset: name,
      custom_presets: [...filtered, preset],
    });
    setNewPresetName('');
    setSavingPreset(false);
  };

  const handleImportFile = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file) return;

    if (file.size > MAX_EQ_PRESET_FILE_BYTES) {
      setImportError('Preset file exceeds the 64 KiB maximum size.');
      return;
    }

    let text: string;
    try {
      text = await file.text();
    } catch {
      setImportError('Failed to read the selected preset file.');
      return;
    }

    const result = parseEqPresetFile(text, file.name);
    if (!result.ok) {
      setImportError(result.error);
      return;
    }

    const collidesWithBuiltin = builtinPresets.some(
      (b) => b.name.toLowerCase() === result.preset.name.toLowerCase(),
    );
    const importedSuffix = ' (Imported)';
    const uniqueName = collidesWithBuiltin
      ? sanitizePresetName(
          `${truncateCodePoints(
            result.preset.name,
            MAX_EQ_PRESET_NAME_LENGTH - importedSuffix.length,
          )}${importedSuffix}`,
        )
      : result.preset.name;
    const imported: EqPreset = {
      ...result.preset,
      name: uniqueName,
    };
    const filtered = eq.custom_presets.filter((p) => p.name !== imported.name);
    const nextProMode = eq.pro_mode || hasParametricOverrides(imported.bands);

    setImportError(null);
    const saved = await updateEqualizer({
      ...eq,
      enabled: true,
      bypass: false,
      pro_mode: nextProMode,
      active_preset: imported.name,
      preamp_db: imported.preamp_db,
      bands: imported.bands.map((b) => ({ ...b })),
      custom_presets: [...filtered, imported],
    });
    if (!saved) {
      setImportError('Failed to save the imported equalizer preset.');
    }
  };

  const handleExportPreset = () => {
    setImportError(null);
    const presetName = eq.active_preset?.trim() || 'Bragi EQ';
    const content = serializeAutoEqText({
      name: presetName,
      preamp_db: eq.preamp_db,
      bands: eq.bands,
    });
    const blob = new Blob([content], { type: 'text/plain;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = `${sanitizePresetFileName(presetName)}.txt`;
    document.body.appendChild(link);
    try {
      link.click();
    } finally {
      link.remove();
      window.setTimeout(() => URL.revokeObjectURL(url), 1000);
    }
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
    <div className="p-8 max-w-[1280px] mx-auto space-y-6 pb-12">
      {/* Header: title + single Toggle + secondary A/B bypass & Pro parametric (DESIGN.md §8) */}
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div className="space-y-1">
          <div className="flex items-center gap-3">
            <Heading level={1}>Equalizer</Heading>
            <Toggle
              label="Enable equalizer"
              checked={eq.enabled}
              onChange={(v) => void updateEqualizer({ ...eq, enabled: v })}
            />
          </div>
          <Text size="sm" tone="secondary">
            10-band equalizer with a soft limiter, so boosts never clip.
          </Text>
        </div>

        <div className="flex items-center gap-2">
          <Button
            variant="secondary"
            size="sm"
            disabled={!eq.enabled}
            aria-pressed={eq.bypass}
            onClick={() => void updateEqualizer({ ...eq, bypass: !eq.bypass })}
          >
            <SplitSquareHorizontal size={14} strokeWidth={1.75} />
            {eq.bypass ? 'Bypass on' : 'A/B bypass'}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            aria-pressed={eq.pro_mode}
            onClick={() => void updateEqualizer({ ...eq, pro_mode: !eq.pro_mode })}
          >
            <Sliders size={14} strokeWidth={1.75} />
            {eq.pro_mode ? 'Pro parametric on' : 'Pro parametric'}
          </Button>
          <Button variant="secondary" size="sm" onClick={resetFlat}>
            <RotateCcw size={14} strokeWidth={1.75} />
            Flat
          </Button>
        </div>
      </div>

      {/* Live Frequency Response Curve */}
      <Card padding="md" className="space-y-3">
        <div className="flex items-center justify-between">
          <Label>Frequency response · 20 Hz – 20 kHz</Label>
          <Mono tone="secondary">
            Preamp {eq.preamp_db >= 0 ? `+${eq.preamp_db.toFixed(1)}` : eq.preamp_db.toFixed(1)} dB
          </Mono>
        </div>

        <div className="rounded-md bg-bg-deep bragi-surface overflow-hidden p-3">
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
                    className={db === 0 ? 'text-hairline-strong' : 'text-hairline'}
                    strokeDasharray={db === 0 ? undefined : '3 4'}
                    strokeWidth={1}
                  />
                  <text x={6} y={y - 3} className="fill-ink-muted font-mono text-[10px]">
                    {db > 0 ? `+${db}` : db} dB
                  </text>
                </g>
              );
            })}

            <path
              d={fillPath}
              className={isProcessing ? 'fill-accent-soft' : 'fill-transparent'}
            />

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

      {/* Presets as neutral Chips (selected = ink-primary, never crimson) */}
      <Card padding="md" className="space-y-3">
        <input
          ref={fileInputRef}
          type="file"
          accept=".txt,.json,text/plain,application/json"
          className="hidden"
          onChange={handleImportFile}
        />

        <div className="flex flex-wrap items-center justify-between gap-3">
          <Label>Presets</Label>
          {savingPreset ? (
            <div className="flex items-center gap-2">
              <Input
                value={newPresetName}
                maxLength={MAX_EQ_PRESET_NAME_LENGTH}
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
              <Button
                variant="ghost"
                size="sm"
                onClick={() => {
                  setSavingPreset(false);
                  setNewPresetName('');
                  setImportError(null);
                }}
              >
                Cancel
              </Button>
            </div>
          ) : (
            <div className="flex flex-wrap items-center gap-1.5">
              <Button
                variant="ghost"
                size="sm"
                onClick={() => {
                  setImportError(null);
                  fileInputRef.current?.click();
                }}
              >
                <Upload size={14} strokeWidth={1.75} />
                Import
              </Button>
              <Button variant="ghost" size="sm" onClick={handleExportPreset}>
                <Download size={14} strokeWidth={1.75} />
                Export
              </Button>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => {
                  setImportError(null);
                  setSavingPreset(true);
                }}
              >
                <Plus size={14} strokeWidth={1.75} />
                Save preset
              </Button>
            </div>
          )}
        </div>

        {importError && (
          <Text size="xs" tone="ember" role="alert">
            {importError}
          </Text>
        )}

        <div className="flex flex-wrap gap-2">
          {allPresets.map((preset) => (
            <div
              key={`${preset.builtin ? 'builtin' : 'custom'}-${preset.name}`}
              className="inline-flex items-center gap-1"
            >
              <Chip
                selected={eq.active_preset === preset.name}
                onClick={() => applyPreset(preset)}
              >
                {preset.name}
              </Chip>
              {!preset.builtin && (
                <IconButton
                  label={`Delete ${preset.name}`}
                  variant="danger"
                  size="sm"
                  onClick={() => deleteCustomPreset(preset.name)}
                >
                  <Trash2 size={13} strokeWidth={1.75} />
                </IconButton>
              )}
            </div>
          ))}
        </div>
      </Card>

      {/* Main 10-Band Fader Bank + Preamp / Protection Controls */}
      <div className="grid grid-cols-1 lg:grid-cols-[240px_1fr] gap-4">
        <Card padding="md" className="space-y-4">
          <div className="space-y-2">
            <div className="flex items-center justify-between">
              <Label>Preamp gain</Label>
              <Mono tone={isProcessing && Math.abs(eq.preamp_db) > 0.05 ? 'accent' : 'secondary'}>
                {eq.preamp_db >= 0 ? `+${eq.preamp_db.toFixed(1)}` : eq.preamp_db.toFixed(1)} dB
              </Mono>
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
              Double-click any slider to reset to 0.0 dB.
            </Text>
          </div>

          <div className="border-t border-hairline pt-4 space-y-4">
            <div className="flex items-center justify-between gap-3">
              <div className="space-y-0.5">
                <Text size="sm" weight="medium" tone="primary">
                  Soft limiter
                </Text>
                <Text size="xs" tone="secondary">
                  Prevents clipping on heavy boosts
                </Text>
              </div>
              <Toggle
                label="Soft limiter"
                checked={eq.limiter_enabled}
                onChange={(v) => void updateEqualizer({ ...eq, limiter_enabled: v })}
              />
            </div>

            <div className="flex items-center justify-between gap-3">
              <div className="space-y-0.5">
                <Text size="sm" weight="medium" tone="primary">
                  Auto headroom
                </Text>
                <Text size="xs" tone="secondary">
                  Balances level when boosting bands
                </Text>
              </div>
              <Toggle
                label="Auto headroom"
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
                className="flex flex-col items-center gap-2 rounded-md bg-bg-deep bragi-surface py-3 px-1.5"
              >
                <Mono tone={isProcessing && Math.abs(band.gain_db) > 0.05 ? 'accent' : 'muted'}>
                  {band.gain_db >= 0 ? `+${band.gain_db.toFixed(1)}` : band.gain_db.toFixed(1)}
                </Mono>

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

                <Mono tone="secondary">{formatFreq(band.freq_hz)}</Mono>

                {eq.pro_mode && (
                  <div className="w-full pt-2 mt-1 border-t border-hairline space-y-1.5">
                    <BufferedParametricInput
                      aria-label={`Band ${idx + 1} frequency Hz`}
                      min={20}
                      max={20000}
                      integer
                      value={Math.round(band.freq_hz)}
                      onCommit={(freq_hz) => setBand(idx, { freq_hz })}
                      className="w-full h-6 rounded-sm bg-bg-raised bragi-inset-strong px-1 text-center font-mono text-[11px] text-ink-primary"
                      title="Center frequency (Hz)"
                    />
                    <BufferedParametricInput
                      aria-label={`Band ${idx + 1} Q factor`}
                      min={0.3}
                      max={10}
                      step={0.1}
                      value={Number(band.q_factor.toFixed(2))}
                      onCommit={(q_factor) => setBand(idx, { q_factor })}
                      className="w-full h-6 rounded-sm bg-bg-raised bragi-inset-strong px-1 text-center font-mono text-[11px] text-ink-secondary"
                      title="Q factor"
                    />
                    <select
                      aria-label={`Band ${idx + 1} filter type`}
                      value={band.filter_type}
                      onChange={(e) =>
                        setBand(idx, { filter_type: e.target.value as FilterType })
                      }
                      className="appearance-none w-full h-6 rounded-sm bg-bg-raised bragi-inset-strong px-1 text-center font-mono text-[10px] text-ink-secondary hover:bg-bg-hover cursor-pointer"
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
