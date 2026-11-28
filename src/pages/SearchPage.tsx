import { useState } from 'react';
import { Search as SearchIcon, Play } from 'lucide-react';
import { Button, Card, Heading, Input, MediaCover, Text } from '@/components/ui';
import { bragiApi, formatTime } from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';
import type { ShelfItem, TrackItem } from '@/types/bragi';

export function SearchPage() {
  const player = useAppStore((s) => s.player);
  const playTrack = useAppStore((s) => s.playTrack);
  const openCollection = useAppStore((s) => s.openCollection);
  const setActiveTab = useAppStore((s) => s.setActiveTab);

  const [query, setQuery] = useState('');
  const [loading, setLoading] = useState(false);
  const [tracks, setTracks] = useState<TrackItem[]>([]);
  const [collections, setCollections] = useState<ShelfItem[]>([]);
  const [searched, setSearched] = useState(false);

  const handleSearch = async (e?: React.FormEvent) => {
    e?.preventDefault();
    const q = query.trim();
    if (!q) return;
    setLoading(true);
    setSearched(true);
    try {
      const [t, c] = await bragiApi.searchMusic(q);
      setTracks(t);
      setCollections(c);
    } finally {
      setLoading(false);
    }
  };

  return (
    <div className="p-6 max-w-[1220px] mx-auto space-y-6 pb-10">
      <div className="space-y-1">
        <Heading level={1}>Search</Heading>
        <Text size="sm" tone="secondary">
          Find songs, albums, and playlists directly on YouTube Music.
        </Text>
      </div>

      <form onSubmit={handleSearch} className="flex items-center gap-2 max-w-xl">
        <div className="relative flex-1">
          <SearchIcon
            size={15}
            strokeWidth={1.75}
            className="absolute left-3 top-1/2 -translate-y-1/2 text-ink-muted pointer-events-none"
          />
          <Input
            id="bragi-search-input"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search tracks, artists, albums..."
            className="pl-9"
            autoFocus
          />
        </div>
        <Button type="submit" variant="primary" loading={loading}>
          Search
        </Button>
      </form>

      {!searched ? (
        <Card padding="lg" className="py-16 flex flex-col items-center gap-3 text-center">
          <div className="h-11 w-11 rounded-xl bg-bg-raised flex items-center justify-center text-ink-muted">
            <SearchIcon size={20} strokeWidth={1.75} />
          </div>
          <Heading level={3}>Search YouTube Music</Heading>
          <Text size="sm" tone="muted">
            Zero tracking parameters, ad-free adaptive Opus & AAC playback.
          </Text>
        </Card>
      ) : loading ? (
        <div className="py-16 flex flex-col items-center gap-3">
          <span className="h-6 w-6 rounded-full border-2 border-accent border-t-transparent animate-spin" />
          <Text size="sm" tone="muted">
            Searching...
          </Text>
        </div>
      ) : (
        <div className="space-y-8">
          <section className="space-y-3">
            <Heading level={2}>Songs</Heading>
            {tracks.length === 0 ? (
              <Text size="sm" tone="muted">
                No matching tracks found.
              </Text>
            ) : (
              <Card padding="sm" className="divide-y divide-border-hairline">
                {tracks.slice(0, 15).map((track, idx) => {
                  const isCurrent = player.current_track?.video_id === track.video_id;
                  return (
                    <button
                      key={`${track.video_id}-${idx}`}
                      type="button"
                      onClick={() => void playTrack(track, tracks, idx)}
                      className={`bragi-pressable w-full h-12 px-3 rounded-sm flex items-center gap-3 text-left cursor-pointer ${
                        isCurrent ? 'bg-accent-subtle' : 'hover:bg-bg-raised'
                      }`}
                    >
                      <div className="relative h-9 w-9 rounded-sm overflow-hidden bg-bg-deep shrink-0">
                        <MediaCover
                          src={track.thumbnail_url}
                          alt={track.title}
                          iconSize={15}
                          className="h-full w-full"
                        />
                        {isCurrent && (
                          <span className="absolute inset-0 bg-black/55 flex items-center justify-center text-accent">
                            <Play size={13} strokeWidth={2} />
                          </span>
                        )}
                      </div>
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
                          {track.album ? ` · ${track.album}` : ''}
                        </Text>
                      </div>
                      <Text as="span" size="xs" tone="muted" mono>
                        {track.duration_secs > 0 ? formatTime(track.duration_secs) : ''}
                      </Text>
                    </button>
                  );
                })}
              </Card>
            )}
          </section>

          {collections.length > 0 && (
            <section className="space-y-3">
              <Heading level={2}>Albums & Playlists</Heading>
              <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 xl:grid-cols-6 gap-3.5">
                {collections.map((item, idx) => (
                  <button
                    key={`${item.id}-${idx}`}
                    type="button"
                    onClick={() => {
                      setActiveTab('home');
                      void openCollection(item.id, item.kind);
                    }}
                    className="group bragi-pressable rounded-xl bg-bg-card bragi-surface p-2 text-left hover:bg-bg-raised cursor-pointer"
                  >
                    <div className="relative aspect-square w-full rounded-sm overflow-hidden bg-bg-deep mb-2">
                      <MediaCover
                        src={item.thumbnail_url}
                        alt={item.title}
                        iconSize={24}
                        className="h-full w-full"
                        imgClassName="bragi-media-card-img"
                      />
                    </div>
                    <Text as="div" size="sm" weight="medium" tone="primary" truncate>
                      {item.title}
                    </Text>
                    <Text as="div" size="xs" tone="muted" truncate>
                      {item.subtitle}
                    </Text>
                  </button>
                ))}
              </div>
            </section>
          )}
        </div>
      )}
    </div>
  );
}
