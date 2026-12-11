import { useEffect, useMemo } from 'react';
import {
  LogIn,
  RefreshCw,
  Play,
  Shuffle,
  AlertCircle,
} from 'lucide-react';
import {
  Button,
  Card,
  Chip,
  Heading,
  MediaCard,
  Mono,
  SearchField,
  Text,
  TrackListHeader,
  TrackRow,
} from '@/components/ui';
import { AsciiField } from '@/components/ui/AsciiField';
import { filterShelfItems, filterTracksWithIndex, type IndexedTrack } from '@/lib/filter';
import { cleanArtistName, trackThumbnailFallbackUrl } from '@/lib/tauri';
import {
  useAppStore,
  type LibraryFilter,
  type LibrarySection,
} from '@/stores/appStore';
import type { TrackItem } from '@/types/bragi';

export function LibraryPage() {
  const auth = useAppStore((s) => s.auth);
  const currentVideoId = useAppStore((s) => s.player.current_track?.video_id ?? null);
  const isPlaying = useAppStore((s) => s.player.is_playing);
  const data = useAppStore((s) => s.libraryData);
  const loading = useAppStore((s) => s.libraryLoading);
  const filter = useAppStore((s) => s.libraryFilter);
  const searchQuery = useAppStore((s) => s.librarySearchQuery);
  const visibleCounts = useAppStore((s) => s.libraryVisibleCounts);
  const setFilter = useAppStore((s) => s.setLibraryFilter);
  const setSearchQuery = useAppStore((s) => s.setLibrarySearchQuery);
  const expandLibrarySection = useAppStore((s) => s.expandLibrarySection);
  const loadLibrary = useAppStore((s) => s.loadLibrary);
  const setAuthModalOpen = useAppStore((s) => s.setAuthModalOpen);
  const playTrack = useAppStore((s) => s.playTrack);
  const openCollection = useAppStore((s) => s.openCollection);
  const openArtist = useAppStore((s) => s.openArtist);

  useEffect(() => {
    void loadLibrary(false);
  }, [auth.is_logged_in, loadLibrary]);

  const playShuffled = (tracks: TrackItem[]) => {
    if (tracks.length === 0) return;
    const copy = [...tracks];
    for (let i = copy.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [copy[i], copy[j]] = [copy[j], copy[i]];
    }
    void playTrack(copy[0], copy, 0);
  };

  const trimmedQuery = searchQuery.trim();
  const hasQuery = trimmedQuery.length > 0;

  const filteredPlaylists = useMemo(
    () => filterShelfItems(data?.playlists ?? [], trimmedQuery),
    [data?.playlists, trimmedQuery],
  );
  const filteredLiked = useMemo(
    () => filterTracksWithIndex(data?.liked_tracks ?? [], trimmedQuery),
    [data?.liked_tracks, trimmedQuery],
  );
  const filteredHistory = useMemo(
    () => filterTracksWithIndex(data?.history ?? [], trimmedQuery),
    [data?.history, trimmedQuery],
  );
  const filteredRecent = useMemo(
    () => filterTracksWithIndex(data?.local_recent ?? [], trimmedQuery),
    [data?.local_recent, trimmedQuery],
  );

  const historyTotal = (data?.history.length ?? 0) + (data?.local_recent.length ?? 0);
  const tabs: { id: LibraryFilter; label: string; count?: number }[] = [
    { id: 'all', label: 'All' },
    { id: 'playlists', label: 'Playlists', count: data?.playlists.length ?? 0 },
    { id: 'liked', label: 'Liked songs', count: data?.liked_tracks.length ?? 0 },
    { id: 'history', label: 'History', count: historyTotal },
  ];

  const searchPlaceholder =
    filter === 'playlists'
      ? 'Filter playlists...'
      : filter === 'liked'
        ? 'Filter liked songs...'
        : filter === 'history'
          ? 'Filter history...'
          : 'Filter library...';

  const showPlaylists =
    (filter === 'all' || filter === 'playlists') && filteredPlaylists.length > 0;
  const showLiked =
    (filter === 'all' || filter === 'liked') && filteredLiked.length > 0;
  const showHistory =
    (filter === 'all' || filter === 'history') && filteredHistory.length > 0;
  const showRecent =
    (filter === 'all' || filter === 'history') &&
    (filteredRecent.length > 0 || (!hasQuery && (!data || data.local_recent.length === 0)));
  const noSearchMatches =
    hasQuery && !showPlaylists && !showLiked && !showHistory && !showRecent;
  const isEmptySection =
    !hasQuery && !loading && !showPlaylists && !showLiked && !showHistory && !showRecent;

  return (
    <div className="p-8 max-w-[1280px] mx-auto space-y-6 pb-12">
      {/* Header with subtle Aurora ASCII band (DESIGN.md §5 & §8) */}
      <div className="relative py-3 space-y-5">
        <div className="absolute inset-y-0 right-0 w-[52%] rounded-lg overflow-hidden pointer-events-none">
          <AsciiField mode="aurora" mask="hero" />
        </div>

        <div className="relative z-10 flex flex-wrap items-center justify-between gap-4">
          <div className="space-y-1">
            <Heading level={1}>Library</Heading>
            <Text size="sm" tone="secondary">
              {auth.is_logged_in
                ? 'Your playlists, liked songs, and listening history from YouTube Music.'
                : 'Tracks you play on this device. Sign in to sync your YouTube Music library.'}
            </Text>
          </div>
          <Button
            variant="secondary"
            size="sm"
            loading={loading}
            onClick={() => void loadLibrary(true)}
          >
            <RefreshCw size={14} strokeWidth={1.75} />
            Refresh
          </Button>
        </div>

        {/* Neutral filter chips + inline search filter */}
        <div className="relative z-10 flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-2">
            {tabs.map((t) => (
              <Chip
                key={t.id}
                selected={filter === t.id}
                count={t.count && t.count > 0 ? t.count : undefined}
                onClick={() => setFilter(t.id)}
              >
                {t.label}
              </Chip>
            ))}
          </div>
          <SearchField
            compact
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            onClear={() => setSearchQuery('')}
            placeholder={searchPlaceholder}
            aria-label={searchPlaceholder}
            containerClassName="w-full sm:w-64"
          />
        </div>
      </div>

      {!auth.is_logged_in && (
        <Card padding="lg" className="flex flex-wrap items-center justify-between gap-4">
          <div className="space-y-1">
            <Heading level={3}>Sync your YouTube Music library</Heading>
            <Text size="sm" tone="secondary">
              Sign in to access your playlists, liked songs, and listening history.
            </Text>
          </div>
          <Button variant="primary" onClick={() => setAuthModalOpen(true)}>
            <LogIn size={15} strokeWidth={1.75} />
            Sign in
          </Button>
        </Card>
      )}

      {data?.sync_notice && (
        <Card padding="md" className="flex items-start gap-3">
          <AlertCircle size={16} strokeWidth={1.75} className="text-ink-secondary shrink-0 mt-0.5" />
          <div className="space-y-0.5">
            <Text size="sm" weight="medium" tone="primary">
              Sync notice
            </Text>
            <Text size="sm" tone="secondary">
              {data.sync_notice}
            </Text>
          </div>
        </Card>
      )}

      {loading && !data ? (
        <div className="py-20 flex flex-col items-center gap-3">
          <span className="h-6 w-6 rounded-full border-2 border-accent border-t-transparent animate-spin" />
          <Text size="sm" tone="secondary">
            Loading library...
          </Text>
        </div>
      ) : noSearchMatches ? (
        <Card padding="lg" className="py-12 flex flex-col items-center gap-3 text-center">
          <Text size="md" tone="primary" weight="medium">
            No matching items for &ldquo;{trimmedQuery}&rdquo;
          </Text>
          <Text size="sm" tone="secondary">
            Try a different title, artist, album, or playlist name.
          </Text>
          <Button variant="secondary" size="sm" onClick={() => setSearchQuery('')}>
            Clear filter
          </Button>
        </Card>
      ) : isEmptySection ? (
        <Card padding="lg" className="py-12 flex flex-col items-center gap-2 text-center">
          <Text size="md" tone="primary" weight="medium">
            {filter === 'playlists'
              ? 'No saved playlists yet'
              : filter === 'liked'
                ? 'No liked songs yet'
                : 'Nothing here yet'}
          </Text>
          <Text size="sm" tone="secondary">
            {filter === 'playlists'
              ? 'Playlists you save on YouTube Music will appear here.'
              : filter === 'liked'
                ? 'Tracks you like will appear here.'
                : 'Start listening to build your library.'}
          </Text>
        </Card>
      ) : (
        <div className="space-y-8">
          {showPlaylists && (
            <section className="space-y-4">
              <div className="flex items-center gap-2.5">
                <Heading level={2}>Saved playlists</Heading>
                {hasQuery && data && (
                  <Mono tone="muted">
                    {filteredPlaylists.length} / {data.playlists.length}
                  </Mono>
                )}
              </div>
              <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4">
                {filteredPlaylists.map((pl) => (
                  <MediaCard
                    key={pl.id}
                    title={pl.title}
                    subtitle={pl.subtitle}
                    thumbnailUrl={pl.thumbnail_url}
                    onClick={() => void openCollection(pl.id, pl.kind)}
                    onContextMenu={() =>
                      useAppStore.getState().setContextMenuTarget({
                        collection: { id: pl.id, kind: pl.kind, title: pl.title },
                      })
                    }
                  />
                ))}
              </div>
            </section>
          )}

          {showLiked && data && (
            <section className="space-y-3">
              <div className="flex items-center justify-between gap-3">
                <div className="flex items-center gap-2.5">
                  <Heading level={2}>Liked songs</Heading>
                  {hasQuery && (
                    <Mono tone="muted">
                      {filteredLiked.length} / {data.liked_tracks.length}
                    </Mono>
                  )}
                </div>
                <div className="flex items-center gap-2">
                  <Button
                    variant="primary"
                    size="sm"
                    onClick={() => {
                      const list = hasQuery
                        ? filteredLiked.map((item) => item.track)
                        : data.liked_tracks;
                      if (list.length > 0) void playTrack(list[0], list, 0);
                    }}
                  >
                    <Play size={13} fill="currentColor" strokeWidth={0} />
                    Play all
                  </Button>
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() =>
                      playShuffled(
                        hasQuery ? filteredLiked.map((item) => item.track) : data.liked_tracks,
                      )
                    }
                  >
                    <Shuffle size={14} strokeWidth={1.75} />
                    Shuffle
                  </Button>
                </div>
              </div>
              <TrackTableCard
                items={
                  filter === 'all' && !hasQuery ? filteredLiked.slice(0, 12) : filteredLiked
                }
                visibleCount={visibleCounts.liked}
                onShowMore={() => expandLibrarySection('liked', 100)}
                currentVideoId={currentVideoId}
                isPlaying={isPlaying}
                onSelect={(t, originalIdx) => void playTrack(t, data.liked_tracks, originalIdx)}
                onArtistClick={(t) => void openArtist(t.artist, t.artist_id)}
              />
            </section>
          )}

          {showHistory && data && (
            <section className="space-y-3">
              <div className="flex items-center justify-between gap-3">
                <div className="flex items-center gap-2.5">
                  <Heading level={2}>Account history</Heading>
                  {hasQuery && (
                    <Mono tone="muted">
                      {filteredHistory.length} / {data.history.length}
                    </Mono>
                  )}
                </div>
                <div className="flex items-center gap-2">
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => {
                      const list = hasQuery
                        ? filteredHistory.map((item) => item.track)
                        : data.history;
                      if (list.length > 0) void playTrack(list[0], list, 0);
                    }}
                  >
                    <Play size={13} fill="currentColor" strokeWidth={0} />
                    Play all
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() =>
                      playShuffled(
                        hasQuery ? filteredHistory.map((item) => item.track) : data.history,
                      )
                    }
                  >
                    <Shuffle size={14} strokeWidth={1.75} />
                    Shuffle
                  </Button>
                </div>
              </div>
              <TrackTableCard
                items={
                  filter === 'all' && !hasQuery ? filteredHistory.slice(0, 12) : filteredHistory
                }
                visibleCount={visibleCounts.history}
                onShowMore={() => expandLibrarySection('history', 100)}
                currentVideoId={currentVideoId}
                isPlaying={isPlaying}
                onSelect={(t, originalIdx) => void playTrack(t, data.history, originalIdx)}
                onArtistClick={(t) => void openArtist(t.artist, t.artist_id)}
              />
            </section>
          )}

          {showRecent && (
            <section className="space-y-3">
              <div className="flex items-center gap-2.5">
                <Heading level={2}>Recently played on this device</Heading>
                {hasQuery && data && (
                  <Mono tone="muted">
                    {filteredRecent.length} / {data.local_recent.length}
                  </Mono>
                )}
              </div>
              {!data || filteredRecent.length === 0 ? (
                <Card padding="lg" className="py-10 text-center">
                  <Text size="sm" tone="secondary">
                    Tracks you play in Bragi appear here automatically.
                  </Text>
                </Card>
              ) : (
                <TrackTableCard
                  items={filteredRecent}
                  visibleCount={visibleCounts.recent}
                  onShowMore={() => expandLibrarySection('recent', 100)}
                  currentVideoId={currentVideoId}
                  isPlaying={isPlaying}
                  onSelect={(t, originalIdx) => void playTrack(t, data.local_recent, originalIdx)}
                  onArtistClick={(t) => void openArtist(t.artist, t.artist_id)}
                />
              )}
            </section>
          )}
        </div>
      )}
    </div>
  );
}

