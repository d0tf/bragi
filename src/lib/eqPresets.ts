import type { EqBandConfig, EqPreset, FilterType } from '@/types/bragi';

export const MAX_EQ_PRESET_FILE_BYTES = 64 * 1024;
export const MAX_EQ_BANDS = 10;
export const MAX_EQ_PRESET_NAME_LENGTH = 48;

export const STANDARD_EQ_FREQS = [
  32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000,
] as const;

export const EQ_BOUNDS = {
  freqMin: 20,
  freqMax: 20000,
  gainMin: -12,
  gainMax: 12,
  qMin: 0.3,
  qMax: 10,
  preampMin: -12,
  preampMax: 12,
} as const;

export type EqImportResult =
  | { ok: true; preset: EqPreset }
  | { ok: false; error: string };

const FILTER_CODE_MAP: Record<string, FilterType> = {
  PK: 'peaking',
  PEQ: 'peaking',
  LSC: 'lowshelf',
  LS: 'lowshelf',
  LSQ: 'lowshelf',
  HSC: 'highshelf',
  HS: 'highshelf',
  HSQ: 'highshelf',
};

const VALID_FILTER_TYPES = new Set<FilterType>(['lowshelf', 'peaking', 'highshelf']);

const LONE_SURROGATE_RE =
  /[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/g;

function clamp(value: number, min: number, max: number): number {
  const clamped = Math.min(max, Math.max(min, value));
  return Object.is(clamped, -0) ? 0 : clamped;
}

export function truncateCodePoints(value: string, maxCodePoints: number): string {
  if (maxCodePoints <= 0) return '';
  return Array.from(value).slice(0, maxCodePoints).join('');
}

function getUtf8ByteLength(text: string): number {
  return new TextEncoder().encode(text).length;
}

function stripBom(text: string): string {
  return text.replace(/^\uFEFF/, '');
}

function parseStrictFiniteNumber(raw: string): number | null {
  const trimmed = raw.trim();
  if (!/^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/.test(trimmed)) {
    return null;
  }
  const num = Number(trimmed);
  return Number.isFinite(num) ? num : null;
}

export function sanitizePresetName(raw: unknown, fallback = 'Imported Preset'): string {
  const cleanText = (input: string): string => {
    const normalized = input
      .replace(LONE_SURROGATE_RE, '')
      .replace(/[\u0000-\u001f\u007f]/g, ' ')
      .trim()
      .replace(/\s+/g, ' ');
    return truncateCodePoints(normalized, MAX_EQ_PRESET_NAME_LENGTH).trim();
  };

  const cleanFallback = cleanText(fallback) || 'Imported Preset';

  if (typeof raw !== 'string') return cleanFallback;

  return cleanText(raw) || cleanFallback;
}

export function sanitizePresetFileName(name: string): string {
  const base = sanitizePresetName(name, 'Bragi EQ')
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .replace(/-{2,}/g, '-');

  return base || 'bragi-eq';
}

function derivePresetNameFromFileName(fileName?: string, fallback = 'Imported Preset'): string {
  if (!fileName) return fallback;
  const base = fileName.split(/[\\/]/).pop() ?? '';
  const withoutExt = base.replace(/\.(txt|json)$/i, '');
  return sanitizePresetName(withoutExt, fallback);
}

function defaultQForFilter(filterType: FilterType): number {
  return filterType === 'peaking' ? 1.414 : 0.707;
}

function clampBand(band: EqBandConfig): EqBandConfig {
  return {
    freq_hz: clamp(band.freq_hz, EQ_BOUNDS.freqMin, EQ_BOUNDS.freqMax),
    gain_db: clamp(band.gain_db, EQ_BOUNDS.gainMin, EQ_BOUNDS.gainMax),
    q_factor: clamp(band.q_factor, EQ_BOUNDS.qMin, EQ_BOUNDS.qMax),
    filter_type: band.filter_type,
  };
}

function normalizeToTenBands(rawBands: EqBandConfig[]): EqBandConfig[] {
  const limited = rawBands.slice(0, MAX_EQ_BANDS).map(clampBand);
  const padded = [...limited];

  for (const stdFreq of STANDARD_EQ_FREQS) {
    if (padded.length >= MAX_EQ_BANDS) break;
    const alreadyUsed = padded.some((b) => Math.abs(b.freq_hz - stdFreq) < 0.5);
    if (!alreadyUsed) {
      padded.push({
        freq_hz: stdFreq,
        gain_db: 0,
        q_factor: 1.414,
        filter_type: 'peaking',
      });
    }
  }

  return padded.sort((a, b) => a.freq_hz - b.freq_hz);
}

function formatNumber(value: number, maxDecimals: number): string {
  const rounded = Number(value.toFixed(maxDecimals));
  return Object.is(rounded, -0) ? '0' : String(rounded);
}

export function hasParametricOverrides(bands: readonly EqBandConfig[]): boolean {
  if (bands.length !== STANDARD_EQ_FREQS.length) return true;
  return bands.some((band, idx) => {
    const expectedFreq = STANDARD_EQ_FREQS[idx];
    const expectedType: FilterType =
      idx === 0 ? 'lowshelf' : idx === STANDARD_EQ_FREQS.length - 1 ? 'highshelf' : 'peaking';
    const expectedQ = defaultQForFilter(expectedType);

    return (
      Math.abs(band.freq_hz - expectedFreq) > 0.5 ||
      band.filter_type !== expectedType ||
      Math.abs(band.q_factor - expectedQ) > 0.02
    );
  });
}

export function parseAutoEqText(
  text: string,
  fallbackName = 'Imported AutoEQ',
): EqImportResult {
  if (getUtf8ByteLength(text) > MAX_EQ_PRESET_FILE_BYTES) {
    return {
      ok: false,
      error: 'Equalizer preset file exceeds the 64 KiB maximum size.',
    };
  }

  const cleaned = stripBom(text);
  if (!cleaned.trim()) {
    return { ok: false, error: 'Equalizer preset file is empty.' };
  }

  let preampDb = 0;
  const bands: EqBandConfig[] = [];
  const lines = cleaned.split(/\r?\n/);

  for (const rawLine of lines) {
    const line = rawLine.trim();
    if (!line || line.startsWith('#') || line.startsWith('//') || line.startsWith(';')) {
      continue;
    }

    const preampMatch = /^Preamp:\s*(.+)$/i.exec(line);
    if (preampMatch) {
      const valuePart = preampMatch[1].trim().replace(/dB$/i, '').trim();
      const parsedPreamp = parseStrictFiniteNumber(valuePart);
      if (parsedPreamp === null) {
        return { ok: false, error: 'Invalid Preamp value in AutoEQ preset.' };
      }
      preampDb = clamp(parsedPreamp, EQ_BOUNDS.preampMin, EQ_BOUNDS.preampMax);
      continue;
    }

    const filterHeader = /^Filter(?:\s+\d+)?\s*:\s*(ON|OFF)\b(.*)$/i.exec(line);
    if (!filterHeader) {
      continue;
    }

    if (filterHeader[1].toUpperCase() === 'OFF') {
      continue;
    }

    const body = filterHeader[2].trim();
    const typeMatch = /^([A-Za-z]+)\b(.*)$/.exec(body);
    if (!typeMatch) {
      return { ok: false, error: 'Malformed filter line in AutoEQ preset.' };
    }

    const filterType = FILTER_CODE_MAP[typeMatch[1].toUpperCase()];
    if (!filterType) {
      // Skip unsupported APO filter types such as LPQ/HPQ/NO/AP.
      continue;
    }

    const params = typeMatch[2].trim();
    const paramMatch =
      /^Fc\s+([^\s]+?)(?:\s*Hz)?\s+Gain\s+([^\s]+?)(?:\s*dB)?(?:\s+Q\s+([^\s]+))?$/i.exec(
        params,
      );

    if (!paramMatch) {
      return { ok: false, error: 'Invalid filter parameters in AutoEQ preset.' };
    }

    const freqHz = parseStrictFiniteNumber(paramMatch[1].replace(/Hz$/i, ''));
    const gainDb = parseStrictFiniteNumber(paramMatch[2].replace(/dB$/i, ''));
    const qFactor =
      paramMatch[3] !== undefined
        ? parseStrictFiniteNumber(paramMatch[3])
        : defaultQForFilter(filterType);

    if (freqHz === null || gainDb === null || qFactor === null) {
      return { ok: false, error: 'Non-finite filter value in AutoEQ preset.' };
    }

    bands.push({
      freq_hz: freqHz,
      gain_db: gainDb,
      q_factor: qFactor,
      filter_type: filterType,
    });
  }

  if (bands.length === 0) {
    return {
      ok: false,
      error: 'No enabled peaking or shelf filter bands found in preset.',
    };
  }

  return {
    ok: true,
    preset: {
      name: sanitizePresetName(fallbackName, 'Imported AutoEQ'),
      preamp_db: preampDb,
      bands: normalizeToTenBands(bands),
      builtin: false,
    },
  };
}

export function parseBragiPresetJson(
  text: string,
  fallbackName = 'Imported Preset',
): EqImportResult {
  if (getUtf8ByteLength(text) > MAX_EQ_PRESET_FILE_BYTES) {
    return {
      ok: false,
      error: 'Equalizer preset file exceeds the 64 KiB maximum size.',
    };
  }

  const cleaned = stripBom(text).trim();
  if (!cleaned) {
    return { ok: false, error: 'Equalizer preset file is empty.' };
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(cleaned);
  } catch {
    return { ok: false, error: 'Malformed JSON in equalizer preset file.' };
  }

  if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) {
    return { ok: false, error: 'JSON preset must be an object with a bands array.' };
  }

  const record = parsed as Record<string, unknown>;

  let preampDb = 0;
  if (record.preamp_db !== undefined) {
    if (typeof record.preamp_db !== 'number' || !Number.isFinite(record.preamp_db)) {
      return { ok: false, error: 'Invalid preamp_db value in JSON preset.' };
    }
    preampDb = clamp(record.preamp_db, EQ_BOUNDS.preampMin, EQ_BOUNDS.preampMax);
  }

  if (!Array.isArray(record.bands) || record.bands.length === 0) {
    return { ok: false, error: 'JSON preset must include at least one equalizer band.' };
  }

  const bands: EqBandConfig[] = [];
  for (const item of record.bands) {
    if (typeof item !== 'object' || item === null || Array.isArray(item)) {
      return { ok: false, error: 'Each band in JSON preset must be an object.' };
    }
    const band = item as Record<string, unknown>;

    if (
      typeof band.freq_hz !== 'number' ||
      !Number.isFinite(band.freq_hz) ||
      typeof band.gain_db !== 'number' ||
      !Number.isFinite(band.gain_db) ||
      typeof band.q_factor !== 'number' ||
      !Number.isFinite(band.q_factor) ||
      typeof band.filter_type !== 'string' ||
      !VALID_FILTER_TYPES.has(band.filter_type as FilterType)
    ) {
      return { ok: false, error: 'JSON preset contains an invalid or non-finite band.' };
    }

    bands.push({
      freq_hz: band.freq_hz,
      gain_db: band.gain_db,
      q_factor: band.q_factor,
      filter_type: band.filter_type as FilterType,
    });
  }

  return {
    ok: true,
    preset: {
      name: sanitizePresetName(record.name, fallbackName),
      preamp_db: preampDb,
      bands: normalizeToTenBands(bands),
      builtin: false,
    },
  };
}

