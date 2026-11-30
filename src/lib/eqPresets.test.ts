import { describe, expect, it } from 'vitest';
import {
  EQ_BOUNDS,
  MAX_EQ_PRESET_FILE_BYTES,
  MAX_EQ_PRESET_NAME_LENGTH,
  STANDARD_EQ_FREQS,
  hasParametricOverrides,
  parseAutoEqText,
  parseBragiPresetJson,
  parseEqPresetFile,
  sanitizePresetFileName,
  sanitizePresetName,
  serializeAutoEqText,
  serializeBragiPresetJson,
  truncateCodePoints,
} from './eqPresets';
import type { EqBandConfig } from '@/types/bragi';

describe('eqPresets', () => {
  describe('parseAutoEqText', () => {
    it('parses standard AutoEQ ParametricEQ .txt with Preamp, PK, LSC, HSC, comments, and OFF lines', () => {
      const sample = [
        '\uFEFF# Sennheiser HD 650 (AutoEQ)',
        '// Generated for EqualizerAPO',
        '; Semicolon comment',
        'Preamp: -6.2 dB',
        'Filter 1: ON LSC Fc 105 Hz Gain 5.5 dB Q 0.71',
        'Filter 2: ON PK Fc 240 Hz Gain -2.1 dB Q 1.15',
        'Filter 3: OFF PK Fc 500 Hz Gain 9.0 dB Q 2.00',
        'Filter 4: ON HSC Fc 10000 Hz Gain -1.5 dB Q 0.71',
        'Filter 5: ON PEQ Fc 3200 Hz Gain 3.4 dB Q 2.50',
        'Filter 6: ON LS Fc 45 Hz Gain 2.0 dB',
      ].join('\r\n');

      const result = parseAutoEqText(sample, 'HD 650');
      expect(result.ok).toBe(true);
      if (!result.ok) return;

      expect(result.preset.name).toBe('HD 650');
      expect(result.preset.builtin).toBe(false);
      expect(result.preset.preamp_db).toBe(-6.2);
      expect(result.preset.bands).toHaveLength(10);

      // Verify ascending frequency sort
      for (let i = 1; i < result.preset.bands.length; i++) {
        expect(result.preset.bands[i].freq_hz).toBeGreaterThanOrEqual(
          result.preset.bands[i - 1].freq_hz,
        );
      }

      // OFF filter at 500 Hz with +9.0 dB must be ignored and padded with neutral 0 dB peaking band
      const band500 = result.preset.bands.find((b) => b.freq_hz === 500);
      expect(band500).toEqual({
        freq_hz: 500,
        gain_db: 0,
        q_factor: 1.414,
        filter_type: 'peaking',
      });

      const band45 = result.preset.bands.find((b) => b.freq_hz === 45);
      expect(band45).toEqual({
        freq_hz: 45,
        gain_db: 2.0,
        q_factor: 0.707,
        filter_type: 'lowshelf',
      });

      const band105 = result.preset.bands.find((b) => b.freq_hz === 105);
      expect(band105?.filter_type).toBe('lowshelf');
      expect(band105?.gain_db).toBe(5.5);

      const band3200 = result.preset.bands.find((b) => b.freq_hz === 3200);
      expect(band3200?.filter_type).toBe('peaking');
      expect(band3200?.gain_db).toBe(3.4);

      const band10k = result.preset.bands.find((b) => b.freq_hz === 10000);
      expect(band10k?.filter_type).toBe('highshelf');
      expect(band10k?.gain_db).toBe(-1.5);
    });

    it('clamps extreme out-of-range frequency, gain, Q, and preamp values into safe bounds', () => {
      const extreme = [
        'Preamp: -50 dB',
        'Filter 1: ON PK Fc 999999 Hz Gain +40 dB Q 0.01',
        'Filter 2: ON LSQ Fc 2 Hz Gain -35 dB Q 99',
      ].join('\n');

      const result = parseAutoEqText(extreme, 'Extreme');
      expect(result.ok).toBe(true);
      if (!result.ok) return;

      expect(result.preset.preamp_db).toBe(EQ_BOUNDS.preampMin);
      expect(result.preset.bands).toHaveLength(10);

      const lowBand = result.preset.bands[0];
      expect(lowBand.freq_hz).toBe(EQ_BOUNDS.freqMin);
      expect(lowBand.gain_db).toBe(EQ_BOUNDS.gainMin);
      expect(lowBand.q_factor).toBe(EQ_BOUNDS.qMax);
      expect(lowBand.filter_type).toBe('lowshelf');

      const highBand = result.preset.bands[result.preset.bands.length - 1];
      expect(highBand.freq_hz).toBe(EQ_BOUNDS.freqMax);
      expect(highBand.gain_db).toBe(EQ_BOUNDS.gainMax);
      expect(highBand.q_factor).toBe(EQ_BOUNDS.qMin);
      expect(highBand.filter_type).toBe('peaking');
    });

    it('keeps at most 10 enabled filters and defaults preamp_db to 0 when omitted', () => {
      const lines = Array.from({ length: 12 }, (_, i) => {
        const freq = 50 * (i + 1);
        return `Filter ${i + 1}: ON PK Fc ${freq} Hz Gain 1.5 dB Q 1.2`;
      });

      const result = parseAutoEqText(lines.join('\n'));
      expect(result.ok).toBe(true);
      if (!result.ok) return;

      expect(result.preset.preamp_db).toBe(0);
      expect(result.preset.bands).toHaveLength(10);
      expect(result.preset.bands.map((b) => b.freq_hz)).toEqual([
        50, 100, 150, 200, 250, 300, 350, 400, 450, 500,
      ]);
    });

    it('rejects empty input, files with 0 enabled filters, non-finite numbers, and oversized payloads', () => {
      expect(parseAutoEqText('   \n  ').ok).toBe(false);
      expect(
        parseAutoEqText('# Only comments\nFilter 1: OFF PK Fc 100 Hz Gain 2 dB Q 1').ok,
      ).toBe(false);
      expect(
        parseAutoEqText('Preamp: NaN dB\nFilter 1: ON PK Fc 100 Hz Gain 2 dB Q 1').ok,
      ).toBe(false);
      expect(
        parseAutoEqText('Filter 1: ON PK Fc 100 Hz Gain Infinity dB Q 1').ok,
      ).toBe(false);

      const oversized = 'Filter 1: ON PK Fc 100 Hz Gain 1 dB Q 1\n'.repeat(
        Math.ceil(MAX_EQ_PRESET_FILE_BYTES / 35),
      );
      expect(new TextEncoder().encode(oversized).length).toBeGreaterThan(
        MAX_EQ_PRESET_FILE_BYTES,
      );
      expect(parseAutoEqText(oversized).ok).toBe(false);
    });
  });

  describe('parseBragiPresetJson', () => {
    it('parses valid Bragi JSON presets, clamps bounds, pads to 10 bands, and forces builtin: false', () => {
      const json = JSON.stringify({
        name: '  Custom Studio   Reference  ',
        preamp_db: 25,
        builtin: true,
        bands: [
          { freq_hz: 1200, gain_db: -20, q_factor: 15, filter_type: 'peaking' },
          { freq_hz: 80, gain_db: 4.5, q_factor: 0.7, filter_type: 'lowshelf' },
        ],
      });

      const result = parseBragiPresetJson(json);
      expect(result.ok).toBe(true);
      if (!result.ok) return;

      expect(result.preset.name).toBe('Custom Studio Reference');
      expect(result.preset.preamp_db).toBe(12);
      expect(result.preset.builtin).toBe(false);
      expect(result.preset.bands).toHaveLength(10);
      expect(result.preset.bands.map((b) => b.freq_hz)).toEqual([
        32, 64, 80, 125, 250, 500, 1000, 1200, 2000, 4000,
      ]);
      expect(result.preset.bands[2]).toEqual({
        freq_hz: 80,
        gain_db: 4.5,
        q_factor: 0.7,
        filter_type: 'lowshelf',
      });
      const band1200 = result.preset.bands.find((b) => b.freq_hz === 1200);
      expect(band1200).toEqual({
        freq_hz: 1200,
        gain_db: -12,
        q_factor: 10,
        filter_type: 'peaking',
      });
    });

    it('rejects malformed JSON, non-object JSON, missing bands, invalid filter_type, and oversized JSON', () => {
      expect(parseBragiPresetJson('{bad json').ok).toBe(false);
      expect(parseBragiPresetJson('[]').ok).toBe(false);
      expect(parseBragiPresetJson(JSON.stringify({ name: 'Empty', bands: [] })).ok).toBe(false);
      expect(
        parseBragiPresetJson(
          JSON.stringify({
            bands: [{ freq_hz: 100, gain_db: 1, q_factor: 1, filter_type: 'bandpass' }],
          }),
        ).ok,
      ).toBe(false);
      expect(
        parseBragiPresetJson(
          JSON.stringify({
            preamp_db: 'loud',
            bands: [{ freq_hz: 100, gain_db: 1, q_factor: 1, filter_type: 'peaking' }],
          }),
        ).ok,
      ).toBe(false);

      const oversized = JSON.stringify({
        name: 'Huge',
        padding: 'x'.repeat(MAX_EQ_PRESET_FILE_BYTES + 100),
        bands: [{ freq_hz: 100, gain_db: 1, q_factor: 1, filter_type: 'peaking' }],
      });
      expect(parseBragiPresetJson(oversized).ok).toBe(false);
    });
  });

  describe('roundtrip serialization & file dispatch', () => {
    const tenBands: EqBandConfig[] = STANDARD_EQ_FREQS.map((freq, idx) => ({
      freq_hz: freq === 1000 ? 1150 : freq,
      gain_db: idx % 2 === 0 ? 2.25 : -1.5,
      q_factor: idx === 0 || idx === 9 ? 0.707 : 1.85,
      filter_type: idx === 0 ? 'lowshelf' : idx === 9 ? 'highshelf' : 'peaking',
    }));

    it('roundtrips AutoEQ text without losing band frequencies, gains, Qs, or preamp', () => {
      const original = {
        name: 'Arya Stealth Harman',
        preamp_db: -4.25,
        bands: tenBands,
      };
      const serialized = serializeAutoEqText(original);
      expect(serialized).toContain('# Arya Stealth Harman');
      expect(serialized).toContain('Preamp: -4.25 dB');

      const parsed = parseAutoEqText(serialized, original.name);
      expect(parsed.ok).toBe(true);
      if (!parsed.ok) return;

      expect(parsed.preset.name).toBe(original.name);
      expect(parsed.preset.preamp_db).toBe(original.preamp_db);
      expect(parsed.preset.bands).toEqual(original.bands);
    });

    it('roundtrips Bragi JSON preset cleanly', () => {
      const original = {
        name: 'Late Night IEM',
        preamp_db: -1.5,
        bands: tenBands,
      };
      const serialized = serializeBragiPresetJson(original);
      const parsed = parseBragiPresetJson(serialized);
      expect(parsed.ok).toBe(true);
      if (!parsed.ok) return;

      expect(parsed.preset).toEqual({
        ...original,
        builtin: false,
      });
    });

    it('auto-detects JSON vs AutoEQ and derives clean preset names from file names', () => {
      const jsonText = JSON.stringify({
        preamp_db: -1,
        bands: tenBands,
      });
      const fromJson = parseEqPresetFile(`  \n${jsonText}`, 'C:\\Users\\me\\My_IEM.json');
      expect(fromJson.ok).toBe(true);
      if (fromJson.ok) {
        expect(fromJson.preset.name).toBe('My_IEM');
      }

      const txtText = serializeAutoEqText({
        name: 'Ignored In File',
        preamp_db: -3,
        bands: tenBands,
      });
      const fromTxt = parseEqPresetFile(
        txtText,
        'Sennheiser HD 800S ParametricEQ (Very Long Profile Name Exceeding Limit).txt',
      );
      expect(fromTxt.ok).toBe(true);
      if (fromTxt.ok) {
        expect(fromTxt.preset.name.length).toBeLessThanOrEqual(48);
        expect(fromTxt.preset.name.startsWith('Sennheiser HD 800S')).toBe(true);
      }
    });
  });

  describe('helpers', () => {
    it('detects parametric overrides vs standard 10-band graphic layout', () => {
      const standard: EqBandConfig[] = STANDARD_EQ_FREQS.map((freq, idx) => ({
        freq_hz: freq,
        gain_db: idx === 0 ? 3 : 0,
        q_factor: idx === 0 || idx === 9 ? 0.707 : 1.414,
        filter_type: idx === 0 ? 'lowshelf' : idx === 9 ? 'highshelf' : 'peaking',
      }));
      expect(hasParametricOverrides(standard)).toBe(false);

      const shiftedFreq = standard.map((b, i) => (i === 3 ? { ...b, freq_hz: 265 } : b));
      expect(hasParametricOverrides(shiftedFreq)).toBe(true);

      const customQ = standard.map((b, i) => (i === 4 ? { ...b, q_factor: 2.5 } : b));
      expect(hasParametricOverrides(customQ)).toBe(true);

      const customFilter = standard.map((b, i) =>
        i === 0 ? { ...b, filter_type: 'peaking' as const } : b,
      );
      expect(hasParametricOverrides(customFilter)).toBe(true);
    });

    it('sanitizes exported filenames safely', () => {
      expect(sanitizePresetFileName('HD 650 / Oratory1990: Best*')).toBe('hd-650-oratory1990-best');
      expect(sanitizePresetFileName('   ')).toBe('bragi-eq');
    });

    it('truncates preset names by Unicode code points without splitting UTF-16 surrogate pairs', () => {
      const emojiName = `a${'🎵'.repeat(30)}`;
      const sanitized = sanitizePresetName(emojiName);
      expect(Array.from(sanitized)).toHaveLength(31);
      expect(() => encodeURIComponent(sanitized)).not.toThrow();

      const overLimit = `a${'🎵'.repeat(60)}`;
      const truncated = sanitizePresetName(overLimit);
      expect(Array.from(truncated)).toHaveLength(MAX_EQ_PRESET_NAME_LENGTH);
      expect(() => encodeURIComponent(truncated)).not.toThrow();
      expect(JSON.stringify(truncated)).not.toMatch(/\\ud[89a-f]/i);

      // Verify suffix-safe truncation (37 code points + " (Imported)" = 48 code points)
      const withSuffix = sanitizePresetName(
        `${truncateCodePoints(overLimit, MAX_EQ_PRESET_NAME_LENGTH - 11)} (Imported)`,
      );
      expect(Array.from(withSuffix)).toHaveLength(MAX_EQ_PRESET_NAME_LENGTH);
      expect(withSuffix.endsWith(' (Imported)')).toBe(true);
      expect(() => encodeURIComponent(withSuffix)).not.toThrow();

      // Strips pre-existing unpaired surrogates while preserving valid emoji pairs
      expect(sanitizePresetName('Hi\uD83C🎵!')).toBe('Hi🎵!');
    });

    it('rejects adversarial Preamp whitespace payloads without quadratic regex backtracking', () => {
      const adversarial = `Preamp: ${' '.repeat(32000)}dB${' '.repeat(32000)}x`;
      const start = performance.now();
      const result = parseAutoEqText(`${adversarial}\nFilter 1: ON PK Fc 1000 Hz Gain 1 dB Q 1`);
      const elapsedMs = performance.now() - start;

      expect(result.ok).toBe(false);
      expect(elapsedMs).toBeLessThan(50);
    });

    it('rejects 65k-digit ReDoS payloads in Preamp and Filter parameters in under 50 ms while accepting valid numeric formats', () => {
      const preampDigitsPayload = `Preamp: ${'1'.repeat(65000)}x\nFilter 1: ON PK Fc 1000 Hz Gain 0 dB Q 1`;
      const preampStart = performance.now();
      const preampResult = parseAutoEqText(preampDigitsPayload);
      const preampElapsedMs = performance.now() - preampStart;

      expect(preampResult.ok).toBe(false);
      expect(preampElapsedMs).toBeLessThan(50);

      const filterDigitsPayload = `Filter 1: ON PK Fc ${'1'.repeat(65000)}x Hz Gain 0 dB Q 1`;
      const filterStart = performance.now();
      const filterResult = parseAutoEqText(filterDigitsPayload);
      const filterElapsedMs = performance.now() - filterStart;

      expect(filterResult.ok).toBe(false);
      expect(filterElapsedMs).toBeLessThan(50);

      const validFormats = parseAutoEqText(
        [
          'Preamp: -.5 dB',
          'Filter 1: ON PK Fc 1000 Hz Gain .5 dB Q 1',
          'Filter 2: ON PK Fc 500. Hz Gain +2.5e-1 dB Q 1',
          'Filter 3: ON PK Fc 1.25e3 Hz Gain 0 dB Q 1',
        ].join('\n'),
      );
      expect(validFormats.ok).toBe(true);
      if (validFormats.ok) {
        expect(validFormats.preset.preamp_db).toBe(-0.5);
        expect(validFormats.preset.bands.find((b) => b.freq_hz === 1000)?.gain_db).toBe(0.5);
        expect(validFormats.preset.bands.find((b) => b.freq_hz === 500)?.gain_db).toBe(0.25);
        expect(validFormats.preset.bands.find((b) => b.freq_hz === 1250)?.gain_db).toBe(0);
      }
    });

    it('normalizes negative zero (-0) to +0 in parsed preamp and band values', () => {
      const txtResult = parseAutoEqText('Preamp: -0 dB\nFilter 1: ON PK Fc 1000 Hz Gain -0 dB Q 1');
      expect(txtResult.ok).toBe(true);
      if (txtResult.ok) {
        expect(Object.is(txtResult.preset.preamp_db, 0)).toBe(true);
        const band1k = txtResult.preset.bands.find((b) => b.freq_hz === 1000);
        expect(band1k).toBeDefined();
        if (band1k) {
          expect(Object.is(band1k.gain_db, 0)).toBe(true);
        }
      }

      const jsonResult = parseBragiPresetJson(
        JSON.stringify({
          preamp_db: -0,
          bands: [{ freq_hz: 1000, gain_db: -0, q_factor: 1, filter_type: 'peaking' }],
        }),
      );
      expect(jsonResult.ok).toBe(true);
      if (jsonResult.ok) {
        expect(Object.is(jsonResult.preset.preamp_db, 0)).toBe(true);
        const band1k = jsonResult.preset.bands.find((b) => b.freq_hz === 1000);
        expect(band1k).toBeDefined();
        if (band1k) {
          expect(Object.is(band1k.gain_db, 0)).toBe(true);
        }
      }
    });
  });
});
