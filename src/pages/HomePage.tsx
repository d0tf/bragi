import { ArrowLeft, Play, RefreshCw, Compass } from 'lucide-react';
import { Button, Card, Heading, Text } from '@/components/ui';
import { formatTime } from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';
import type { HomeShelf, ShelfItem, TrackItem } from '@/types/bragi';

function getGreeting(): string {
  const h = new Date().getHours();
  if (h < 12) return 'Good morning';
  if (h < 18) return 'Good afternoon';
  return 'Good evening';
}

export function HomePage() {
  const homeShelves = useAppStore((s) => s.homeShelves);
  const homeLoading = useAppStore((s) => s.homeLoading);
  const activeCollection = useAppStore((s) => s.activeCollection);
  const collectionLoading = useAppStore((s) => s.collectionLoading);
  const auth = useAppStore((s) => s.auth);
  const player = useAppStore((s) => s.player);

  const loadHome = useAppStore((s) => s.loadHome);
  const openCollection = useAppStore((s) => s.openCollection);
  const closeCollection = useAppStore((s) => s.closeCollection);
  const playTrack = useAppStore((s) => s.playTrack);

  const handleShelfItemClick = (item: ShelfItem, shelfItems: ShelfItem[]) => {
    if (item.kind === 'track' && item.video_id) {
      const tracks: TrackItem[] = shelfItems
        .filter((s) => s.kind === 'track' && s.video_id)
        .map((s) => ({
          video_id: s.video_id!,
          title: s.title,
          artist: s.subtitle || 'Unknown Artist',
          duration_secs: s.duration_secs ?? 0,
          thumbnail_url: s.thumbnail_url,
        }));
      const clickedIdx = Math.max(
        0,
        tracks.findIndex((t) => t.video_id === item.video_id),
      );
      void playTrack(tracks[clickedIdx], tracks, clickedIdx);
    } else {
      void openCollection(item.id, item.kind);
    }
  };

  // Collection detail drill-down view
  if (activeCollection || collectionLoading) {
    return (
      <div className="p-6 max-w-[1220px] mx-auto space-y-6">
        <Button variant="ghost" size="sm" onClick={closeCollection}>
          <ArrowLeft size={14} strokeWidth={1.75} />
          Back to Home
        </Button>

        {collectionLoading || !activeCollection ? (
          <div className="py-20 flex flex-col items-center gap-3">
            <span className="h-6 w-6 rounded-full border-2 border-accent border-t-transparent animate-spin" />
            <Text size="sm" tone="muted">
              Loading collection...
            </Text>
          </div>
        ) : (
          <>
            <div className="flex flex-col sm:flex-row items-start sm:items-end gap-6">
              <img
                src={activeCollection.thumbnail_url}
                alt={activeCollection.title}
                className="h-44 w-44 rounded-xl object-cover bg-bg-raised bragi-floating shrink-0"
              />
              <div className="space-y-3 min-w-0">
                <Text as="span" size="xs" tone="accent" weight="medium">
                  {activeCollection.kind.toUpperCase()}
                </Text>
                <Heading level={1}>{activeCollection.title}</Heading>
                <Text size="sm" tone="secondary">
                  {activeCollection.subtitle} · {activeCollection.tracks.length} tracks
                </Text>
                {activeCollection.tracks.length > 0 && (
                  <Button
                    variant="primary"
                    onClick={() =>
                      void playTrack(
                        activeCollection.tracks[0],
                        activeCollection.tracks,
                        0,
                      )
                    }
                  >
                    <Play size={14} strokeWidth={2} />
                    Play All
                  </Button>
                )}
              </div>
            </div>

            <Card padding="sm" className="divide-y divide-border-hairline">
              {activeCollection.tracks.map((track, idx) => {
                const isCurrent = player.current_track?.video_id === track.video_id;
                return (
                  <button
                    key={`${track.video_id}-${idx}`}
                    type="button"
                    onClick={() =>
                      void playTrack(track, activeCollection.tracks, idx)
                    }
                    className={`bragi-pressable w-full h-12 px-3 rounded-sm flex items-center gap-3 text-left cursor-pointer ${
                      isCurrent ? 'bg-accent-subtle' : 'hover:bg-bg-raised'
                    }`}
                  >
                    <Text as="span" size="xs" tone="muted" align="right" mono className="w-6">
                      {idx + 1}
                    </Text>
                    <img
                      src={track.thumbnail_url}
                      alt={track.title}
                      className="h-8 w-8 rounded-sm object-cover bg-bg-raised shrink-0"
                    />
                    <div className="min-w-0 flex-1">
                      <Text
                        as="div"
                        size="sm"
                        weight="medium"
                        tone={isCurrent ? 'accent' : 'primary'}
                        truncate
                      >
                        {track.title}
                      </Text>
                      <Text as="div" size="xs" tone="muted" truncate>
                        {track.artist}
                      </Text>
                    </div>
                    <Text as="span" size="xs" tone="muted" mono>
                      {track.duration_secs > 0 ? formatTime(track.duration_secs) : ''}
                    </Text>
                  </button>
                );
              })}
            </Card>
          </>
        )}
      </div>
    );
  }

  return (
    <div className="p-6 max-w-[1320px] mx-auto space-y-7 pb-10">
      {/* Compact Music-First Header (no oversized Hero card) */}
      <div className="flex items-center justify-between gap-4">
        <div>
          <Heading level={1}>
            {auth.is_logged_in && auth.account_name
              ? `${getGreeting()}, ${auth.account_name}`
              : getGreeting()}
          </Heading>
          <Text size="xs" tone="muted">
            {auth.is_logged_in
              ? 'Personalized recommendations synced with YouTube Music'
              : 'Live YouTube Music recommendations, quick picks, and charts'}
          </Text>
        </div>

        <Button
          variant="secondary"
          size="sm"
          loading={homeLoading}
          onClick={() => void loadHome(true)}
        >
          <RefreshCw size={13} strokeWidth={1.75} />
          Refresh
        </Button>
      </div>

      {homeLoading && homeShelves.length === 0 ? (
        <div className="py-24 flex flex-col items-center gap-3">
          <span className="h-6 w-6 rounded-full border-2 border-accent border-t-transparent animate-spin" />
          <Text size="sm" tone="muted">
            Loading recommendations from YouTube Music...
          </Text>
        </div>
      ) : homeShelves.length === 0 ? (
        <Card padding="lg" className="py-14 flex flex-col items-center gap-3 text-center">
          <div className="h-11 w-11 rounded-xl bg-bg-raised flex items-center justify-center text-ink-muted">
            <Compass size={20} strokeWidth={1.75} />
          </div>
          <Heading level={3}>Could not load recommendations</Heading>
          <Text size="sm" tone="muted">
            Check your internet connection and try refreshing.
          </Text>
          <Button variant="primary" size="sm" onClick={() => void loadHome(true)}>
            Try Again
          </Button>
        </Card>
      ) : (
        <div className="space-y-8">
          {homeShelves.map((shelf, sIdx) => (
            <ShelfSection
              key={`${shelf.title}-${sIdx}`}
              shelf={shelf}
              compactTrackGrid={
                sIdx === 0 && shelf.items.every((i) => i.kind === 'track')
              }
              currentVideoId={player.current_track?.video_id ?? null}
              onSelect={(item) => handleShelfItemClick(item, shelf.items)}
            />
          ))}
        </div>
      )}
    </div>
  );
}

