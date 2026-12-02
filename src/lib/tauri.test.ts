import { describe, expect, it } from 'vitest';
import {
  formatCompactCount,
  formatTime,
  trackThumbnailFallbackUrl,
  upgradeArtworkUrl,
} from '@/lib/tauri';

describe('formatTime', () => {
  it('formats zero, negative, non-finite, minute, and hour-plus durations', () => {
    expect(formatTime(0)).toBe('0:00');
    expect(formatTime(-5)).toBe('0:00');
    expect(formatTime(Number.NaN)).toBe('0:00');
    expect(formatTime(Number.POSITIVE_INFINITY)).toBe('0:00');
    expect(formatTime(65)).toBe('1:05');
    expect(formatTime(3661)).toBe('61:01');
  });
});

describe('artwork & formatting helpers', () => {
  it('upgrades Google CDN and YouTube thumbnails to high resolution', () => {
    expect(
      upgradeArtworkUrl('https://lh3.googleusercontent.com/abc123=w120-h120-l90-rj', 1200),
    ).toBe('https://lh3.googleusercontent.com/abc123=w1200-h1200-l90-rj');
    expect(
      upgradeArtworkUrl('https://yt3.ggpht.com/xyz=s226-c-k-c0x00ffffff-no-rj', 600),
    ).toBe('https://yt3.ggpht.com/xyz=w600-h600-l90-rj');
    expect(upgradeArtworkUrl('https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg', 1200)).toBe(
      'https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg',
    );
    expect(upgradeArtworkUrl('', 1200)).toBe('');
  });

  it('builds cross-CDN i.ytimg.com fallback URLs for valid video IDs only', () => {
    expect(trackThumbnailFallbackUrl('HBuKgYt4aeM')).toBe(
      'https://i.ytimg.com/vi/HBuKgYt4aeM/hqdefault.jpg',
    );
    expect(trackThumbnailFallbackUrl('  dQw4w9WgXcQ  ')).toBe(
      'https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg',
    );
    expect(trackThumbnailFallbackUrl('')).toBe('');
    expect(trackThumbnailFallbackUrl(null)).toBe('');
    expect(trackThumbnailFallbackUrl('../evil')).toBe('');
    expect(trackThumbnailFallbackUrl('bad&id=1')).toBe('');
  });

  it('formats compact subscriber counts cleanly', () => {
    expect(formatCompactCount(2_450_000)).toBe('2.5M');
    expect(formatCompactCount(1_000_000)).toBe('1M');
    expect(formatCompactCount(58_200)).toBe('58.2K');
    expect(formatCompactCount(420)).toBe('420');
    expect(formatCompactCount(0)).toBe('');
  });
});
