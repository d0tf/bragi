const YOUTUBE_ID_RE = /^[A-Za-z0-9_-]{1,64}$/;
export const BRAGI_LISTEN_BASE_URL = 'https://bragi.teamtom.club/listen';

export function isValidYoutubeShareId(id: string): boolean {
  return YOUTUBE_ID_RE.test(id.trim());
}

/**
 * Build a canonical, tracker-free Bragi share landing URL (`https://bragi.teamtom.club/listen?v=...`).
 * Never appends `?si=`, `&feature=`, `&pp=`, or any other tracking query parameter.
 */
export function buildCleanTrackShareUrl(videoId: string): string | null {
  const id = videoId.trim();
  if (!isValidYoutubeShareId(id)) return null;
  return `${BRAGI_LISTEN_BASE_URL}?v=${id}`;
}

export type ShareCollectionKind = 'album' | 'artist' | 'playlist' | 'track';

/**
 * Build a canonical, tracker-free Bragi `/listen` URL for an artist, album, playlist, or track.
 * Matches `landing-page/js/listen.js` (`?v=`, `?list=`, `?browse=`, `?channel=`).
 */
export function buildCleanCollectionShareUrl(
  rawId: string,
  kind: ShareCollectionKind,
): string | null {
  const id = rawId.trim();
  if (!isValidYoutubeShareId(id)) return null;

  if (kind === 'track') {
    return `${BRAGI_LISTEN_BASE_URL}?v=${id}`;
  }
  if (kind === 'artist') {
    return `${BRAGI_LISTEN_BASE_URL}?channel=${id}`;
  }
  if (kind === 'playlist') {
    const listId = id.startsWith('VL') && id.length > 2 ? id.slice(2) : id;
    if (!isValidYoutubeShareId(listId)) return null;
    return `${BRAGI_LISTEN_BASE_URL}?list=${listId}`;
  }
  // Album: browse IDs (`MPREb_...`) use `?browse={id}`, while playlist-style album IDs (`OLAK5uy_...`) use `?list={id}`.
  if (id.startsWith('OLAK5uy_')) {
    return `${BRAGI_LISTEN_BASE_URL}?list=${id}`;
  }
  return `${BRAGI_LISTEN_BASE_URL}?browse=${id}`;
}
