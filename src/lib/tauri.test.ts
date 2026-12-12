import { describe, expect, it } from 'vitest';
import {
  formatCompactCount,
  formatTime,
  isAllowedArtworkUrl,
  isGoogleArtworkHost,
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
  it('validates Google and YouTube CDN artwork hosts strictly', () => {
    expect(isGoogleArtworkHost('lh3.googleusercontent.com')).toBe(true);
    expect(isGoogleArtworkHost('YT3.GGPHT.COM.')).toBe(true);
    expect(isGoogleArtworkHost('evilgoogleusercontent.com')).toBe(false);
    expect(isGoogleArtworkHost('googleusercontent.com.evil.com')).toBe(false);

    expect(isAllowedArtworkUrl('https://lh3.googleusercontent.com/abc=s120')).toBe(true);
    expect(isAllowedArtworkUrl('https://yt3.ggpht.com/xyz=s226')).toBe(true);
    expect(isAllowedArtworkUrl('https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg')).toBe(true);
    expect(isAllowedArtworkUrl('https://music.youtube.com/image/mixart?r=ENgEGNgE')).toBe(true);
    expect(
      isAllowedArtworkUrl(
        'https://www.gstatic.com/youtube/media/ytm/images/pbg/liked-music-@576.png',
      ),
    ).toBe(true);
    expect(
      isAllowedArtworkUrl(
        'https://www.youtube.com/img/music/tastebuilder/shelf_thumbnail/v6/ID_248_X_76.png',
      ),
    ).toBe(true);
    expect(isAllowedArtworkUrl('/assets/cover.png')).toBe(true);

    expect(isAllowedArtworkUrl('https://music.youtube.com/youtubei/v1/browse')).toBe(false);
    expect(isAllowedArtworkUrl('https://music.youtube.com/image/../logout')).toBe(false);
    expect(isAllowedArtworkUrl('https://www.gstatic.com/accounts/ui/logo.png')).toBe(false);
    expect(isAllowedArtworkUrl('https://www.youtube.com/watch?v=dQw4w9WgXcQ')).toBe(false);
    expect(isAllowedArtworkUrl('http://music.youtube.com/image/mixart?r=ENgEGNgE')).toBe(false);

    expect(isAllowedArtworkUrl('//evil.com/a.jpg')).toBe(false);
    expect(isAllowedArtworkUrl('/\\evil.com/a.jpg')).toBe(false);
    expect(isAllowedArtworkUrl('/\t/evil.com')).toBe(false);
    expect(isAllowedArtworkUrl('/\n/evil.com')).toBe(false);
    expect(isAllowedArtworkUrl('/\r/evil.com')).toBe(false);
    expect(isAllowedArtworkUrl('/\t\\evil.com')).toBe(false);
    expect(isAllowedArtworkUrl('ht\ntps://lh3.googleusercontent.com/a=s120')).toBe(false);
    expect(isAllowedArtworkUrl('https://lh3.google\tusercontent.com/a=s120')).toBe(false);
    expect(isAllowedArtworkUrl('http://lh3.googleusercontent.com/x')).toBe(false);
    expect(isAllowedArtworkUrl('data:image/png;base64,AAAA')).toBe(false);
    expect(isAllowedArtworkUrl('https://evilgoogleusercontent.com/x=s120')).toBe(false);
    expect(isAllowedArtworkUrl('https://googleusercontent.com.evil.com/x=s120')).toBe(false);
    expect(isAllowedArtworkUrl('https://user:pass@lh3.googleusercontent.com/x')).toBe(false);
    expect(isAllowedArtworkUrl('https://lh3.googleusercontent.com:8443/x')).toBe(false);
  });

  it('upgrades Google CDN and YouTube thumbnails to high resolution and rejects disallowed URLs', () => {
    expect(
      upgradeArtworkUrl('https://lh3.googleusercontent.com/abc123=w120-h120-l90-rj', 1200),
    ).toBe('https://lh3.googleusercontent.com/abc123=w1200-h1200-l90-rj');
    expect(
      upgradeArtworkUrl('https://yt3.ggpht.com/xyz=s226-c-k-c0x00ffffff-no-rj', 600),
    ).toBe('https://yt3.ggpht.com/xyz=w600-h600-l90-rj');
    expect(upgradeArtworkUrl('https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg', 1200)).toBe(
      'https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg',
    );
    expect(upgradeArtworkUrl('https://music.youtube.com/image/mixart?r=ENgEGNgE', 600)).toBe(
      'https://music.youtube.com/image/mixart?r=ENgEGNgE',
    );
    expect(
      upgradeArtworkUrl(
        'https://www.gstatic.com/youtube/media/ytm/images/pbg/liked-music-@576.png',
        600,
      ),
    ).toBe('https://www.gstatic.com/youtube/media/ytm/images/pbg/liked-music-@576.png');
    expect(upgradeArtworkUrl('/assets/cover.png', 1200)).toBe('/assets/cover.png');
    expect(upgradeArtworkUrl('', 1200)).toBe('');

    expect(upgradeArtworkUrl('https://evilgoogleusercontent.com/x=s120', 1200)).toBe('');
    expect(upgradeArtworkUrl('https://googleusercontent.com.evil.com/x=s120', 1200)).toBe('');
    expect(upgradeArtworkUrl('https://evil.com/i.ytimg.com/vi/abc/hqdefault.jpg', 1200)).toBe('');
    expect(upgradeArtworkUrl('http://lh3.googleusercontent.com/x', 1200)).toBe('');
    expect(upgradeArtworkUrl('data:image/png;base64,AAAA', 1200)).toBe('');
    expect(upgradeArtworkUrl('/\\evil.com/a.jpg', 1200)).toBe('');
    expect(upgradeArtworkUrl('//evil.com/a.jpg', 1200)).toBe('');
    expect(upgradeArtworkUrl('/\t/evil.com', 1200)).toBe('');
    expect(upgradeArtworkUrl('/\n/evil.com', 1200)).toBe('');
    expect(upgradeArtworkUrl('/\r/evil.com', 1200)).toBe('');
    expect(upgradeArtworkUrl('/\t\\evil.com', 1200)).toBe('');
    expect(upgradeArtworkUrl('ht\ntps://lh3.googleusercontent.com/a=s120', 1200)).toBe('');
    expect(upgradeArtworkUrl('https://lh3.google\tusercontent.com/a=s120', 1200)).toBe('');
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
