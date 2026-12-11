import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Card,
  Heading,
  Label,
  MediaCard,
  MediaCover,
  PlayButton,
  Text,
  TrackListHeader,
  TrackRow,
} from '@/components/ui';
import { AsciiField } from '@/components/ui/AsciiField';
import { bragiApi, cleanArtistName, trackThumbnailFallbackUrl } from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';
import type { ShelfItem, TrackItem } from '@/types/bragi';

export function SearchPage() {
  const searchQuery = useAppStore((s) => s.searchQuery);
  const searchCache = useAppStore((s) => s.searchCache);
  const cacheSearchResults = useAppStore((s) => s.cacheSearchResults);
  const addRecentSearch = useAppStore((s) => s.addRecentSearch);
  const currentVideoId = useAppStore((s) => s.player.current_track?.video_id ?? null);
  const isPlaying = useAppStore((s) => s.player.is_playing);
  const playTrack = useAppStore((s) => s.playTrack);
  const togglePlayPause = useAppStore((s) => s.togglePlayPause);
  const openCollection = useAppStore((s) => s.openCollection);
  const openArtist = useAppStore((s) => s.openArtist);
  const setContextMenuTarget = useAppStore((s) => s.setContextMenuTarget);

  const trimmed = searchQuery.trim();
  const cacheKey = trimmed.toLowerCase();
  const cachedEntry = cacheKey ? searchCache[cacheKey] : undefined;
  const [loading, setLoading] = useState(false);
  const [tracks, setTracks] = useState<TrackItem[]>(cachedEntry?.tracks ?? []);
  const [collections, setCollections] = useState<ShelfItem[]>(cachedEntry?.collections ?? []);
  const [completedQuery, setCompletedQuery] = useState(cachedEntry ? trimmed : '');
  const requestSeq = useRef(0);

  // Title-bar SearchField drives live results with 200ms debounce & instant cache restoration
  useEffect(() => {
    const trimmedQuery = searchQuery.trim();
    if (!trimmedQuery) {
      requestSeq.current += 1;
      setLoading(false);
      setTracks([]);
      setCollections([]);
      setCompletedQuery('');
      return;
    }

    const cached = useAppStore.getState().searchCache[trimmedQuery.toLowerCase()];
    if (cached) {
      requestSeq.current += 1;
      setTracks(cached.tracks);
      setCollections(cached.collections);
      setCompletedQuery(trimmedQuery);
      setLoading(false);
      return;
    }

    const seq = ++requestSeq.current;
    setLoading(true);
    const timer = setTimeout(() => {
      void bragiApi
        .searchMusic(trimmedQuery)
        .then(([foundTracks, foundCollections]) => {
          if (requestSeq.current !== seq) return;
          setTracks(foundTracks);
          setCollections(foundCollections);
          setCompletedQuery(trimmedQuery);
          if (foundTracks.length > 0 || foundCollections.length > 0) {
            cacheSearchResults(trimmedQuery, foundTracks, foundCollections);
          }
          if (
            trimmedQuery.length >= 2 &&
            (foundTracks.length > 0 || foundCollections.length > 0)
          ) {
            addRecentSearch(trimmedQuery);
          }
        })
        .catch(() => {
          if (requestSeq.current !== seq) return;
          setTracks([]);
          setCollections([]);
          setCompletedQuery(trimmedQuery);
        })
        .finally(() => {
          if (requestSeq.current === seq) setLoading(false);
        });
    }, 200);

    return () => clearTimeout(timer);
  }, [searchQuery, addRecentSearch, cacheSearchResults]);

  // Sync mounted search view immediately when Ctrl+R / refreshCurrentView updates searchCache
  useEffect(() => {
    if (!trimmed || !cachedEntry) return;
    requestSeq.current += 1;
    setTracks(cachedEntry.tracks);
    setCollections(cachedEntry.collections);
    setCompletedQuery(trimmed);
    setLoading(false);
  }, [cachedEntry, trimmed]);

  const albums = useMemo(
    () => collections.filter((c) => c.kind === 'album'),
    [collections],
  );
  const artists = useMemo(
    () => collections.filter((c) => c.kind === 'artist'),
    [collections],
  );
  const playlists = useMemo(
    () => collections.filter((c) => c.kind === 'playlist' || c.kind === 'track'),
    [collections],
  );

  const topTrack = tracks[0] ?? null;
  const topCollection = !topTrack ? collections[0] ?? null : null;
  const hasResults = tracks.length > 0 || collections.length > 0;

  if (!trimmed) {
    return (
      <div className="p-8 max-w-[1280px] mx-auto h-full min-h-[420px] flex items-center justify-center">
        <div className="relative w-full max-w-2xl min-h-[300px] rounded-lg overflow-hidden flex flex-col items-center justify-center gap-2 text-center p-8">
          <AsciiField mode="fjord" mask="radial" />
          <div className="relative z-10 space-y-1.5">
            <Heading level={2}>Search YouTube Music</Heading>
            <Text size="sm" tone="secondary">
              Type in the search bar above to find songs, albums, artists, and playlists.
            </Text>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="p-6 @[760px]/main:p-8 max-w-[1280px] mx-auto space-y-8 pb-12">
      {loading && !hasResults ? (
        <div className="py-24 flex flex-col items-center gap-3">
          <span className="h-6 w-6 rounded-full border-2 border-accent border-t-transparent animate-spin" />
          <Text size="sm" tone="secondary">
            Searching for “{trimmed}”...
          </Text>
        </div>
      ) : !hasResults && completedQuery === trimmed ? (
        <div className="relative w-full min-h-[320px] rounded-lg overflow-hidden flex flex-col items-center justify-center gap-2 text-center p-8">
          <AsciiField mode="fjord" mask="radial" />
          <div className="relative z-10 space-y-1.5">
            <Heading level={2}>No results for “{trimmed}”</Heading>
            <Text size="sm" tone="secondary">
              Check your spelling or try a different artist or song title.
            </Text>
          </div>
        </div>
      ) : (
        <>
          {/* Top result + Songs */}
          <div className="grid grid-cols-1 @[900px]/main:grid-cols-[300px_1fr] @[1120px]/main:grid-cols-[340px_1fr] gap-6 @[900px]/main:gap-8 items-start">
            {(topTrack || topCollection) && (
              <section className="space-y-3">
                <Heading level={2}>Top result</Heading>
                {topTrack ? (
                  <Card
                    padding="lg"
                    onContextMenu={() => setContextMenuTarget({ track: topTrack })}
                    className="space-y-4"
                  >
                    <MediaCover
                      src={topTrack.thumbnail_url}
                      fallbackSrc={trackThumbnailFallbackUrl(topTrack.video_id)}
                      alt={topTrack.title}
                      iconSize={32}
                      loading="eager"
                      className="h-24 w-24 rounded-lg bragi-surface"
                    />
                    <div className="flex items-end justify-between gap-4">
                      <div className="min-w-0 space-y-1">
                        <Label>Song</Label>
                        <Heading level={2} className="truncate">
                          {topTrack.title}
                        </Heading>
                        <button
                          type="button"
                          onClick={() => void openArtist(topTrack.artist, topTrack.artist_id)}
                          className="block max-w-full text-left text-[13px] leading-[18px] text-ink-secondary hover:text-ink-primary hover:underline truncate cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent rounded-sm"
                        >
                          {cleanArtistName(topTrack.artist) || topTrack.artist}
                        </button>
                      </div>
                      <PlayButton
                        size="md"
                        playing={
                          currentVideoId === topTrack.video_id &&
                          isPlaying
                        }
                        label={
                          currentVideoId === topTrack.video_id && isPlaying
                            ? `Pause ${topTrack.title}`
                            : `Play ${topTrack.title}`
                        }
                        onClick={() => {
                          if (currentVideoId === topTrack.video_id) {
                            void togglePlayPause();
                          } else {
                            void playTrack(topTrack, [topTrack], 0);
                          }
                        }}
                      />
                    </div>
                  </Card>
                ) : topCollection ? (
                  <Card
                    padding="lg"
                    onContextMenu={() =>
                      setContextMenuTarget({
                        collection: {
                          id: topCollection.id,
                          kind: topCollection.kind,
                          title: topCollection.title,
                        },
                      })
                    }
                    className="space-y-4"
                  >
                    <MediaCover
                      src={topCollection.thumbnail_url}
                      alt={topCollection.title}
                      iconSize={32}
                      loading="eager"
                      className={`h-24 w-24 bragi-surface ${
                        topCollection.kind === 'artist' ? 'rounded-full' : 'rounded-lg'
                      }`}
                    />
                    <div className="flex items-end justify-between gap-4">
                      <div className="min-w-0 space-y-1">
                        <Label>{topCollection.kind}</Label>
                        <Heading level={2} className="truncate">
                          {topCollection.title}
                        </Heading>
                        <Text size="sm" tone="secondary" truncate>
                          {topCollection.subtitle}
                        </Text>
                      </div>
                      <PlayButton
                        size="md"
                        label={`Open ${topCollection.title}`}
                        onClick={() => void openCollection(topCollection.id, topCollection.kind)}
                      />
                    </div>
                  </Card>
                ) : null}
              </section>
            )}

            {tracks.length > 0 && (
              <section className="space-y-3 min-w-0">
                <Heading level={2}>Songs</Heading>
                <Card padding="sm" className="@container space-y-0.5">
                  <TrackListHeader />
                  {tracks.slice(0, 12).map((track, idx) => {
                    const isCurrent = currentVideoId === track.video_id;
                    return (
                      <TrackRow
                        key={`${track.video_id}-${idx}`}
                        index={idx}
                        title={track.title}
                        artist={cleanArtistName(track.artist) || track.artist}
                        album={track.album}
                        durationSecs={track.duration_secs}
                        thumbnailUrl={track.thumbnail_url}
                        fallbackThumbnailUrl={trackThumbnailFallbackUrl(track.video_id)}
                        playing={isCurrent}
                        paused={!isPlaying}
                        onClick={() => void playTrack(track, [track], 0)}
                        onArtistClick={() => void openArtist(track.artist, track.artist_id)}
                        onContextMenu={() => setContextMenuTarget({ track })}
                      />
                    );
                  })}
                </Card>
              </section>
            )}
          </div>

          {albums.length > 0 && (
            <section className="space-y-4">
              <Heading level={2}>Albums</Heading>
              <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4">
                {albums.map((item, idx) => (
                  <MediaCard
                    key={`${item.id}-${idx}`}
                    title={item.title}
                    subtitle={cleanArtistName(item.subtitle) || item.subtitle}
                    thumbnailUrl={item.thumbnail_url}
                    onClick={() => void openCollection(item.id, item.kind)}
                    onSubtitleClick={
                      item.subtitle.trim()
                        ? () => void openArtist(item.subtitle, item.artist_id)
                        : undefined
                    }
                    onContextMenu={() =>
                      setContextMenuTarget({
                        collection: { id: item.id, kind: item.kind, title: item.title },
                      })
                    }
                  />
                ))}
              </div>
            </section>
          )}

          {artists.length > 0 && (
            <section className="space-y-4">
              <Heading level={2}>Artists</Heading>
              <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4">
                {artists.map((item, idx) => (
                  <MediaCard
                    key={`${item.id}-${idx}`}
                    title={item.title}
                    subtitle={item.subtitle}
                    thumbnailUrl={item.thumbnail_url}
                    rounded="circle"
                    onClick={() => void openCollection(item.id, item.kind)}
                    onContextMenu={() =>
                      setContextMenuTarget({
                        collection: { id: item.id, kind: item.kind, title: item.title },
                      })
                    }
                  />
                ))}
              </div>
            </section>
          )}

          {playlists.length > 0 && (
            <section className="space-y-4">
              <Heading level={2}>Playlists</Heading>
              <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4">
                {playlists.map((item, idx) => (
                  <MediaCard
                    key={`${item.id}-${idx}`}
                    title={item.title}
                    subtitle={item.subtitle}
                    thumbnailUrl={item.thumbnail_url}
                    fallbackThumbnailUrl={trackThumbnailFallbackUrl(item.video_id)}
                    onClick={() => void openCollection(item.id, item.kind)}
                    onContextMenu={() =>
                      setContextMenuTarget(
                        item.video_id
                          ? {
                              track: {
                                video_id: item.video_id,
                                title: item.title,
                                artist: item.subtitle,
                                artist_id: item.artist_id,
                                album: null,
                                album_id: null,
                                duration_secs: 0,
                                thumbnail_url: item.thumbnail_url,
                              },
                            }
                          : {
                              collection: { id: item.id, kind: item.kind, title: item.title },
                            },
                      )
                    }
                  />
                ))}
              </div>
            </section>
          )}
        </>
      )}
    </div>
  );
}