function TrackTableCard({
  items,
  visibleCount,
  onShowMore,
  currentVideoId,
  isPlaying,
  onSelect,
  onArtistClick,
}: {
  items: IndexedTrack[];
  visibleCount: number;
  onShowMore: () => void;
  currentVideoId: string | null;
  isPlaying: boolean;
  onSelect: (track: TrackItem, originalIndex: number) => void;
  onArtistClick: (track: TrackItem) => void;
}) {
  const setContextMenuTarget = useAppStore((s) => s.setContextMenuTarget);
  const visible = items.slice(0, visibleCount);
  const remaining = items.length - visible.length;

  return (
    <Card padding="sm" className="@container space-y-0.5">
      <TrackListHeader />
      {visible.map(({ track: t, originalIndex }) => {
        const isCurrent = currentVideoId === t.video_id;
        return (
          <TrackRow
            key={`${t.video_id}-${originalIndex}`}
            index={originalIndex}
            title={t.title}
            artist={cleanArtistName(t.artist) || t.artist}
            album={t.album}
            durationSecs={t.duration_secs}
            thumbnailUrl={t.thumbnail_url}
            fallbackThumbnailUrl={trackThumbnailFallbackUrl(t.video_id)}
            playing={isCurrent}
            paused={!isPlaying}
            style={{ contentVisibility: 'auto', containIntrinsicSize: '56px' }}
            onClick={() => onSelect(t, originalIndex)}
            onArtistClick={() => onArtistClick(t)}
            onContextMenu={() => setContextMenuTarget({ track: t })}
          />
        );
      })}
      {remaining > 0 && (
        <div className="pt-2 pb-1 flex justify-center">
          <Button variant="ghost" size="sm" onClick={onShowMore}>
            Show {Math.min(100, remaining)} more ({remaining} remaining)
          </Button>
        </div>
      )}
    </Card>
  );
}

export type { LibrarySection };
