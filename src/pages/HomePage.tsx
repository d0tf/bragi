import { useMemo, useRef, useState } from 'react';
import { MoreHorizontal, RefreshCw } from 'lucide-react';
import {
  Button,
  Display,
  Heading,
  IconButton,
  Label,
  MediaCard,
  MediaCover,
  Mono,
  PlayButton,
  Text,
  TrackRow,
} from '@/components/ui';
import { AsciiField } from '@/components/ui/AsciiField';
import { cleanArtistName, trackThumbnailFallbackUrl } from '@/lib/tauri';
import { useOutsideClick } from '@/lib/useOutsideClick';
import { useAppStore } from '@/stores/appStore';
import type { HomeShelf, ShelfItem, TrackItem } from '@/types/bragi';

export function getTimeOfDay(now = new Date()): { greeting: string; eyebrow: string } {
  const weekday = now.toLocaleDateString('en-US', { weekday: 'long' });
  const h = now.getHours();
  if (h < 5) return { greeting: 'Late night', eyebrow: `${weekday} late night` };
  if (h < 12) return { greeting: 'Good morning', eyebrow: `${weekday} morning` };
  if (h < 17) return { greeting: 'Good afternoon', eyebrow: `${weekday} afternoon` };
  if (h < 21) return { greeting: 'Good evening', eyebrow: `${weekday} evening` };
  return { greeting: 'Good evening', eyebrow: `${weekday} night` };
}

function shelfItemToTrack(item: ShelfItem): TrackItem {
  const cleanArtist = cleanArtistName(item.subtitle) || 'Unknown artist';
  return {
    video_id: item.video_id ?? item.id,
    title: item.title,
    artist: cleanArtist,
    artist_id: item.artist_id ?? null,
    duration_secs: item.duration_secs ?? 0,
    thumbnail_url: item.thumbnail_url,
  };
}

