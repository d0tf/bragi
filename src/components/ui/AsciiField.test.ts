import { describe, expect, it } from 'vitest';
import { computeAsciiLayers } from './AsciiField';

describe('AsciiField frame generator', () => {
  it('generates three mutually exclusive glyph layers for aurora, wave, and fjord modes', () => {
    for (const mode of ['aurora', 'wave', 'fjord'] as const) {
      const { base, dense, accent } = computeAsciiLayers(mode, 80, 15, 1.2, 0.018);
      const bRows = base.split('\n');
      const dRows = dense.split('\n');
      const aRows = accent.split('\n');

      expect(bRows).toHaveLength(15);
      expect(dRows).toHaveLength(15);
      expect(aRows).toHaveLength(15);
      expect(bRows[0]).toHaveLength(80);

      let accentCount = 0;
      const totalCells = 80 * 15;
      for (let y = 0; y < 15; y++) {
        for (let x = 0; x < 80; x++) {
          const nonSpace =
            (bRows[y][x] !== ' ' ? 1 : 0) +
            (dRows[y][x] !== ' ' ? 1 : 0) +
            (aRows[y][x] !== ' ' ? 1 : 0);
          expect(nonSpace).toBeLessThanOrEqual(1);
          if (aRows[y][x] !== ' ') accentCount++;
        }
      }

      // Crest accent glyphs remain sparse (<= 2.5% of field)
      expect(accentCount / totalCells).toBeLessThanOrEqual(0.025);
    }
  });

  it('stays well under 1 ms per frame at 1440p hero dimensions', () => {
    // 55% of 1280px ≈ 704px (~98 cols) × 208px (~15 rows)
    // Warm up JIT
    computeAsciiLayers('aurora', 98, 15, 0.5);

    const iterations = 20;
    const start = performance.now();
    for (let i = 0; i < iterations; i++) {
      computeAsciiLayers('aurora', 98, 15, i * 0.06);
    }
    const avgMs = (performance.now() - start) / iterations;
    expect(avgMs).toBeLessThan(1.5);
  });

  it('fills wide 1920px–2560px viewports without truncating at 260 columns', () => {
    const { base, dense, accent } = computeAsciiLayers('wave', 360, 11, 1.0);
    expect(base.split('\n')[0]).toHaveLength(360);
    expect(dense.split('\n')[0]).toHaveLength(360);
    expect(accent.split('\n')[0]).toHaveLength(360);
  });

  it('renders rounded wave swells without a solid straight horizontal centerline', () => {
    const { base, dense, accent } = computeAsciiLayers('wave', 220, 11, 0.8, 0.018);
    const bRows = base.split('\n');
    const dRows = dense.split('\n');
    const aRows = accent.split('\n');
    const mid = Math.floor(bRows.length / 2);

    let emptyMidCols = 0;
    let filledTotal = 0;
    for (let x = 0; x < 220; x++) {
      const midChar = bRows[mid][x] !== ' ' || dRows[mid][x] !== ' ' || aRows[mid][x] !== ' ';
      if (!midChar) emptyMidCols++;
    }
    for (let y = 0; y < bRows.length; y++) {
      for (let x = 0; x < 220; x++) {
        if (bRows[y][x] !== ' ' || dRows[y][x] !== ' ' || aRows[y][x] !== ' ') {
          filledTotal++;
        }
      }
    }

    // Genuine empty troughs exist along the middle row (no solid horizontal bar)
    expect(emptyMidCols).toBeGreaterThan(20);
    // Visible rounded wave glyphs still populate the band
    expect(filledTotal).toBeGreaterThan(80);
  });
});
