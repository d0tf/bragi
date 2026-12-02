import { describe, expect, it } from 'vitest';
import {
  buildCleanCollectionShareUrl,
  buildCleanTrackShareUrl,
  isValidYoutubeShareId,
} from '@/lib/share';

describe('share', () => {
  describe('buildCleanTrackShareUrl', () => {
    it('builds canonical tracker-free Bragi /listen track URLs', () => {
      const url = buildCleanTrackShareUrl('  dQw4w9WgXcQ  ');
      expect(url).toBe('https://bragi.teamtom.club/listen?v=dQw4w9WgXcQ');
      expect(url).not.toContain('si=');
      expect(url).not.toContain('feature=');
      expect(url).not.toContain('pp=');
    });

    it('rejects empty, malformed, or query-injected IDs', () => {
      expect(buildCleanTrackShareUrl('')).toBeNull();
      expect(buildCleanTrackShareUrl('   ')).toBeNull();
      expect(buildCleanTrackShareUrl('dQw4w9WgXcQ&si=tracker')).toBeNull();
      expect(buildCleanTrackShareUrl('dQw4w9WgXcQ?si=tracker')).toBeNull();
      expect(buildCleanTrackShareUrl('../evil')).toBeNull();
      expect(buildCleanTrackShareUrl('a'.repeat(65))).toBeNull();
      expect(isValidYoutubeShareId('valid_id-123')).toBe(true);
    });
  });

  describe('buildCleanCollectionShareUrl', () => {
    it('builds canonical tracker-free Bragi /listen URLs for artists, playlists, albums, and tracks', () => {
      expect(buildCleanCollectionShareUrl('UC1234567890abcdef', 'artist')).toBe(
        'https://bragi.teamtom.club/listen?channel=UC1234567890abcdef',
      );
      expect(buildCleanCollectionShareUrl('VLPLabc123_XYZ', 'playlist')).toBe(
        'https://bragi.teamtom.club/listen?list=PLabc123_XYZ',
      );
      expect(buildCleanCollectionShareUrl('PLabc123_XYZ', 'playlist')).toBe(
        'https://bragi.teamtom.club/listen?list=PLabc123_XYZ',
      );
      expect(buildCleanCollectionShareUrl('MPREb_abc123', 'album')).toBe(
        'https://bragi.teamtom.club/listen?browse=MPREb_abc123',
      );
      expect(buildCleanCollectionShareUrl('OLAK5uy_abc123', 'album')).toBe(
        'https://bragi.teamtom.club/listen?list=OLAK5uy_abc123',
      );
      expect(buildCleanCollectionShareUrl('dQw4w9WgXcQ', 'track')).toBe(
        'https://bragi.teamtom.club/listen?v=dQw4w9WgXcQ',
      );
    });

    it('rejects invalid collection IDs', () => {
      expect(buildCleanCollectionShareUrl('UCbad&si=123', 'artist')).toBeNull();
      expect(buildCleanCollectionShareUrl('PLbad/path', 'playlist')).toBeNull();
      expect(buildCleanCollectionShareUrl('', 'album')).toBeNull();
    });
  });
});
