import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { X, ListMusic, LocateFixed } from 'lucide-react';
import {
  Button,
  Heading,
  IconButton,
  Mono,
  QueueItem,
  Text,
} from '@/components/ui';
import { prefersReducedMotion } from '@/lib/motion';
import { computeQueueDropIndex, type QueueDropEdge } from '@/lib/queue';
import { cleanArtistName, trackThumbnailFallbackUrl } from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';

const ROW_HEIGHT = 56;
const OVERSCAN = 8;
const VIRTUALIZE_THRESHOLD = 80;

/**
 * 360px Up Next drawer on bg-deep with --ease-drawer entrance.
 * Renders the full queue in order so previously played tracks stay visible above the active track
 * as playback moves down, while automatically discovering similar radio tracks near the bottom.
 */
export function QueueDrawer() {
  const open = useAppStore((s) => s.queueOpen);
  const setOpen = useAppStore((s) => s.setQueueOpen);
  const queue = useAppStore((s) => s.player.queue);
  const queueIndex = useAppStore((s) => s.player.queue_index);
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
  const [dropTarget, setDropTarget] = useState<{ idx: number; edge: QueueDropEdge } | null>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(0);
  const inFlightRef = useRef(false);
  const listRef = useRef<HTMLDivElement>(null);
  const wasOpenRef = useRef(false);
  const queueIndexRef = useRef(queueIndex);
  queueIndexRef.current = queueIndex;

  // Position the currently playing track once when the drawer opens — never yank scroll back
  // while the user is browsing or auto-discovering tracks near the bottom.
  useLayoutEffect(() => {
    if (!open) {
      wasOpenRef.current = false;
      setScrollTop(0);
      setViewportHeight(0);
      return;
    }

    const el = listRef.current;
    if (!el) return;

    const measuredHeight = el.clientHeight;
    setViewportHeight((prev) => (prev === measuredHeight ? prev : measuredHeight));

    const justOpened = !wasOpenRef.current;
    wasOpenRef.current = true;

    if (!justOpened) {
      if (queue.length > VIRTUALIZE_THRESHOLD && measuredHeight > 0) {
        const measuredScrollTop = el.scrollTop;
        setScrollTop((prev) => (prev !== measuredScrollTop ? measuredScrollTop : prev));
      }
      return;
    }

    if (queue.length === 0) return;

    if (queue.length > VIRTUALIZE_THRESHOLD && measuredHeight > 0) {
      const maxTop = Math.max(0, queue.length * ROW_HEIGHT - measuredHeight);
      const targetTop = Math.max(
        0,
        Math.min(maxTop, queueIndexRef.current * ROW_HEIGHT - measuredHeight / 2),
      );
      el.scrollTop = targetTop;
      setScrollTop(targetTop);
    } else {
      const activeEl = el.querySelector<HTMLElement>('[data-queue-current="true"]');
      activeEl?.scrollIntoView({
        block: 'center',
        behavior: 'auto',
      });
    }
  }, [open, queue.length]);

  useEffect(() => {
    if (!open || queue.length <= VIRTUALIZE_THRESHOLD) return;
    const el = listRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => {
      const nextHeight = el.clientHeight;
      setViewportHeight((prev) => (prev === nextHeight ? prev : nextHeight));
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [open, queue.length]);

  const jumpToNowPlaying = () => {
    const el = listRef.current;
    if (!el || queue.length === 0) return;
    const measuredHeight = el.clientHeight;
    if (queue.length > VIRTUALIZE_THRESHOLD && measuredHeight > 0) {
      if (measuredHeight !== viewportHeight) {
        setViewportHeight(measuredHeight);
      }
      const maxTop = Math.max(0, queue.length * ROW_HEIGHT - measuredHeight);
      const targetTop = Math.max(
        0,
        Math.min(maxTop, queueIndex * ROW_HEIGHT - measuredHeight / 2),
      );
      el.scrollTop = targetTop;
      setScrollTop(targetTop);
      return;
    }
    const activeEl = el.querySelector<HTMLElement>('[data-queue-current="true"]');
    activeEl?.scrollIntoView({
      block: 'center',
      behavior: prefersReducedMotion() ? 'auto' : 'smooth',
    });
  };

  if (!open) return null;

  const autoDiscover = config?.general.auto_discover_radio ?? true;
  const upcomingCount = Math.max(0, queue.length - 1 - queueIndex);

  const isWindowed = queue.length > VIRTUALIZE_THRESHOLD && viewportHeight > 0;
  const maxScrollTop = isWindowed ? Math.max(0, queue.length * ROW_HEIGHT - viewportHeight) : 0;
  const clampedScrollTop = isWindowed ? Math.min(scrollTop, maxScrollTop) : 0;
  const startIdx = isWindowed
    ? Math.max(0, Math.floor(clampedScrollTop / ROW_HEIGHT) - OVERSCAN)
    : 0;
  const endIdx = isWindowed
    ? Math.min(queue.length, Math.ceil((clampedScrollTop + viewportHeight) / ROW_HEIGHT) + OVERSCAN)
    : queue.length;
  const topSpacerHeight = isWindowed ? startIdx * ROW_HEIGHT : 0;
  const bottomSpacerHeight = isWindowed ? (queue.length - endIdx) * ROW_HEIGHT : 0;
  const visibleQueue = isWindowed ? queue.slice(startIdx, endIdx) : queue;

  const handleListScroll = (e: React.UIEvent<HTMLDivElement>) => {
    const el = e.currentTarget;
    if (queue.length > VIRTUALIZE_THRESHOLD) {
      const nextHeight = el.clientHeight;
      setViewportHeight((prev) => (prev === nextHeight ? prev : nextHeight));
      setScrollTop(el.scrollTop);
    }
    if (!autoDiscover || inFlightRef.current || queue.length === 0 || el.scrollHeight <= 0) return;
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
    const edge: QueueDropEdge = e.clientY < rect.top + rect.height / 2 ? 'before' : 'after';
    setDropTarget((prev) => (prev && prev.idx === idx && prev.edge === edge ? prev : { idx, edge }));
  };

  const handleDrop = (targetIdx: number, e: React.DragEvent) => {
    e.preventDefault();
    const fromIdx = dragIndex ?? Number.parseInt(e.dataTransfer.getData('text/plain'), 10);
    const rect = e.currentTarget.getBoundingClientRect();
    const edge: QueueDropEdge =
      dropTarget && dropTarget.idx === targetIdx
        ? dropTarget.edge
        : e.clientY < rect.top + rect.height / 2
          ? 'before'
          : 'after';

    setDragIndex(null);
    setDropTarget(null);

    const toIdx = computeQueueDropIndex({
      fromIdx,
      targetIdx,
      edge,
      queueLength: queue.length,
    });
    if (toIdx !== null) {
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
      className="relative z-[35] w-[360px] shrink-0 bg-bg-deep border-l border-hairline flex flex-col"
    >
      <div className="h-12 px-4 border-b border-hairline flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2 min-w-0">
          <Heading level={3}>Up next</Heading>
          {queue.length > 0 && <Mono tone="muted">{queue.length}</Mono>}
        </div>
        <div className="flex items-center gap-1 shrink-0">
          {queue.length > 0 && (
            <IconButton
              label="Jump to now playing"
              title="Jump to now playing"
              size="sm"
              onClick={jumpToNowPlaying}
            >
              <LocateFixed size={15} strokeWidth={1.75} />
            </IconButton>
          )}
          {upcomingCount > 0 && (
            <Button
              variant="ghost"
              size="sm"
              title="Clear upcoming songs"
              onClick={() => void clearUpcomingQueue()}
            >
              Clear
            </Button>
          )}
          <IconButton label="Close queue" size="sm" onClick={() => setOpen(false)}>
            <X size={16} strokeWidth={1.75} />
          </IconButton>
        </div>
      </div>

      {queue.length === 0 ? (
        <div className="flex-1 p-8 flex flex-col items-center justify-center gap-3 text-center">
          <ListMusic size={22} strokeWidth={1.75} className="text-ink-muted" />
          <Text size="sm" tone="secondary">
            Queue is empty. Play a track to start listening.
          </Text>
        </div>
      ) : (
        <div
          ref={listRef}
          onScroll={handleListScroll}
          className={
            isWindowed
              ? 'flex-1 overflow-y-auto px-3 py-3'
              : 'flex-1 overflow-y-auto px-3 py-3 space-y-1'
          }
        >
          {topSpacerHeight > 0 && (
            <div aria-hidden="true" data-queue-spacer="top" style={{ height: topSpacerHeight }} />
          )}
          {visibleQueue.map((track, offset) => {
            const idx = startIdx + offset;
            const isCurrent = idx === queueIndex;
            const isPlayed = idx < queueIndex;
            return (
              <QueueItem
                key={`${track.video_id}-${idx}`}
                title={track.title}
                artist={cleanArtistName(track.artist) || track.artist}
                durationSecs={track.duration_secs}
                thumbnailUrl={track.thumbnail_url}
                fallbackThumbnailUrl={trackThumbnailFallbackUrl(track.video_id)}
                current={isCurrent}
                played={isPlayed}
                paused={!isPlaying}
                draggable={queue.length > 1}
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
                onRemove={!isCurrent ? () => void removeFromQueue(idx) : undefined}
                onMoveUp={idx > 0 ? () => void reorderQueue(idx, idx - 1) : undefined}
                onMoveDown={
                  idx < queue.length - 1 ? () => void reorderQueue(idx, idx + 1) : undefined
                }
                onContextMenu={() => setContextMenuTarget({ track, queueIndex: idx })}
                onClick={() => void playTrack(track, queue, idx)}
                onArtistClick={() => void openArtist(track.artist, track.artist_id)}
              />
            );
          })}
          {bottomSpacerHeight > 0 && (
            <div
              aria-hidden="true"
              data-queue-spacer="bottom"
              style={{ height: bottomSpacerHeight }}
            />
          )}
          {discovering && (
            <div className="py-3 flex items-center justify-center gap-2">
              <span className="h-3.5 w-3.5 rounded-full border-2 border-accent border-t-transparent animate-spin" />
              <Text as="span" size="xs" tone="muted">
                Loading similar songs...
              </Text>
            </div>
          )}
        </div>
      )}
    </aside>
  );
}