export function parseEqPresetFile(text: string, fileName?: string): EqImportResult {
  if (getUtf8ByteLength(text) > MAX_EQ_PRESET_FILE_BYTES) {
    return {
      ok: false,
      error: 'Equalizer preset file exceeds the 64 KiB maximum size.',
    };
  }

  const cleaned = stripBom(text);
  const derivedName = derivePresetNameFromFileName(fileName, 'Imported Preset');
  const trimmed = cleaned.trimStart();

  if (trimmed.startsWith('{') || (fileName !== undefined && /\.json$/i.test(fileName.trim()))) {
    return parseBragiPresetJson(cleaned, derivedName);
  }

  return parseAutoEqText(cleaned, derivedName);
}

export function serializeAutoEqText(
  preset: Pick<EqPreset, 'name' | 'preamp_db' | 'bands'>,
): string {
  const safeName = sanitizePresetName(preset.name, 'Bragi EQ');
  const preamp = Number.isFinite(preset.preamp_db)
    ? clamp(preset.preamp_db, EQ_BOUNDS.preampMin, EQ_BOUNDS.preampMax)
    : 0;

  const lines: string[] = [`# ${safeName}`, `Preamp: ${formatNumber(preamp, 2)} dB`];

  preset.bands.forEach((band, idx) => {
    const code =
      band.filter_type === 'lowshelf'
        ? 'LSC'
        : band.filter_type === 'highshelf'
          ? 'HSC'
          : 'PK';
    const freq = Number.isFinite(band.freq_hz)
      ? clamp(band.freq_hz, EQ_BOUNDS.freqMin, EQ_BOUNDS.freqMax)
      : STANDARD_EQ_FREQS[idx % STANDARD_EQ_FREQS.length];
    const gain = Number.isFinite(band.gain_db)
      ? clamp(band.gain_db, EQ_BOUNDS.gainMin, EQ_BOUNDS.gainMax)
      : 0;
    const q = Number.isFinite(band.q_factor)
      ? clamp(band.q_factor, EQ_BOUNDS.qMin, EQ_BOUNDS.qMax)
      : defaultQForFilter(band.filter_type);

    lines.push(
      `Filter ${idx + 1}: ON ${code} Fc ${formatNumber(freq, 1)} Hz Gain ${formatNumber(gain, 2)} dB Q ${formatNumber(q, 3)}`,
    );
  });

  return lines.join('\n');
}

export function serializeBragiPresetJson(
  preset: Pick<EqPreset, 'name' | 'preamp_db' | 'bands'>,
): string {
  const safeName = sanitizePresetName(preset.name, 'Bragi EQ');
  const preamp = Number.isFinite(preset.preamp_db)
    ? clamp(preset.preamp_db, EQ_BOUNDS.preampMin, EQ_BOUNDS.preampMax)
    : 0;

  return JSON.stringify(
    {
      name: safeName,
      preamp_db: preamp,
      bands: preset.bands.map(clampBand),
      builtin: false,
    },
    null,
    2,
  );
}
