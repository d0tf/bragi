const YOUTUBE_ID_RE = /^[A-Za-z0-9_-]{1,64}$/;

export function isValidYoutubeShareId(id: string): boolean {
  return YOUTUBE_ID_RE.test(id.trim());
}

/**
 * Build a canonical, tracker-free YouTube Music track URL (`https://music.youtube.com/watch?v=...`).
 * Never appends `?si=`, `&feature=`, `&pp=`, or any other tracking query parameter.
 */
export function buildCleanTrackShareUrl(videoId: string): string | null {
  const id = videoId.trim();
  if (!isValidYoutubeShareId(id)) return null;
  return `https://music.youtube.com/watch?v=${id}`;
}

export type ShareCollectionKind = 'album' | 'artist' | 'playlist' | 'track';

/**
 * Build a canonical, tracker-free YouTube Music URL for an artist, album, playlist, or track.
 */
export function buildCleanCollectionShareUrl(
  rawId: string,
  kind: ShareCollectionKind,
): string | null {
  const id = rawId.trim();
  if (!isValidYoutubeShareId(id)) return null;

  if (kind === 'track') {
    return `https://music.youtube.com/watch?v=${id}`;
  }
  if (kind === 'artist') {
    return `https://music.youtube.com/channel/${id}`;
  }
  if (kind === 'playlist') {
    const listId = id.startsWith('VL') && id.length > 2 ? id.slice(2) : id;
    if (!isValidYoutubeShareId(listId)) return null;
    return `https://music.youtube.com/playlist?list=${listId}`;
  }
  // Album: browse IDs (`MPREb_...`) use `/browse/{id}`, while playlist-style album IDs (`OLAK5uy_...`) use `/playlist?list={id}`.
  if (id.startsWith('OLAK5uy_')) {
    return `https://music.youtube.com/playlist?list=${id}`;
  }
  return `https://music.youtube.com/browse/${id}`;
}
