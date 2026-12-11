import { type CSSProperties, useEffect, useMemo, useRef, useState } from 'react';
import { ArrowLeft, Play, Share2, Shuffle } from 'lucide-react';
import {
  Button,
  Card,
  Heading,
  Label,
  MediaCard,
  MediaCover,
  Mono,
  SearchField,
  Text,
  TrackListHeader,
  TrackRow,
} from '@/components/ui';
import { AsciiField } from '@/components/ui/AsciiField';
import { filterTracksWithIndex } from '@/lib/filter';
import { gsap, prefersReducedMotion, useGSAP } from '@/lib/motion';
import { buildCleanCollectionShareUrl, type ShareCollectionKind } from '@/lib/share';
import {
  cleanArtistName,
  formatCompactCount,
  trackThumbnailFallbackUrl,
  upgradeArtworkUrl,
} from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';
import type { ShelfItem, TrackItem } from '@/types/bragi';

const ARTIST_INITIAL_TRACKS = 10;
const COLLECTION_TRACK_PAGE_SIZE = 100;
const SHELF_INITIAL_ITEMS = 6;
const TRACK_ROW_STYLE: CSSProperties = {
  contentVisibility: 'auto',
  containIntrinsicSize: '56px',
};

export function CollectionPage() {
  const activeCollection = useAppStore((s) => s.activeCollection);
  const collectionLoading = useAppStore((s) => s.collectionLoading);
  const currentVideoId = useAppStore((s) => s.player.current_track?.video_id ?? null);
  const isPlaying = useAppStore((s) => s.player.is_playing);
  const navigateBack = useAppStore((s) => s.navigateBack);
  const openCollection = useAppStore((s) => s.openCollection);
  const openArtist = useAppStore((s) => s.openArtist);
  const playTrack = useAppStore((s) => s.playTrack);
  const copyShareLink = useAppStore((s) => s.copyShareLink);
  const setContextMenuTarget = useAppStore((s) => s.setContextMenuTarget);

  const [showAllSongs, setShowAllSongs] = useState(false);
  const [visibleCount, setVisibleCount] = useState(COLLECTION_TRACK_PAGE_SIZE);
  const [bioExpanded, setBioExpanded] = useState(false);
  const [trackQuery, setTrackQuery] = useState('');
  const pageRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setShowAllSongs(false);
    setVisibleCount(COLLECTION_TRACK_PAGE_SIZE);
    setBioExpanded(false);
    setTrackQuery('');
  }, [activeCollection?.id, activeCollection?.kind]);

  const trimmedTrackQuery = trackQuery.trim();
  const hasTrackQuery = trimmedTrackQuery.length > 0;
  const filteredTracks = useMemo(
    () => filterTracksWithIndex(activeCollection?.tracks ?? [], trimmedTrackQuery),
    [activeCollection?.tracks, trimmedTrackQuery],
  );

  useGSAP(
    () => {
      if (!activeCollection || prefersReducedMotion()) return;
      const sections = pageRef.current?.querySelectorAll('[data-animate-section]');
      if (!sections || sections.length === 0) return;
      gsap.fromTo(
        sections,
        { opacity: 0, y: 10 },
        {
          opacity: 1,
          y: 0,
          duration: 0.28,
          stagger: 0.045,
          ease: 'power2.out',
          overwrite: 'auto',
          clearProps: 'transform,opacity',
        },
      );
    },
    { dependencies: [activeCollection?.id], scope: pageRef },
  );

  const playShuffled = (tracks: TrackItem[]) => {
    if (tracks.length === 0) return;
    const copy = [...tracks];
    for (let i = copy.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [copy[i], copy[j]] = [copy[j], copy[i]];
    }
    void playTrack(copy[0], copy, 0);
  };

  if (collectionLoading && !activeCollection) {
    return (
      <div className="p-8 max-w-[1280px] mx-auto space-y-6 pb-12">
        <Button variant="ghost" size="sm" onClick={navigateBack}>
          <ArrowLeft size={15} strokeWidth={1.75} />
          Back
        </Button>
        <div className="py-24 flex flex-col items-center gap-3">
          <span className="h-6 w-6 rounded-full border-2 border-accent border-t-transparent animate-spin" />
          <Text size="sm" tone="secondary">
            Loading...
          </Text>
        </div>
      </div>
    );
  }

  if (!activeCollection) return null;

  const isArtist = activeCollection.kind === 'artist';
  const albums = activeCollection.albums ?? [];
  const singles = activeCollection.singles ?? [];
  const playlists = activeCollection.playlists ?? [];
  const similarArtists = activeCollection.similar_artists ?? [];
  const hasDurations = activeCollection.tracks.some((t) => (t.duration_secs ?? 0) > 0);
  const hasAlbumsColumn = activeCollection.tracks.some((t) => Boolean(t.album?.trim()));

  const visibleTracks = isArtist
    ? !showAllSongs && !hasTrackQuery
      ? filteredTracks.slice(0, ARTIST_INITIAL_TRACKS)
      : filteredTracks
    : filteredTracks.slice(0, visibleCount);
  const remainingTracks = isArtist ? 0 : filteredTracks.length - visibleTracks.length;
  const canExpandSongs =
    isArtist && !hasTrackQuery && activeCollection.tracks.length > ARTIST_INITIAL_TRACKS;

  const subscriberLabel = formatCompactCount(activeCollection.subscriber_count);
  const metaParts: string[] = [];
  if (isArtist) {
    if (subscriberLabel) metaParts.push(`${subscriberLabel} subscribers`);
    if (activeCollection.tracks.length > 0) {
      metaParts.push(`${activeCollection.tracks.length} songs`);
    }
    const releaseCount = albums.length + singles.length;
    if (releaseCount > 0) {
      metaParts.push(`${releaseCount} releases`);
    }
  } else {
    if (activeCollection.subtitle) metaParts.push(activeCollection.subtitle);
    metaParts.push(`${activeCollection.tracks.length} tracks`);
  }

  const description = activeCollection.description?.trim() ?? '';
  const longBio = description.length > 260;

  return (
    <div ref={pageRef} className="p-8 max-w-[1280px] mx-auto space-y-8 pb-12">
      <div className="flex items-center justify-between gap-4">
        <Button variant="ghost" size="sm" onClick={navigateBack}>
          <ArrowLeft size={15} strokeWidth={1.75} />
          Back
        </Button>
        {collectionLoading && (
          <div className="flex items-center gap-2">
            <span className="h-3.5 w-3.5 rounded-full border-2 border-accent border-t-transparent animate-spin" />
            <Text as="span" size="xs" tone="muted">
              Loading...
            </Text>
          </div>
        )}
      </div>

      {/* Hero Header */}
      <section data-animate-section className="relative rounded-lg overflow-hidden py-2">
        {isArtist && (
          <div className="absolute inset-y-0 right-0 w-[52%] pointer-events-none">
            <AsciiField mode="aurora" mask="hero" />
          </div>
        )}

        <div className="relative z-10 flex flex-col sm:flex-row items-start sm:items-end gap-6">
          <MediaCover
            src={upgradeArtworkUrl(activeCollection.thumbnail_url, 600)}
            fallbackSrc={[
              activeCollection.thumbnail_url,
              trackThumbnailFallbackUrl(activeCollection.tracks[0]?.video_id),
            ]}
            alt={activeCollection.title}
            iconSize={40}
            loading="eager"
            className={`h-40 w-40 sm:h-44 sm:w-44 bragi-floating shrink-0 ${
              isArtist ? 'rounded-full' : 'rounded-xl'
            }`}
            imgClassName={isArtist ? 'object-top' : undefined}
          />
          <div className="space-y-3 min-w-0 flex-1">
            <Label>{activeCollection.kind}</Label>
            <Heading level={1} className="truncate">
              {activeCollection.title}
            </Heading>
            {metaParts.length > 0 && (
              <div className="flex flex-wrap items-center gap-2">
                {metaParts.map((part, i) => (
                  <span key={`${part}-${i}`} className="inline-flex items-center gap-2">
                    {i > 0 && (
                      <Text as="span" size="sm" tone="muted">
                        ·
                      </Text>
                    )}
                    {!isArtist &&
                    i === 0 &&
                    activeCollection.kind === 'album' &&
                    Boolean(activeCollection.subtitle) ? (
                      <button
                        type="button"
                        onClick={() => void openArtist(part, activeCollection.tracks[0]?.artist_id)}
                        className="text-[13px] leading-[18px] text-ink-secondary hover:text-ink-primary hover:underline cursor-pointer rounded-sm"
                      >
                        {part}
                      </button>
                    ) : /^\d/.test(part) ? (
                      <Mono tone="secondary">{part}</Mono>
                    ) : (
                      <Text as="span" size="sm" tone="secondary">
                        {part}
                      </Text>
                    )}
                  </span>
                ))}
              </div>
            )}
            {(activeCollection.tracks.length > 0 ||
              buildCleanCollectionShareUrl(
                activeCollection.id,
                activeCollection.kind as ShareCollectionKind,
              )) && (
              <div className="flex flex-wrap items-center gap-2 pt-1">
                {activeCollection.tracks.length > 0 && (
                  <>
                    <Button
                      variant="primary"
                      onClick={() =>
                        void playTrack(activeCollection.tracks[0], activeCollection.tracks, 0)
                      }
                    >
                      <Play size={14} fill="currentColor" strokeWidth={0} />
                      {isArtist ? 'Play top songs' : 'Play all'}
                    </Button>
                    <Button
                      variant="secondary"
                      onClick={() => playShuffled(activeCollection.tracks)}
                    >
                      <Shuffle size={14} strokeWidth={1.75} />
                      Shuffle
                    </Button>
                  </>
                )}
                {(() => {
                  const shareUrl = buildCleanCollectionShareUrl(
                    activeCollection.id,
                    activeCollection.kind as ShareCollectionKind,
                  );
                  return shareUrl ? (
                    <Button
                      variant="secondary"
                      title="Copy link"
                      onClick={() => void copyShareLink(shareUrl)}
                    >
                      <Share2 size={14} strokeWidth={1.75} />
                      Share
                    </Button>
                  ) : null;
                })()}
              </div>
            )}
          </div>
        </div>
      </section>

      {/* Top Songs / Tracklist */}
      {activeCollection.tracks.length > 0 && (
        <section data-animate-section className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2.5">
              <Heading level={2}>{isArtist ? 'Top songs' : 'Tracks'}</Heading>
              {hasTrackQuery && (
                <Mono tone="muted">
                  {filteredTracks.length} / {activeCollection.tracks.length}
                </Mono>
              )}
            </div>
            <div className="flex flex-wrap items-center gap-2 w-full sm:w-auto justify-end">
              <SearchField
                compact
                value={trackQuery}
                onChange={(e) => setTrackQuery(e.target.value)}
                onClear={() => setTrackQuery('')}
                placeholder="Filter tracks..."
                aria-label="Filter tracks"
                containerClassName="w-full sm:w-64"
              />
              {canExpandSongs && (
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() => setShowAllSongs((v) => !v)}
                >
                  {showAllSongs
                    ? 'Show less'
                    : `Show all (${activeCollection.tracks.length})`}
                </Button>
              )}
            </div>
          </div>

          <Card padding="sm" className="@container space-y-0.5">
            {visibleTracks.length === 0 ? (
              <div className="py-10 flex flex-col items-center gap-2.5 text-center">
                <Text size="sm" tone="secondary">
                  No matching tracks for &ldquo;{trimmedTrackQuery}&rdquo;
                </Text>
                <Button variant="ghost" size="sm" onClick={() => setTrackQuery('')}>
                  Clear filter
                </Button>
              </div>
            ) : (
              <>
                <TrackListHeader showAlbum={hasAlbumsColumn} showDuration={hasDurations} />
                {visibleTracks.map(({ track, originalIndex }) => {
                  const isCurrent = currentVideoId === track.video_id;
                  return (
                    <TrackRow
                      key={`${track.video_id}-${originalIndex}`}
                      index={originalIndex}
                      title={track.title}
                      artist={cleanArtistName(track.artist) || track.artist}
                      album={track.album}
                      durationSecs={track.duration_secs}
                      thumbnailUrl={track.thumbnail_url}
                      fallbackThumbnailUrl={trackThumbnailFallbackUrl(track.video_id)}
                      playing={isCurrent}
                      paused={!isPlaying}
                      showAlbum={hasAlbumsColumn}
                      showDuration={hasDurations}
                      style={TRACK_ROW_STYLE}
                      onClick={() =>
                        void playTrack(track, activeCollection.tracks, originalIndex)
                      }
                      onArtistClick={() => void openArtist(track.artist, track.artist_id)}
                      onContextMenu={() => setContextMenuTarget({ track })}
                    />
                  );
                })}
                {remainingTracks > 0 && (
                  <div className="pt-2 pb-1 flex justify-center">
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => setVisibleCount((c) => c + COLLECTION_TRACK_PAGE_SIZE)}
                    >
                      Show {Math.min(COLLECTION_TRACK_PAGE_SIZE, remainingTracks)} more (
                      {remainingTracks} remaining)
                    </Button>
                  </div>
                )}
              </>
            )}
          </Card>
        </section>
      )}

      {/* Discography & Related Shelves (Artist page) */}
      {albums.length > 0 && (
        <DiscographyShelf
          key={`${activeCollection.id}-albums`}
          title="Albums"
          items={albums}
          onOpen={(item) => void openCollection(item.id, item.kind)}
        />
      )}

      {singles.length > 0 && (
        <DiscographyShelf
          key={`${activeCollection.id}-singles`}
          title="Singles & EPs"
          items={singles}
          onOpen={(item) => void openCollection(item.id, item.kind)}
        />
      )}

      {playlists.length > 0 && (
        <DiscographyShelf
          key={`${activeCollection.id}-playlists`}
          title="Featured on"
          items={playlists}
          onOpen={(item) => void openCollection(item.id, item.kind)}
        />
      )}

      {similarArtists.length > 0 && (
        <DiscographyShelf
          key={`${activeCollection.id}-similar`}
          title="Fans might also like"
          items={similarArtists}
          rounded="circle"
          onOpen={(item) => void openCollection(item.id, item.kind)}
        />
      )}

      {isArtist && description && (
        <section className="space-y-3">
          <Heading level={2}>About</Heading>
          <Card padding="lg" className="space-y-2 max-w-[760px]">
            <Text size="sm" tone="secondary" className="whitespace-pre-line leading-relaxed">
              {longBio && !bioExpanded ? `${description.slice(0, 260).trim()}…` : description}
            </Text>
            {longBio && (
              <Button
                variant="ghost"
                size="sm"
                onClick={() => setBioExpanded((v) => !v)}
              >
                {bioExpanded ? 'Show less' : 'Read more'}
              </Button>
            )}
          </Card>
        </section>
      )}
    </div>
  );
}

function DiscographyShelf({
  title,
  items,
  rounded = 'square',
  onOpen,
}: {
  title: string;
  items: ShelfItem[];
  rounded?: 'square' | 'circle';
  onOpen: (item: ShelfItem) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const visible = expanded ? items : items.slice(0, SHELF_INITIAL_ITEMS);
  const canExpand = items.length > SHELF_INITIAL_ITEMS;

  return (
    <section data-animate-section className="space-y-4">
      <div className="flex items-end justify-between gap-4">
        <Heading level={2}>{title}</Heading>
        {canExpand && (
          <Button variant="ghost" size="sm" onClick={() => setExpanded((v) => !v)}>
            {expanded ? 'Show less' : `Show all (${items.length})`}
          </Button>
        )}
      </div>

      <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4">
        {visible.map((item, idx) => (
          <MediaCard
            key={`${item.id}-${idx}`}
            title={item.title}
            subtitle={item.subtitle}
            thumbnailUrl={item.thumbnail_url}
            rounded={rounded}
            onClick={() => onOpen(item)}
            onContextMenu={() =>
              useAppStore.getState().setContextMenuTarget({
                collection: { id: item.id, kind: item.kind, title: item.title },
              })
            }
          />
        ))}
      </div>
    </section>
  );
}
