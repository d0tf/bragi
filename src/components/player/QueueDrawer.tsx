import { useState } from 'react';
import { X, Play, ListMusic, Radio } from 'lucide-react';
import { Button, Heading, IconButton, MediaCover, Text } from '@/components/ui';
import { formatTime } from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';

export function QueueDrawer() {
  const open = useAppStore((s) => s.queueOpen);
  const setOpen = useAppStore((s) => s.setQueueOpen);
  const player = useAppStore((s) => s.player);
  const playTrack = useAppStore((s) => s.playTrack);
  const loadMoreRadio = useAppStore((s) => s.loadMoreRadio);
  const [discovering, setDiscovering] = useState(false);

  if (!open) return null;

  const handleDiscoverMore = async () => {
    setDiscovering(true);
    try {
      await loadMoreRadio();
    } finally {
      setDiscovering(false);
    }
  };

  return (
    <aside
      aria-label="Up Next Queue"
      className="bragi-drawer-right w-[320px] shrink-0 bg-bg-deep border-l border-border-hairline flex flex-col"
    >
      <div className="h-12 px-4 border-b border-border-hairline flex items-center justify-between">
        <div className="flex items-center gap-2">
          <Heading level={3}>Up Next</Heading>
          {player.queue.length > 0 && (
            <Text as="span" size="xs" tone="muted" mono>
              {player.queue.length}
            </Text>
          )}
        </div>
        <IconButton label="Close Queue" size="sm" onClick={() => setOpen(false)}>
          <X size={14} strokeWidth={1.75} />
        </IconButton>
      </div>

      <div className="flex-1 overflow-y-auto p-2 space-y-1">
        {player.queue.length === 0 ? (
          <div className="p-8 flex flex-col items-center gap-2.5 text-center">
            <ListMusic size={22} strokeWidth={1.75} className="text-ink-muted" />
            <Text size="sm" tone="muted">
              Queue is empty. Play any track to start an infinite YouTube Music radio queue.
            </Text>
          </div>
        ) : (
          <>
            {player.queue.map((track, idx) => {
              const current = idx === player.queue_index;
              return (
                <button
                  key={`${track.video_id}-${idx}`}
                  type="button"
                  onClick={() => void playTrack(track, player.queue, idx)}
                  className={`bragi-pressable w-full flex items-center gap-3 p-2 rounded-lg text-left cursor-pointer ${
                    current
                      ? 'bg-bg-raised border border-accent/35'
                      : 'hover:bg-bg-card border border-transparent'
                  }`}
                >
                  <div className="relative h-9 w-9 rounded-sm overflow-hidden bg-bg-raised shrink-0">
                    <MediaCover
                      src={track.thumbnail_url}
                      alt={track.title}
                      iconSize={14}
                      className="h-full w-full"
                    />
                    {current && (
                      <div className="absolute inset-0 bg-black/55 flex items-center justify-center text-accent">
                        <Play size={13} strokeWidth={2} />
                      </div>
                    )}
                  </div>
                  <div className="min-w-0 flex-1">
                    <Text
                      as="div"
                      size="xs"
                      weight="medium"
                      tone={current ? 'accent' : 'primary'}
                      truncate
                    >
                      {track.title}
                    </Text>
                    <Text as="div" size="xs" tone="muted" truncate>
                      {track.artist}
                    </Text>
                  </div>
                  {track.duration_secs > 0 && (
                    <Text as="span" size="xs" tone="muted" mono>
                      {formatTime(track.duration_secs)}
                    </Text>
                  )}
                </button>
              );
            })}

            <div className="pt-2 pb-3 px-2 flex flex-col items-center gap-2 border-t border-border-hairline mt-2">
              <div className="flex items-center gap-1.5 text-ink-muted">
                <Radio size={12} strokeWidth={1.75} className="text-accent" />
                <Text as="span" size="xs" tone="muted">
                  Auto-discover radio adds similar songs continuously
                </Text>
              </div>
              <Button
                variant="secondary"
                size="sm"
                loading={discovering}
                onClick={() => void handleDiscoverMore()}
              >
                Discover More Tracks
              </Button>
            </div>
          </>
        )}
      </div>
    </aside>
  );
}
