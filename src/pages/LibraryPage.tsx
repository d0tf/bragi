import { useEffect, useState } from 'react';
import {
  LogIn,
  RefreshCw,
  Play,
  Shuffle,
  AlertCircle,
  Library as LibraryIcon,
} from 'lucide-react';
import { Button, Card, Heading, MediaCover, Text } from '@/components/ui';
import { bragiApi, formatTime, type LibraryData } from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';
import type { TrackItem } from '@/types/bragi';

type LibraryFilter = 'all' | 'playlists' | 'liked' | 'history';

export function LibraryPage() {
  const auth = useAppStore((s) => s.auth);
  const player = useAppStore((s) => s.player);
  const setAuthModalOpen = useAppStore((s) => s.setAuthModalOpen);
  const playTrack = useAppStore((s) => s.playTrack);
  const openCollection = useAppStore((s) => s.openCollection);
  const setActiveTab = useAppStore((s) => s.setActiveTab);

  const [data, setData] = useState<LibraryData | null>(null);
  const [loading, setLoading] = useState(false);
  const [filter, setFilter] = useState<LibraryFilter>('all');

  const fetchLibrary = async () => {
    setLoading(true);
    try {
      const res = await bragiApi.getLibraryData();
      setData(res);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void fetchLibrary();
  }, [auth.is_logged_in]);

  const playShuffled = (tracks: TrackItem[]) => {
    if (tracks.length === 0) return;
    const copy = [...tracks];
    for (let i = copy.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [copy[i], copy[j]] = [copy[j], copy[i]];
    }
    void playTrack(copy[0], copy, 0);
  };

  const tabs: { id: LibraryFilter; label: string; count?: number }[] = [
    { id: 'all', label: 'All' },
    { id: 'playlists', label: 'Playlists', count: data?.playlists.length ?? 0 },
    { id: 'liked', label: 'Liked Songs', count: data?.liked_tracks.length ?? 0 },
    {
      id: 'history',
      label: 'History',
      count: (data?.history.length ?? 0) + (data?.local_recent.length ?? 0),
    },
  ];

  return (
    <div className="p-6 max-w-[1560px] mx-auto space-y-6 pb-10">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div className="space-y-1">
          <Heading level={1}>Library</Heading>
          <Text size="sm" tone="secondary">
            {auth.is_logged_in
              ? 'Synced playlists, liked songs, and listening history directly from YouTube Music.'
              : 'Local recently played tracks in Guest Mode. Sign in with YouTube Music to sync your library.'}
          </Text>
        </div>
        <Button variant="secondary" size="sm" loading={loading} onClick={fetchLibrary}>
          <RefreshCw size={13} strokeWidth={1.75} />
          Refresh
        </Button>
      </div>

      {/* Filter Tabs */}
      <div className="flex items-center gap-1.5 border-b border-border-hairline pb-3">
        {tabs.map((t) => {
          const active = filter === t.id;
          return (
            <button
              key={t.id}
              type="button"
              onClick={() => setFilter(t.id)}
              className={`bragi-pressable h-8 px-3 rounded-lg text-[12px] font-medium flex items-center gap-1.5 cursor-pointer ${
                active
                  ? 'bg-accent text-accent-ink'
                  : 'bg-bg-card text-ink-secondary hover:bg-bg-raised hover:text-ink-primary'
              }`}
            >
              <span>{t.label}</span>
              {typeof t.count === 'number' && t.count > 0 && (
                <span
                  className={`font-mono text-[10px] tabular-nums ${
                    active ? 'text-accent-ink/85' : 'text-ink-muted'
                  }`}
                >
                  {t.count}
                </span>
              )}
            </button>
          );
        })}
      </div>

      {/* Guest Callout */}
      {!auth.is_logged_in && (
        <Card padding="lg" className="flex flex-wrap items-center justify-between gap-4">
          <div className="space-y-1">
            <Heading level={3}>Sync your YouTube Music Library</Heading>
            <Text size="sm" tone="secondary">
              Connect your YouTube Music session to sync your real Liked Songs, playlists, history, and personalized Home.
            </Text>
          </div>
          <Button variant="primary" onClick={() => setAuthModalOpen(true)}>
            <LogIn size={14} strokeWidth={1.75} />
            Sign in with YouTube Music
          </Button>
        </Card>
      )}

      {/* Transparent OAuth Sync Notice (if Google ever restricts/limits an endpoint) */}
      {data?.sync_notice && (
        <Card padding="md" className="flex items-start gap-3 border border-accent/30">
          <AlertCircle size={16} strokeWidth={1.75} className="text-accent shrink-0 mt-0.5" />
          <div className="space-y-1">
            <Text size="sm" weight="medium" tone="primary">
              Google OAuth Library Sync Notice
            </Text>
            <Text size="xs" tone="secondary">
              {data.sync_notice}
            </Text>
          </div>
        </Card>
      )}

      {loading && !data ? (
        <div className="py-16 flex flex-col items-center gap-3">
          <span className="h-6 w-6 rounded-full border-2 border-accent border-t-transparent animate-spin" />
          <Text size="sm" tone="muted">
            Syncing your YouTube Music library...
          </Text>
        </div>
      ) : (
        <div className="space-y-8">
          {/* Playlists */}
          {(filter === 'all' || filter === 'playlists') && data && data.playlists.length > 0 && (
            <section className="space-y-3">
              <Heading level={2}>Saved Playlists</Heading>
              <div className="grid grid-cols-[repeat(auto-fill,minmax(176px,1fr))] gap-4">
                {data.playlists.map((pl) => (
                  <button
                    key={pl.id}
                    type="button"
                    onClick={() => {
                      setActiveTab('home');
                      void openCollection(pl.id, pl.kind);
                    }}
                    className="group bragi-pressable rounded-xl bg-bg-card bragi-surface p-3 text-left hover:bg-bg-raised cursor-pointer"
                  >
                    <div className="relative aspect-square w-full rounded-lg overflow-hidden bg-bg-deep mb-3">
                      <MediaCover
                        src={pl.thumbnail_url}
                        alt={pl.title}
                        iconSize={28}
                        className="h-full w-full"
                        imgClassName="bragi-media-card-img"
                      />
                      <span className="bragi-media-card-play absolute bottom-2.5 right-2.5 h-9 w-9 rounded-full bg-accent text-accent-ink flex items-center justify-center shadow-lg">
                        <Play size={14} strokeWidth={2} className="translate-x-[1px]" />
                      </span>
                    </div>
                    <Text as="div" size="sm" weight="medium" tone="primary" truncate>
                      {pl.title}
                    </Text>
                    <Text as="div" size="xs" tone="muted" truncate>
                      {pl.subtitle}
                    </Text>
                  </button>
                ))}
              </div>
            </section>
          )}

          {/* Liked Songs */}
          {(filter === 'all' || filter === 'liked') && data && data.liked_tracks.length > 0 && (
            <section className="space-y-3">
              <div className="flex items-center justify-between gap-3">
                <Heading level={2}>Liked Songs</Heading>
                <div className="flex items-center gap-2">
                  <Button
                    variant="primary"
                    size="sm"
                    onClick={() =>
                      void playTrack(data.liked_tracks[0], data.liked_tracks, 0)
                    }
                  >
                    <Play size={13} strokeWidth={2} />
                    Play All
                  </Button>
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => playShuffled(data.liked_tracks)}
                  >
                    <Shuffle size={13} strokeWidth={1.75} />
                    Shuffle
                  </Button>
                </div>
              </div>
              <TrackListCard
                tracks={filter === 'all' ? data.liked_tracks.slice(0, 12) : data.liked_tracks}
                currentVideoId={player.current_track?.video_id ?? null}
                onSelect={(t, idx) => void playTrack(t, data.liked_tracks, idx)}
              />
            </section>
          )}

          {/* Account Listening History */}
          {(filter === 'all' || filter === 'history') && data && data.history.length > 0 && (
            <section className="space-y-3">
              <div className="flex items-center justify-between gap-3">
                <Heading level={2}>Account History</Heading>
                <div className="flex items-center gap-2">
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => void playTrack(data.history[0], data.history, 0)}
                  >
                    <Play size={13} strokeWidth={2} />
                    Play All
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => playShuffled(data.history)}
                  >
                    <Shuffle size={13} strokeWidth={1.75} />
                    Shuffle
                  </Button>
                </div>
              </div>
              <TrackListCard
                tracks={filter === 'all' ? data.history.slice(0, 12) : data.history}
                currentVideoId={player.current_track?.video_id ?? null}
                onSelect={(t, idx) => void playTrack(t, data.history, idx)}
              />
            </section>
          )}

          {/* Local Recently Played */}
          {(filter === 'all' || filter === 'history') && (
            <section className="space-y-3">
              <Heading level={2}>Recently Played on This Device</Heading>
              {!data || data.local_recent.length === 0 ? (
                <Card padding="lg" className="py-10 flex flex-col items-center gap-2.5 text-center">
                  <LibraryIcon size={22} strokeWidth={1.75} className="text-ink-muted" />
                  <Text size="sm" tone="muted">
                    Tracks you play in Bragi will appear here automatically.
                  </Text>
                </Card>
              ) : (
                <TrackListCard
                  tracks={data.local_recent}
                  currentVideoId={player.current_track?.video_id ?? null}
                  onSelect={(t, idx) => void playTrack(t, data.local_recent, idx)}
                />
              )}
            </section>
          )}
        </div>
      )}
    </div>
  );
}