export function HomePage() {
  const homeShelves = useAppStore((s) => s.homeShelves);
  const homeLoading = useAppStore((s) => s.homeLoading);
  const libraryData = useAppStore((s) => s.libraryData);
  const auth = useAppStore((s) => s.auth);
  const currentTrack = useAppStore((s) => s.player.current_track);
  const isPlaying = useAppStore((s) => s.player.is_playing);
  const isBuffering = useAppStore((s) => s.player.is_buffering);

  const loadHome = useAppStore((s) => s.loadHome);
  const loadLibrary = useAppStore((s) => s.loadLibrary);
  const openCollection = useAppStore((s) => s.openCollection);
  const openArtist = useAppStore((s) => s.openArtist);
  const playTrack = useAppStore((s) => s.playTrack);
  const togglePlayPause = useAppStore((s) => s.togglePlayPause);
  const setContextMenuTarget = useAppStore((s) => s.setContextMenuTarget);

  const [menuOpen, setMenuOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  useOutsideClick(menuRef, menuOpen, () => setMenuOpen(false));

  const resumeTrack = useMemo<TrackItem | null>(() => {
    if (currentTrack) return currentTrack;
    if (libraryData?.local_recent[0]) return libraryData.local_recent[0];
    if (libraryData?.history[0]) return libraryData.history[0];
    return null;
  }, [currentTrack, libraryData]);

  const handleShelfItemClick = (item: ShelfItem) => {
    if (item.kind === 'track' && item.video_id) {
      const clickedTrack = shelfItemToTrack(item);
      void playTrack(clickedTrack, [clickedTrack], 0);
    } else {
      void openCollection(item.id, item.kind);
    }
  };

  const showEmpty = !homeLoading && homeShelves.length === 0;
  const likedCount = libraryData?.liked_tracks.length ?? 0;
  const { greeting: baseGreeting, eyebrow } = getTimeOfDay();
  const greeting =
    auth.is_logged_in && auth.account_name && auth.account_name !== 'Google Account'
      ? `${baseGreeting}, ${auth.account_name}`
      : baseGreeting;

  const isResumeCurrent =
    Boolean(resumeTrack) && currentTrack?.video_id === resumeTrack?.video_id;

  return (
    <div className="p-8 max-w-[1280px] mx-auto space-y-8 pb-12">
      {/* Hero with Aurora AsciiField on the right ~55% (DESIGN.md §8) */}
      {!showEmpty && (
        <section className="relative min-h-[208px] rounded-lg overflow-hidden flex flex-col justify-between gap-6 py-4">
          <div className="absolute inset-y-0 right-0 w-[58%] pointer-events-none">
            <AsciiField mode="aurora" mask="hero" />
          </div>

          <div className="relative z-10 flex items-start justify-between gap-4">
            <Label>{eyebrow}</Label>
            <div className="relative" ref={menuRef}>
              <IconButton
                label="More options"
                size="sm"
                onClick={() => setMenuOpen((v) => !v)}
              >
                <MoreHorizontal size={16} strokeWidth={1.75} />
              </IconButton>
              {menuOpen && (
                <div className="bragi-menu-enter bragi-floating absolute right-0 top-9 w-44 rounded-lg bg-bg-card p-1 z-30">
                  <button
                    type="button"
                    onClick={() => {
                      setMenuOpen(false);
                      void loadHome(true);
                      void loadLibrary(true);
                    }}
                    className="bragi-pressable w-full px-2.5 py-2 rounded-md flex items-center gap-2 text-left text-ink-secondary hover:bg-bg-raised hover:text-ink-primary cursor-pointer"
                  >
                    <RefreshCw
                      size={14}
                      strokeWidth={1.75}
                      className={homeLoading ? 'animate-spin' : ''}
                    />
                    <Text as="span" size="sm" tone="primary">
                      Refresh home
                    </Text>
                  </button>
                </div>
              )}
            </div>
          </div>

          <div className="relative z-10 flex flex-col md:flex-row md:items-end justify-between gap-6">
            <div className="space-y-2 min-w-0">
              <Display className="truncate">{greeting}</Display>
              <div className="flex flex-wrap items-center gap-1.5">
                <Text as="span" size="sm" tone="secondary">
                  {auth.is_logged_in
                    ? 'Synced with YouTube Music'
                    : 'Recommendations, quick picks, and charts'}
                </Text>
                {auth.is_logged_in && likedCount > 0 && (
                  <>
                    <Text as="span" size="sm" tone="muted">
                      ·
                    </Text>
                    <Mono tone="secondary">{likedCount} liked songs</Mono>
                  </>
                )}
              </div>
            </div>

            {resumeTrack && (
              <div
                onContextMenu={() => setContextMenuTarget({ track: resumeTrack })}
                className="rounded-lg bg-bg-card bragi-surface p-3 flex items-center gap-3 w-full md:w-[310px] shrink-0"
              >
                <MediaCover
                  src={resumeTrack.thumbnail_url}
                  fallbackSrc={trackThumbnailFallbackUrl(resumeTrack.video_id)}
                  alt={resumeTrack.title}
                  iconSize={18}
                  loading="eager"
                  className="h-11 w-11 rounded-sm shrink-0"
                />
                <div className="min-w-0 flex-1">
                  <Label>Resume</Label>
                  <Text as="div" size="md" weight="medium" tone="primary" truncate>
                    {resumeTrack.title}
                  </Text>
                  <button
                    type="button"
                    onClick={() => void openArtist(resumeTrack.artist, resumeTrack.artist_id)}
                    className="block max-w-full text-left text-[13px] leading-[18px] text-ink-secondary hover:text-ink-primary hover:underline truncate cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent rounded-sm"
                  >
                    {cleanArtistName(resumeTrack.artist) || resumeTrack.artist}
                  </button>
                </div>
                <PlayButton
                  size="sm"
                  playing={isResumeCurrent && isPlaying}
                  loading={isResumeCurrent && isBuffering}
                  label={isResumeCurrent && isPlaying ? 'Pause' : `Play ${resumeTrack.title}`}
                  onClick={() => {
                    if (isResumeCurrent) {
                      void togglePlayPause();
                    } else {
                      void playTrack(resumeTrack, [resumeTrack], 0);
                    }
                  }}
                />
              </div>
            )}
          </div>
        </section>
      )}

      {homeLoading && homeShelves.length === 0 ? (
        <div className="py-24 flex flex-col items-center gap-3">
          <span className="h-6 w-6 rounded-full border-2 border-accent border-t-transparent animate-spin" />
          <Text size="sm" tone="secondary">
            Loading recommendations...
          </Text>
        </div>
      ) : showEmpty ? (
        <div className="relative min-h-[340px] rounded-lg overflow-hidden flex flex-col items-center justify-center gap-3 text-center p-8">
          <AsciiField mode="fjord" mask="radial" />
          <div className="relative z-10 flex flex-col items-center gap-3">
            <Heading level={2}>Could not load recommendations</Heading>
            <Text size="sm" tone="secondary">
              Check your connection and try refreshing.
            </Text>
            <Button variant="primary" size="sm" onClick={() => void loadHome(true)}>
              Try again
            </Button>
          </div>
        </div>
      ) : (
        <div className="space-y-8">
          {homeShelves.map((shelf, sIdx) => (
            <ShelfSection
              key={`${shelf.title}-${sIdx}`}
              shelf={shelf}
              quickPicks={
                shelf.layout === 'track_list' ||
                (sIdx === 0 && shelf.items.every((i) => i.kind === 'track'))
              }
              currentVideoId={currentTrack?.video_id ?? null}
              isPlaying={isPlaying}
              onSelect={handleShelfItemClick}
              onArtistClick={(name, id) => void openArtist(name, id)}
              onTrackContextMenu={(track) => setContextMenuTarget({ track })}
              onCollectionContextMenu={(collection) => setContextMenuTarget({ collection })}
              onPlayAll={(tracks) => {
                if (tracks.length > 0) void playTrack(tracks[0], tracks, 0);
              }}
            />
          ))}
        </div>
      )}
    </div>
  );
}

function ShelfSection({
  shelf,
  quickPicks,
  currentVideoId,
  isPlaying,
  onSelect,
  onArtistClick,
  onTrackContextMenu,
  onCollectionContextMenu,
  onPlayAll,
}: {
  shelf: HomeShelf;
  quickPicks: boolean;
  currentVideoId: string | null;
  isPlaying: boolean;
  onSelect: (item: ShelfItem) => void;
  onArtistClick: (artistName: string, artistId?: string | null) => void;
  onTrackContextMenu: (track: TrackItem) => void;
  onCollectionContextMenu: (collection: {
    id: string;
    kind: 'album' | 'artist' | 'playlist' | 'track';
    title: string;
  }) => void;
  onPlayAll: (tracks: TrackItem[]) => void;
}) {
  const [expanded, setExpanded] = useState(false);

  if (quickPicks) {
    const initialTrackLimit = 12;
    const visible = expanded ? shelf.items : shelf.items.slice(0, initialTrackLimit);
    const canExpandTracks = shelf.items.length > initialTrackLimit;
    const allTracks = shelf.items.filter((i) => i.video_id).map(shelfItemToTrack);

    return (
      <section className="space-y-3">
        <div className="flex items-end justify-between gap-4">
          <div className="space-y-0.5">
            {shelf.subtitle && <Label>{shelf.subtitle}</Label>}
            <Heading level={2}>{shelf.title}</Heading>
          </div>
          <div className="flex items-center gap-1.5">
            {allTracks.length > 0 && (
              <Button variant="ghost" size="sm" onClick={() => onPlayAll(allTracks)}>
                Play all
              </Button>
            )}
            {canExpandTracks && (
              <Button variant="ghost" size="sm" onClick={() => setExpanded((v) => !v)}>
                {expanded ? 'Show less' : 'Show all'}
              </Button>
            )}
          </div>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-x-3 gap-y-1">
          {visible.map((item, idx) => {
            const isCurrent = Boolean(item.video_id && item.video_id === currentVideoId);
            const track = shelfItemToTrack(item);
            return (
              <TrackRow
                key={`${item.id}-${idx}`}
                compact
                title={track.title}
                artist={track.artist}
                durationSecs={track.duration_secs}
                thumbnailUrl={track.thumbnail_url}
                fallbackThumbnailUrl={trackThumbnailFallbackUrl(track.video_id)}
                playing={isCurrent}
                paused={!isPlaying}
                onClick={() => onSelect(item)}
                onArtistClick={() => onArtistClick(track.artist, track.artist_id)}
                onContextMenu={() => onTrackContextMenu(track)}
              />
            );
          })}
        </div>
      </section>
    );
  }

  const initialLimit = 6;
  const visibleItems = expanded ? shelf.items : shelf.items.slice(0, initialLimit);
  const canExpand = shelf.items.length > initialLimit;

  return (
    <section className="space-y-4">
      <div className="flex items-end justify-between gap-4">
        <div className="space-y-0.5">
          {shelf.subtitle && <Label>{shelf.subtitle}</Label>}
          <Heading level={2}>{shelf.title}</Heading>
        </div>
        {canExpand && (
          <Button variant="ghost" size="sm" onClick={() => setExpanded((v) => !v)}>
            {expanded ? 'Show less' : 'Show all'}
          </Button>
        )}
      </div>

      <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4">
        {visibleItems.map((item, iIdx) => {
          const isCurrent = Boolean(item.video_id && currentVideoId === item.video_id);
          const isArtistSubtitle =
            (item.kind === 'track' || item.kind === 'album') && Boolean(item.subtitle.trim());
          const displaySubtitle = isArtistSubtitle
            ? cleanArtistName(item.subtitle) || item.subtitle
            : item.subtitle || item.kind;
          return (
            <MediaCard
              key={`${item.id}-${iIdx}`}
              title={item.title}
              subtitle={displaySubtitle}
              thumbnailUrl={item.thumbnail_url}
              fallbackThumbnailUrl={trackThumbnailFallbackUrl(item.video_id)}
              playing={isCurrent}
              paused={!isPlaying}
              rounded={item.kind === 'artist' ? 'circle' : 'square'}
              onClick={() => onSelect(item)}
              onSubtitleClick={
                isArtistSubtitle
                  ? () => onArtistClick(displaySubtitle, item.artist_id)
                  : undefined
              }
              onContextMenu={() => {
                if (item.kind === 'track' || item.video_id) {
                  onTrackContextMenu(shelfItemToTrack(item));
                } else {
                  onCollectionContextMenu({
                    id: item.id,
                    kind: item.kind,
                    title: item.title,
                  });
                }
              }}
            />
          );
        })}
      </div>
    </section>
  );
}
