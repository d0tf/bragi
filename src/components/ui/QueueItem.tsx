import React from 'react';
import { clsx } from 'clsx';
import { GripVertical, X } from 'lucide-react';
import { formatTime } from '@/lib/tauri';
import { NowPlayingBars } from './controls';
import { MediaCover } from './MediaCover';
import { Mono, Text } from './typography';

export interface QueueItemProps {
  title: string;
  artist: string;
  durationSecs?: number;
  thumbnailUrl?: string | null;
  fallbackThumbnailUrl?: string | null;
  current?: boolean;
  played?: boolean;
  paused?: boolean;
  draggable?: boolean;
  dragging?: boolean;
  dropIndicator?: 'before' | 'after' | null;
  onDragStart?: (e: React.DragEvent) => void;
  onDragOver?: (e: React.DragEvent) => void;
  onDrop?: (e: React.DragEvent) => void;
  onDragEnd?: (e: React.DragEvent) => void;
  onRemove?: () => void;
  onMoveUp?: () => void;
  onMoveDown?: () => void;
  onContextMenu?: (e: React.MouseEvent) => void;
  onClick: () => void;
  onArtistClick?: () => void;
}

export const QueueItem = React.memo(function QueueItem({
  title,
  artist,
  durationSecs = 0,
  thumbnailUrl,
  fallbackThumbnailUrl,
  current = false,
  played = false,
  paused = false,
  draggable = false,
  dragging = false,
  dropIndicator = null,
  onDragStart,
  onDragOver,
  onDrop,
  onDragEnd,
  onRemove,
  onMoveUp,
  onMoveDown,
  onContextMenu,
  onClick,
  onArtistClick,
}: QueueItemProps) {
  const cls = clsx(
    'group relative bragi-pressable w-full h-14 flex items-center gap-2.5 p-2 rounded-md text-left cursor-pointer',
    'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
    current ? 'bg-accent-soft' : 'hover:bg-bg-raised',
    played && !current && 'opacity-60 hover:opacity-100 transition-opacity duration-150',
    draggable && 'select-none',
    dragging && 'opacity-45',
  );

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.altKey && e.key === 'ArrowUp' && onMoveUp) {
      e.preventDefault();
      onMoveUp();
      return;
    }
    if (e.altKey && e.key === 'ArrowDown' && onMoveDown) {
      e.preventDefault();
      onMoveDown();
      return;
    }
    if (e.target !== e.currentTarget) return;
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      onClick();
    }
  };

  const content = (
    <>
      {dropIndicator === 'before' && (
        <span
          aria-hidden="true"
          className="pointer-events-none absolute inset-x-2 top-0 h-0.5 rounded-full bg-accent"
        />
      )}
      {dropIndicator === 'after' && (
        <span
          aria-hidden="true"
          className="pointer-events-none absolute inset-x-2 bottom-0 h-0.5 rounded-full bg-accent"
        />
      )}
      {draggable && (
        <span
          aria-hidden="true"
          className="shrink-0 -ml-1 text-ink-muted opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 cursor-grab transition-opacity duration-150"
        >
          <GripVertical size={14} strokeWidth={1.75} />
        </span>
      )}
      <div className="pointer-events-none relative h-10 w-10 rounded-sm overflow-hidden bg-bg-raised shrink-0">
        <MediaCover
          src={thumbnailUrl}
          fallbackSrc={fallbackThumbnailUrl}
          alt={title}
          iconSize={15}
          className="h-full w-full"
        />
        {current && (
          <span className="absolute inset-0 bg-bg-deep/70 flex items-center justify-center">
            <NowPlayingBars paused={paused} />
          </span>
        )}
      </div>
      <div className="min-w-0 flex-1">
        <Text
          as="div"
          size="md"
          weight="medium"
          tone={current ? 'accent' : 'primary'}
          truncate
        >
          {title}
        </Text>
        {onArtistClick ? (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onArtistClick();
            }}
            className="block max-w-full text-left text-[13px] leading-[18px] text-ink-secondary hover:text-ink-primary hover:underline truncate cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent rounded-sm"
          >
            {artist}
          </button>
        ) : (
          <Text as="div" size="sm" tone="secondary" truncate>
            {artist}
          </Text>
        )}
      </div>
      {durationSecs > 0 && (
        <Mono tone="muted" align="right" className="shrink-0">
          {formatTime(durationSecs)}
        </Mono>
      )}
      {onRemove && (
        <button
          type="button"
          aria-label="Remove from queue"
          title="Remove from queue"
          onClick={(e) => {
            e.stopPropagation();
            onRemove();
          }}
          className="h-6 w-6 rounded-sm inline-flex items-center justify-center shrink-0 text-ink-muted hover:text-ink-primary hover:bg-bg-hover opacity-0 group-hover:opacity-100 focus-visible:opacity-100 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent transition-opacity duration-150 cursor-pointer"
        >
          <X size={14} strokeWidth={1.75} />
        </button>
      )}
    </>
  );

  const dragProps = draggable
    ? {
        draggable: true,
        onDragStart,
        onDragEnter: (e: React.DragEvent) => e.preventDefault(),
        onDragOver,
        onDrop,
        onDragEnd,
      }
    : {};

  if (onArtistClick || onRemove) {
    return (
      <div
        role="button"
        tabIndex={0}
        data-queue-current={current ? 'true' : undefined}
        onClick={onClick}
        onKeyDown={handleKeyDown}
        onContextMenu={onContextMenu}
        className={cls}
        {...dragProps}
      >
        {content}
      </div>
    );
  }

  return (
    <button
      type="button"
      data-queue-current={current ? 'true' : undefined}
      onClick={onClick}
      onKeyDown={handleKeyDown}
      onContextMenu={onContextMenu}
      className={cls}
      {...dragProps}
    >
      {content}
    </button>
  );
});
QueueItem.displayName = 'QueueItem';
