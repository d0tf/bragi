import { describe, expect, it } from 'vitest';
import { filterShelfItems, filterTracksWithIndex } from './filter';
import type { ShelfItem, TrackItem } from '@/types/bragi';

const TRACKS: TrackItem[] = [
  {
    video_id: 'v1',
    title: 'Pixelated Kisses',
    artist: 'Joji',
    artist_id: 'UC1',
    album: 'Nectar',
    album_id: 'MPRE1',
    duration_secs: 111,
    thumbnail_url: '',
  },
  {
    video_id: 'v2',
    title: 'Party With The Boys',
    artist: 'Don Toliver',
    artist_id: 'UC2',
    album: 'Hardstone Psycho',
    album_id: 'MPRE2',
    duration_secs: 156,
    thumbnail_url: '',
  },
  {
    video_id: 'v3',
    title: 'SLOW DANCING IN THE DARK',
    artist: 'Joji',
    artist_id: 'UC1',
    album: 'BALLADS 1',
    album_id: 'MPRE3',
    duration_secs: 209,
    thumbnail_url: '',
  },
];

const PLAYLISTS: ShelfItem[] = [
  {
    id: 'PL1',
    title: 'Late Night Drive',
    subtitle: 'Playlist • 42 songs',
    thumbnail_url: '',
    kind: 'playlist',
    video_id: null,
    duration_secs: null,
    artist_id: null,
  },
  {
    id: 'PL2',
    title: 'Gym Phonk',
    subtitle: 'Playlist • 18 songs',
    thumbnail_url: '',
    kind: 'playlist',
    video_id: null,
    duration_secs: null,
    artist_id: null,
  },
];

describe('filter helpers', () => {
  it('returns all tracks with original indices when query is blank', () => {
    const res = filterTracksWithIndex(TRACKS, '   ');
    expect(res).toHaveLength(3);
    expect(res.map((r) => r.originalIndex)).toEqual([0, 1, 2]);
  });

  it('matches multi-token queries across title, artist, and album while preserving original index', () => {
    const byArtistAndAlbum = filterTracksWithIndex(TRACKS, 'joji ballads');
    expect(byArtistAndAlbum).toHaveLength(1);
    expect(byArtistAndAlbum[0].track.video_id).toBe('v3');
    expect(byArtistAndAlbum[0].originalIndex).toBe(2);

    const byTitle = filterTracksWithIndex(TRACKS, 'party boys');
    expect(byTitle).toHaveLength(1);
    expect(byTitle[0].originalIndex).toBe(1);

    expect(filterTracksWithIndex(TRACKS, 'nonexistent')).toEqual([]);
  });

  it('filters playlists across title and subtitle', () => {
    expect(filterShelfItems(PLAYLISTS, '')).toHaveLength(2);
    expect(filterShelfItems(PLAYLISTS, 'night drive').map((p) => p.id)).toEqual(['PL1']);
    expect(filterShelfItems(PLAYLISTS, '18 songs').map((p) => p.id)).toEqual(['PL2']);
    expect(filterShelfItems(PLAYLISTS, 'acoustic')).toEqual([]);
  });
});