function TrackListCard({
  tracks,
  currentVideoId,
  onSelect,
}: {
  tracks: TrackItem[];
  currentVideoId: string | null;
  onSelect: (track: TrackItem, index: number) => void;
}) {
  const [visibleCount, setVisibleCount] = useState(60);

  useEffect(() => {
    setVisibleCount(60);
  }, [tracks]);

  const visible = tracks.slice(0, visibleCount);
  const remaining = tracks.length - visible.length;

  return (
    <Card padding="sm" className="divide-y divide-border-hairline">
      {visible.map((t, idx) => {
        const isCurrent = currentVideoId === t.video_id;
        return (
          <button
            key={`${t.video_id}-${idx}`}
            type="button"
            onClick={() => onSelect(t, idx)}
            style={{ contentVisibility: 'auto', containIntrinsicSize: '48px' }}
            className={`bragi-pressable w-full h-12 px-3 rounded-sm flex items-center gap-3 text-left cursor-pointer ${
              isCurrent ? 'bg-accent-subtle' : 'hover:bg-bg-raised'
            }`}
          >
            <MediaCover
              src={t.thumbnail_url}
              alt={t.title}
              iconSize={14}
              className="h-8 w-8 rounded-sm shrink-0"
            />
            <div className="min-w-0 flex-1">
              <Text
                as="div"
                size="sm"
                weight="medium"
                tone={isCurrent ? 'accent' : 'primary'}
                truncate
              >
                {t.title}
              </Text>
              <Text as="div" size="xs" tone="muted" truncate>
                {t.artist}
              </Text>
            </div>
            <Text as="span" size="xs" tone="muted" mono>
              {t.duration_secs > 0 ? formatTime(t.duration_secs) : ''}
            </Text>
          </button>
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
