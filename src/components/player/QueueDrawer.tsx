import { useRef, useState } from 'react';
import { X, ListMusic } from 'lucide-react';
import {
  Button,
  Heading,
  IconButton,
  Label,
  Mono,
  QueueItem,
  Text,
} from '@/components/ui';
import { cleanArtistName } from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';

/**
 * 360px Up Next drawer on bg-deep with --ease-drawer entrance.
 * Automatically discovers and appends similar YouTube Music Radio tracks as you scroll near the bottom.
 */
export function QueueDrawer() {
  const open = useAppStore((s) => s.queueOpen);
  const setOpen = useAppStore((s) => s.setQueueOpen);
  const queue = useAppStore((s) => s.player.queue);
  const queueIndex = useAppStore((s) => s.player.queue_index);
  const playerCurrentTrack = useAppStore((s) => s.player.current_track);
  const isPlaying = useAppStore((s) => s.player.is_playing);
  const config = useAppStore((s) => s.config);
  const playTrack = useAppStore((s) => s.playTrack);
  const openArtist = useAppStore((s) => s.openArtist);
  const loadMoreRadio = useAppStore((s) => s.loadMoreRadio);
  const removeFromQueue = useAppStore((s) => s.removeFromQueue);
  const reorderQueue = useAppStore((s) => s.reorderQueue);
  const clearUpcomingQueue = useAppStore((s) => s.clearUpcomingQueue);
  const setContextMenuTarget = useAppStore((s) => s.setContextMenuTarget);

  const [discovering, setDiscovering] = useState(false);
  const [dragIndex, setDragIndex] = useState<number | null>(null);
  const [dropTarget, setDropTarget] = useState<{ idx: number; edge: 'before' | 'after' } | null>(
    null,
  );
  const inFlightRef = useRef(false);

  if (!open) return null;

  const autoDiscover = config?.general.auto_discover_radio ?? true;
  const currentTrack = queue[queueIndex] ?? playerCurrentTrack;
  const upcoming = queue
    .map((track, idx) => ({ track, idx }))
    .filter(({ idx }) => idx > queueIndex);

  const handleListScroll = (e: React.UIEvent<HTMLDivElement>) => {
    if (!autoDiscover || inFlightRef.current || queue.length === 0) return;
    const el = e.currentTarget;
    const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    if (distanceFromBottom <= 140) {
      inFlightRef.current = true;
      setDiscovering(true);
      void loadMoreRadio().finally(() => {
        inFlightRef.current = false;
        setDiscovering(false);
      });
    }
  };

  const handleDragStart = (idx: number, e: React.DragEvent) => {
    setDragIndex(idx);
    e.dataTransfer.effectAllowed = 'move';
    e.dataTransfer.setData('text/plain', String(idx));
  };

  const handleDragOver = (idx: number, e: React.DragEvent) => {
    e.preventDefault();
    e.dataTransfer.dropEffect = 'move';
    const rect = e.currentTarget.getBoundingClientRect();
    const edge: 'before' | 'after' = e.clientY < rect.top + rect.height / 2 ? 'before' : 'after';
    setDropTarget((prev) => (prev && prev.idx === idx && prev.edge === edge ? prev : { idx, edge }));
  };

  const handleDrop = (targetIdx: number, e: React.DragEvent) => {
    e.preventDefault();
    const fromIdx = dragIndex ?? Number.parseInt(e.dataTransfer.getData('text/plain'), 10);
    const rect = e.currentTarget.getBoundingClientRect();
    const edge: 'before' | 'after' =
      dropTarget && dropTarget.idx === targetIdx
        ? dropTarget.edge
        : e.clientY < rect.top + rect.height / 2
          ? 'before'
          : 'after';

    setDragIndex(null);
    setDropTarget(null);

    if (!Number.isInteger(fromIdx) || fromIdx <= queueIndex || fromIdx >= queue.length) {
      return;
    }

    const rawTarget = edge === 'after' ? targetIdx + 1 : targetIdx;
    const adjusted = fromIdx < rawTarget ? rawTarget - 1 : rawTarget;
    const minUpcoming = queueIndex + 1;
    const maxUpcoming = queue.length - 1;
    const toIdx = Math.max(minUpcoming, Math.min(maxUpcoming, adjusted));

    if (fromIdx !== toIdx) {
      void reorderQueue(fromIdx, toIdx);
    }
  };

  const handleDragEnd = () => {
    setDragIndex(null);
    setDropTarget(null);
  };

  return (
    <aside
      aria-label="Up next queue"
      className="bragi-drawer-right w-[360px] shrink-0 bg-bg-deep border-l border-hairline flex flex-col"
    >
      <div className="h-12 px-4 border-b border-hairline flex items-center justify-between shrink-0">
        <div className="flex items-center gap-2">
          <Heading level={3}>Up next</Heading>
          {queue.length > 0 && <Mono tone="muted">{queue.length}</Mono>}
        </div>
        <IconButton label="Close queue" size="sm" onClick={() => setOpen(false)}>
          <X size={16} strokeWidth={1.75} />
        </IconButton>
      </div>

      {queue.length === 0 ? (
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
                artist={cleanArtistName(currentTrack.artist) || currentTrack.artist}
                durationSecs={currentTrack.duration_secs}
                thumbnailUrl={currentTrack.thumbnail_url}
                current
                paused={!isPlaying}
                onClick={() => void playTrack(currentTrack, queue, queueIndex)}
                onArtistClick={() => void openArtist(currentTrack.artist, currentTrack.artist_id)}
                onContextMenu={() => setContextMenuTarget({ track: currentTrack, queueIndex })}
              />
            </div>
          )}

          {/* Full-height infinite auto-discover Next up list */}
          <div
            onScroll={handleListScroll}
            className="flex-1 overflow-y-auto px-3 py-3 space-y-1"
          >
            <div className="px-2 pb-1 flex items-center justify-between gap-2">
              <Label>Next up</Label>
              {upcoming.length > 0 && (
                <Button variant="ghost" size="sm" onClick={() => void clearUpcomingQueue()}>
                  Clear
                </Button>
              )}
            </div>
            {upcoming.length === 0 ? (
              <div className="px-2 py-4">
                <Text size="sm" tone="secondary">
                  {discovering ? 'Finding similar songs...' : 'End of queue.'}
                </Text>
              </div>
            ) : (
              <>
                {upcoming.map(({ track, idx }) => (
                  <QueueItem
                    key={`${track.video_id}-${idx}`}
                    title={track.title}
                    artist={cleanArtistName(track.artist) || track.artist}
                    durationSecs={track.duration_secs}
                    thumbnailUrl={track.thumbnail_url}
                    draggable
                    dragging={dragIndex === idx}
                    dropIndicator={
                      dropTarget && dropTarget.idx === idx && dragIndex !== idx
                        ? dropTarget.edge
                        : null
                    }
                    onDragStart={(e) => handleDragStart(idx, e)}
                    onDragOver={(e) => handleDragOver(idx, e)}
                    onDrop={(e) => handleDrop(idx, e)}
                    onDragEnd={handleDragEnd}
                    onRemove={() => void removeFromQueue(idx)}
                    onMoveUp={
                      idx > queueIndex + 1 ? () => void reorderQueue(idx, idx - 1) : undefined
                    }
                    onMoveDown={
                      idx < queue.length - 1 ? () => void reorderQueue(idx, idx + 1) : undefined
                    }
                    onContextMenu={() => setContextMenuTarget({ track, queueIndex: idx })}
                    onClick={() => void playTrack(track, queue, idx)}
                    onArtistClick={() => void openArtist(track.artist, track.artist_id)}
                  />
                ))}
                {discovering && (
                  <div className="py-3 flex items-center justify-center gap-2">
                    <span className="h-3.5 w-3.5 rounded-full border-2 border-accent border-t-transparent animate-spin" />
                    <Text as="span" size="xs" tone="muted">
                      Loading similar songs...
                    </Text>
                  </div>
                )}
              </>
            )}
          </div>
        </>
      )}
    </aside>
  );
}
