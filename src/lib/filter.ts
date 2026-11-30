import type { ShelfItem, TrackItem } from '@/types/bragi';

export interface IndexedTrack {
  track: TrackItem;
  originalIndex: number;
}

function tokenizeQuery(query: string): string[] {
  return query
    .trim()
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean);
}

/**
 * Filter a list of tracks by case-insensitive multi-token matching across
 * title, artist, and album while preserving each track's original index in the full list.
 */
export function filterTracksWithIndex(tracks: TrackItem[], query: string): IndexedTrack[] {
  const tokens = tokenizeQuery(query);
  if (tokens.length === 0) {
    return tracks.map((track, originalIndex) => ({ track, originalIndex }));
  }

  const out: IndexedTrack[] = [];
  for (let i = 0; i < tracks.length; i += 1) {
    const track = tracks[i];
    const haystack = `${track.title} ${track.artist} ${track.album ?? ''}`.toLowerCase();
    if (tokens.every((token) => haystack.includes(token))) {
      out.push({ track, originalIndex: i });
    }
  }
  return out;
}

/**
 * Filter playlists or collection cards by case-insensitive multi-token matching across
 * title and subtitle.
 */
export function filterShelfItems(items: ShelfItem[], query: string): ShelfItem[] {
  const tokens = tokenizeQuery(query);
  if (tokens.length === 0) return items;

  return items.filter((item) => {
    const haystack = `${item.title} ${item.subtitle ?? ''}`.toLowerCase();
    return tokens.every((token) => haystack.includes(token));
  });
}
