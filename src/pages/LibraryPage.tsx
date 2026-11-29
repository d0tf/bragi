import { useEffect, useState } from 'react';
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
  Text,
  TrackListHeader,
  TrackRow,
} from '@/components/ui';
import { AsciiField } from '@/components/ui/AsciiField';
import { cleanArtistName } from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';
import type { TrackItem } from '@/types/bragi';

type LibraryFilter = 'all' | 'playlists' | 'liked' | 'history';

export function LibraryPage() {
  const auth = useAppStore((s) => s.auth);
  const currentVideoId = useAppStore((s) => s.player.current_track?.video_id ?? null);
  const isPlaying = useAppStore((s) => s.player.is_playing);
  const data = useAppStore((s) => s.libraryData);
  const loading = useAppStore((s) => s.libraryLoading);
  const loadLibrary = useAppStore((s) => s.loadLibrary);
  const setAuthModalOpen = useAppStore((s) => s.setAuthModalOpen);
  const playTrack = useAppStore((s) => s.playTrack);
  const openCollection = useAppStore((s) => s.openCollection);
  const openArtist = useAppStore((s) => s.openArtist);

  const [filter, setFilter] = useState<LibraryFilter>('all');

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

  const historyTotal = (data?.history.length ?? 0) + (data?.local_recent.length ?? 0);
  const tabs: { id: LibraryFilter; label: string; count?: number }[] = [
    { id: 'all', label: 'All' },
    { id: 'playlists', label: 'Playlists', count: data?.playlists.length ?? 0 },
    { id: 'liked', label: 'Liked songs', count: data?.liked_tracks.length ?? 0 },
    { id: 'history', label: 'History', count: historyTotal },
  ];

  return (
    <div className="p-8 max-w-[1280px] mx-auto space-y-6 pb-12">
      {/* Header with subtle Aurora ASCII band (DESIGN.md §5 & §8) */}
      <div className="relative rounded-lg overflow-hidden py-3 space-y-4">
        <div className="absolute inset-y-0 right-0 w-[52%] pointer-events-none">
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

        {/* Neutral filter chips — selected inverts to ink-primary, never crimson */}
        <div className="relative z-10 flex flex-wrap items-center gap-2">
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
      ) : (
        <div className="space-y-8">
          {(filter === 'all' || filter === 'playlists') && data && data.playlists.length > 0 && (
            <section className="space-y-4">
              <Heading level={2}>Saved playlists</Heading>
              <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4">
                {data.playlists.map((pl) => (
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

          {(filter === 'all' || filter === 'liked') && data && data.liked_tracks.length > 0 && (
            <section className="space-y-3">
              <div className="flex items-center justify-between gap-3">
                <Heading level={2}>Liked songs</Heading>
                <div className="flex items-center gap-2">
                  <Button
                    variant="primary"
                    size="sm"
                    onClick={() => void playTrack(data.liked_tracks[0], data.liked_tracks, 0)}
                  >
                    <Play size={13} fill="currentColor" strokeWidth={0} />
                    Play all
                  </Button>
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => playShuffled(data.liked_tracks)}
                  >
                    <Shuffle size={14} strokeWidth={1.75} />
                    Shuffle
                  </Button>
                </div>
              </div>
              <TrackTableCard
                tracks={filter === 'all' ? data.liked_tracks.slice(0, 12) : data.liked_tracks}
                currentVideoId={currentVideoId}
                isPlaying={isPlaying}
                onSelect={(t, idx) => void playTrack(t, data.liked_tracks, idx)}
                onArtistClick={(t) => void openArtist(t.artist, t.artist_id)}
              />
            </section>
          )}

          {(filter === 'all' || filter === 'history') && data && data.history.length > 0 && (
            <section className="space-y-3">
              <div className="flex items-center justify-between gap-3">
                <Heading level={2}>Account history</Heading>
                <div className="flex items-center gap-2">
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => void playTrack(data.history[0], data.history, 0)}
                  >
                    <Play size={13} fill="currentColor" strokeWidth={0} />
                    Play all
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => playShuffled(data.history)}
                  >
                    <Shuffle size={14} strokeWidth={1.75} />
                    Shuffle
                  </Button>
                </div>
              </div>
              <TrackTableCard
                tracks={filter === 'all' ? data.history.slice(0, 12) : data.history}
                currentVideoId={currentVideoId}
                isPlaying={isPlaying}
                onSelect={(t, idx) => void playTrack(t, data.history, idx)}
                onArtistClick={(t) => void openArtist(t.artist, t.artist_id)}
              />
            </section>
          )}

          {(filter === 'all' || filter === 'history') && (
            <section className="space-y-3">
              <Heading level={2}>Recently played on this device</Heading>
              {!data || data.local_recent.length === 0 ? (
                <Card padding="lg" className="py-10 text-center">
                  <Text size="sm" tone="secondary">
                    Tracks you play in Bragi appear here automatically.
                  </Text>
                </Card>
              ) : (
                <TrackTableCard
                  tracks={data.local_recent}
                  currentVideoId={currentVideoId}
                  isPlaying={isPlaying}
                  onSelect={(t, idx) => void playTrack(t, data.local_recent, idx)}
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
  tracks,
  currentVideoId,
  isPlaying,
  onSelect,
  onArtistClick,
}: {
  tracks: TrackItem[];
  currentVideoId: string | null;
  isPlaying: boolean;
  onSelect: (track: TrackItem, index: number) => void;
  onArtistClick: (track: TrackItem) => void;
}) {
  const setContextMenuTarget = useAppStore((s) => s.setContextMenuTarget);
  const [visibleCount, setVisibleCount] = useState(60);

  useEffect(() => {
    setVisibleCount(60);
  }, [tracks]);

  const visible = tracks.slice(0, visibleCount);
  const remaining = tracks.length - visible.length;

  return (
    <Card padding="sm" className="@container space-y-0.5">
      <TrackListHeader />
      {visible.map((t, idx) => {
        const isCurrent = currentVideoId === t.video_id;
        return (
          <TrackRow
            key={`${t.video_id}-${idx}`}
            index={idx}
            title={t.title}
            artist={cleanArtistName(t.artist) || t.artist}
            album={t.album}
            durationSecs={t.duration_secs}
            thumbnailUrl={t.thumbnail_url}
            playing={isCurrent}
            paused={!isPlaying}
            style={{ contentVisibility: 'auto', containIntrinsicSize: '56px' }}
            onClick={() => onSelect(t, idx)}
            onArtistClick={() => onArtistClick(t)}
            onContextMenu={() => setContextMenuTarget({ track: t })}
          />
        );
      })}
      {remaining > 0 && (
        <div className="pt-2 pb-1 flex justify-center">
          <Button
            variant="ghost"
            size="sm"
            onClick={() => setVisibleCount((c) => c + 100)}
          >
            Show {Math.min(100, remaining)} more ({remaining} remaining)
          </Button>
        </div>
      )}
    </Card>
  );
}
