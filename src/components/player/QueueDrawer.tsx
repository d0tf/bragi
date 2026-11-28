import { useState } from 'react';
import { X, ListMusic } from 'lucide-react';
import {
  Button,
  Heading,
  IconButton,
  Label,
  Mono,
  QueueItem,
  Text,
  Toggle,
} from '@/components/ui';
import { useAppStore } from '@/stores/appStore';

/**
 * 360px Up Next drawer on bg-deep with --ease-drawer entrance (DESIGN.md §7 & §8).
 */
export function QueueDrawer() {
  const open = useAppStore((s) => s.queueOpen);
  const setOpen = useAppStore((s) => s.setQueueOpen);
  const player = useAppStore((s) => s.player);
  const config = useAppStore((s) => s.config);
  const playTrack = useAppStore((s) => s.playTrack);
  const loadMoreRadio = useAppStore((s) => s.loadMoreRadio);
  const updateConfig = useAppStore((s) => s.updateConfig);
  const [discovering, setDiscovering] = useState(false);

  if (!open) return null;

  const autoDiscover = config?.general.auto_discover_radio ?? true;
  const currentTrack = player.queue[player.queue_index] ?? player.current_track;
  const upcoming = player.queue
    .map((track, idx) => ({ track, idx }))
    .filter(({ idx }) => idx > player.queue_index);

  const handleToggleAutoDiscover = (next: boolean) => {
    if (!config) return;
    const draft = structuredClone(config);
    draft.general.auto_discover_radio = next;
    void updateConfig(draft);
  };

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
      aria-label="Up next queue"
      className="bragi-drawer-right w-[360px] shrink-0 bg-bg-deep border-l border-hairline flex flex-col"
    >
      <div className="h-12 px-4 border-b border-hairline flex items-center justify-between shrink-0">
        <div className="flex items-center gap-2">
          <Heading level={3}>Up next</Heading>
          {player.queue.length > 0 && <Mono tone="muted">{player.queue.length}</Mono>}
        </div>
        <IconButton label="Close queue" size="sm" onClick={() => setOpen(false)}>
          <X size={16} strokeWidth={1.75} />
        </IconButton>
      </div>

      {player.queue.length === 0 ? (
        <div className="flex-1 p-8 flex flex-col items-center justify-center gap-3 text-center">
          <ListMusic size={22} strokeWidth={1.75} className="text-ink-muted" />
          <Text size="sm" tone="secondary">
            Queue is empty. Play a track to start listening.
          </Text>
        </div>
      ) : (
        <>
          {/* Pinned Now playing */}
          {currentTrack && (
            <div className="px-3 pt-3 pb-2 border-b border-hairline shrink-0 space-y-2">
              <Label className="px-2">Now playing</Label>
              <QueueItem
                title={currentTrack.title}
                artist={currentTrack.artist}
                durationSecs={currentTrack.duration_secs}
                thumbnailUrl={currentTrack.thumbnail_url}
                current
                paused={!player.is_playing}
                onClick={() => void playTrack(currentTrack, player.queue, player.queue_index)}
              />
            </div>
          )}

          {/* Scrollable Next up list */}
          <div className="flex-1 overflow-y-auto px-3 py-3 space-y-1">
            <Label className="px-2 pb-1">Next up</Label>
            {upcoming.length === 0 ? (
              <div className="px-2 py-4">
                <Text size="sm" tone="secondary">
                  End of queue.
                </Text>
              </div>
            ) : (
              upcoming.map(({ track, idx }) => (
                <QueueItem
                  key={`${track.video_id}-${idx}`}
                  title={track.title}
                  artist={track.artist}
                  durationSecs={track.duration_secs}
                  thumbnailUrl={track.thumbnail_url}
                  onClick={() => void playTrack(track, player.queue, idx)}
                />
              ))
            )}
          </div>

          {/* Footer: auto-discover toggle + manual secondary action */}
          <div className="border-t border-hairline p-4 space-y-3 shrink-0">
            <div className="flex items-center justify-between gap-4">
              <Text size="sm" tone="secondary">
                When the queue ends, keep playing similar songs.
              </Text>
              <Toggle
                label="Keep playing similar songs"
                checked={autoDiscover}
                onChange={handleToggleAutoDiscover}
              />
            </div>
            <Button
              variant="secondary"
              size="sm"
              loading={discovering}
              onClick={() => void handleDiscoverMore()}
              className="w-full"
            >
              Discover more tracks
            </Button>
          </div>
        </>
      )}
    </aside>
  );
}