function ShelfSection({
  shelf,
  compactTrackGrid,
  currentVideoId,
  onSelect,
}: {
  shelf: HomeShelf;
  compactTrackGrid: boolean;
  currentVideoId: string | null;
  onSelect: (item: ShelfItem) => void;
}) {
  return (
    <section className="space-y-3">
      <div>
        {shelf.subtitle && (
          <Text as="div" size="xs" tone="muted">
            {shelf.subtitle}
          </Text>
        )}
        <Heading level={2}>{shelf.title}</Heading>
      </div>

      {compactTrackGrid ? (
        /* YouTube Music-style compact Quick Picks 3-column track grid */
        <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-2">
          {shelf.items.slice(0, 12).map((item, idx) => {
            const isCurrent = Boolean(item.video_id && item.video_id === currentVideoId);
            return (
              <button
                key={`${item.id}-${idx}`}
                type="button"
                onClick={() => onSelect(item)}
                className={`group bragi-pressable rounded-xl bg-bg-card bragi-surface p-2 flex items-center gap-3 text-left cursor-pointer ${
                  isCurrent ? 'ring-1 ring-accent/60 bg-bg-raised' : 'hover:bg-bg-raised'
                }`}
              >
                <div className="relative h-12 w-12 rounded-sm overflow-hidden bg-bg-deep shrink-0">
                  <img
                    src={item.thumbnail_url}
                    alt={item.title}
                    loading="lazy"
                    className="bragi-media-card-img h-full w-full object-cover"
                  />
                  <span className="bragi-media-card-play absolute inset-0 bg-black/55 flex items-center justify-center text-white">
                    <Play size={15} strokeWidth={2} className="translate-x-[1px]" />
                  </span>
                </div>
                <div className="min-w-0 flex-1">
                  <Text
                    as="div"
                    size="sm"
                    weight="medium"
                    tone={isCurrent ? 'accent' : 'primary'}
                    truncate
                  >
                    {item.title}
                  </Text>
                  <Text as="div" size="xs" tone="muted" truncate>
                    {item.subtitle}
                  </Text>
                </div>
              </button>
            );
          })}
        </div>
      ) : (
        /* Rich cover grid with Emil Kowalski hover micro-interactions */
        <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 xl:grid-cols-6 gap-3.5">
          {shelf.items.slice(0, 12).map((item, iIdx) => {
            const isCurrent = Boolean(item.video_id && currentVideoId === item.video_id);
            return (
              <button
                key={`${item.id}-${iIdx}`}
                type="button"
                onClick={() => onSelect(item)}
                className={`group bragi-pressable rounded-xl bg-bg-card bragi-surface p-2 text-left cursor-pointer focus-visible:outline-2 focus-visible:outline-accent ${
                  isCurrent ? 'ring-1 ring-accent/60 bg-bg-raised' : 'hover:bg-bg-raised'
                }`}
              >
                <div className="relative aspect-square w-full rounded-sm overflow-hidden bg-bg-deep mb-2.5">
                  {item.thumbnail_url ? (
                    <img
                      src={item.thumbnail_url}
                      alt={item.title}
                      loading="lazy"
                      className="bragi-media-card-img h-full w-full object-cover"
                    />
                  ) : (
                    <div className="h-full w-full flex items-center justify-center font-mono text-ink-muted">
                      ᚫ
                    </div>
                  )}
                  <span className="bragi-media-card-play absolute bottom-2 right-2 h-9 w-9 rounded-full bg-accent text-accent-ink flex items-center justify-center shadow-[0_6px_16px_rgba(0,0,0,0.5)]">
                    <Play size={14} strokeWidth={2} className="translate-x-[1px]" />
                  </span>
                </div>
                <Text
                  as="div"
                  size="sm"
                  weight="medium"
                  tone={isCurrent ? 'accent' : 'primary'}
                  truncate
                >
                  {item.title}
                </Text>
                <Text as="div" size="xs" tone="muted" truncate>
                  {item.subtitle || item.kind}
                </Text>
              </button>
            );
          })}
        </div>
      )}
    </section>
  );
}
