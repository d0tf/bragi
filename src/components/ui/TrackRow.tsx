import React from 'react';
import { clsx } from 'clsx';
import { formatTime } from '@/lib/tauri';
import { NowPlayingBars } from './controls';
import { MediaCover } from './MediaCover';
import { Label, Mono, Text } from './typography';

export function TrackListHeader({
  showAlbum = true,
  showDuration = true,
}: {
  showAlbum?: boolean;
  showDuration?: boolean;
}) {
  const gridCols = showAlbum
    ? showDuration
      ? 'grid-cols-[28px_40px_minmax(0,1fr)_52px] @[540px]:grid-cols-[28px_40px_minmax(0,1.4fr)_minmax(0,1fr)_52px]'
      : 'grid-cols-[28px_40px_minmax(0,1fr)] @[540px]:grid-cols-[28px_40px_minmax(0,1.4fr)_minmax(0,1fr)]'
    : showDuration
      ? 'grid-cols-[28px_40px_minmax(0,1fr)_52px]'
      : 'grid-cols-[28px_40px_minmax(0,1fr)]';

  return (
    <div className={clsx('grid items-center gap-3 px-3 pb-2 border-b border-hairline', gridCols)}>
      <Label className="text-right">#</Label>
      <span aria-hidden="true" />
      <Label>Title</Label>
      {showAlbum && <Label className="hidden @[540px]:block">Album</Label>}
      {showDuration && <Label className="text-right">Time</Label>}
    </div>
  );
}
TrackListHeader.displayName = 'TrackListHeader';

export interface TrackRowProps {
  index?: number;
  title: string;
  artist: string;
  album?: string | null;
  durationSecs?: number;
  thumbnailUrl?: string | null;
  fallbackThumbnailUrl?: string | null;
  playing?: boolean;
  paused?: boolean;
  compact?: boolean;
  showAlbum?: boolean;
  showDuration?: boolean;
  onClick: () => void;
  onArtistClick?: () => void;
  onContextMenu?: (e: React.MouseEvent) => void;
  style?: React.CSSProperties;
}

export const TrackRow = React.memo(function TrackRow({
  index,
  title,
  artist,
  album,
  durationSecs = 0,
  thumbnailUrl,
  fallbackThumbnailUrl,
  playing = false,
  paused = false,
  compact = false,
  showAlbum = true,
  showDuration = true,
  onClick,
  onArtistClick,
  onContextMenu,
  style,
}: TrackRowProps) {
  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.target !== e.currentTarget) return;
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      onClick();
    }
  };

  const artistEl = onArtistClick ? (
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
  );

  if (compact) {
    const cls = clsx(
      'group bragi-pressable w-full h-14 px-2.5 rounded-md flex items-center gap-3 text-left cursor-pointer',
      'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
      playing ? 'bg-accent-soft' : 'hover:bg-bg-raised',
    );
    const body = (
      <>
        <div className="relative h-10 w-10 rounded-sm overflow-hidden bg-bg-raised shrink-0">
          <MediaCover
            src={thumbnailUrl}
            fallbackSrc={fallbackThumbnailUrl}
            alt={title}
            iconSize={16}
            className="h-full w-full"
            imgClassName="bragi-media-card-img"
          />
          {playing && (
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
            tone={playing ? 'accent' : 'primary'}
            truncate
          >
            {title}
          </Text>
          {artistEl}
        </div>
        {durationSecs > 0 && (
          <Mono tone="muted" align="right" className="shrink-0">
            {formatTime(durationSecs)}
          </Mono>
        )}
      </>
    );

    if (onArtistClick) {
      return (
        <div
          role="button"
          tabIndex={0}
          onClick={onClick}
          onKeyDown={handleKeyDown}
          onContextMenu={onContextMenu}
          style={style}
          className={cls}
        >
          {body}
        </div>
      );
    }

    return (
      <button
        type="button"
        onClick={onClick}
        onContextMenu={onContextMenu}
        style={style}
        className={cls}
      >
        {body}
      </button>
    );
  }

  const rowCls = clsx(
    'group bragi-pressable w-full h-14 px-3 rounded-md grid items-center gap-3 text-left cursor-pointer',
    'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
    showAlbum
      ? showDuration
        ? 'grid-cols-[28px_40px_minmax(0,1fr)_52px] @[540px]:grid-cols-[28px_40px_minmax(0,1.4fr)_minmax(0,1fr)_52px]'
        : 'grid-cols-[28px_40px_minmax(0,1fr)] @[540px]:grid-cols-[28px_40px_minmax(0,1.4fr)_minmax(0,1fr)]'
      : showDuration
        ? 'grid-cols-[28px_40px_minmax(0,1fr)_52px]'
        : 'grid-cols-[28px_40px_minmax(0,1fr)]',
    playing ? 'bg-accent-soft' : 'hover:bg-bg-raised',
  );
  const rowBody = (
    <>
      <div className="flex items-center justify-end">
        {playing ? (
          <NowPlayingBars paused={paused} />
        ) : (
          <Mono tone="muted" align="right">
            {typeof index === 'number' ? index + 1 : ''}
          </Mono>
        )}
      </div>
      <MediaCover
        src={thumbnailUrl}
        fallbackSrc={fallbackThumbnailUrl}
        alt={title}
        iconSize={15}
        className="h-10 w-10 rounded-sm shrink-0"
      />
      <div className="min-w-0">
        <Text
          as="div"
          size="md"
          weight="medium"
          tone={playing ? 'accent' : 'primary'}
          truncate
        >
          {title}
        </Text>
        {artistEl}
      </div>
      {showAlbum && (
        <Text as="div" size="sm" tone="secondary" truncate className="hidden @[540px]:block">
          {album || ''}
        </Text>
      )}
      {showDuration && (
        <Mono tone="muted" align="right">
          {durationSecs > 0 ? formatTime(durationSecs) : ''}
        </Mono>
      )}
    </>
  );

  if (onArtistClick) {
    return (
      <div
        role="button"
        tabIndex={0}
        onClick={onClick}
        onKeyDown={handleKeyDown}
        onContextMenu={onContextMenu}
        style={style}
        className={rowCls}
      >
        {rowBody}
      </div>
    );
  }

  return (
    <button
      type="button"
      onClick={onClick}
      onContextMenu={onContextMenu}
      style={style}
      className={rowCls}
    >
      {rowBody}
    </button>
  );
});
TrackRow.displayName = 'TrackRow';
