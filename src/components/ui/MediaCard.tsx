import type React from 'react';
import { clsx } from 'clsx';
import { NowPlayingBars, PlayButton } from './controls';
import { MediaCover } from './MediaCover';
import { Text } from './typography';

export interface MediaCardProps {
  title: string;
  subtitle?: string;
  thumbnailUrl?: string | null;
  fallbackThumbnailUrl?: string | null;
  playing?: boolean;
  paused?: boolean;
  rounded?: 'square' | 'circle';
  onClick: () => void;
  onSubtitleClick?: () => void;
  onContextMenu?: (e: React.MouseEvent) => void;
}

export function MediaCard({
  title,
  subtitle,
  thumbnailUrl,
  fallbackThumbnailUrl,
  playing = false,
  paused = false,
  rounded = 'square',
  onClick,
  onSubtitleClick,
  onContextMenu,
}: MediaCardProps) {
  const coverAndTitle = (
    <>
      <div
        className={clsx(
          'relative aspect-square w-full overflow-hidden bg-bg-raised bragi-surface mb-2.5',
          rounded === 'circle' ? 'rounded-full' : 'rounded-lg',
        )}
      >
        <MediaCover
          src={thumbnailUrl}
          fallbackSrc={fallbackThumbnailUrl}
          alt={title}
          iconSize={28}
          className="h-full w-full"
          imgClassName="bragi-media-card-img"
        />
        <span className="bragi-media-card-play absolute bottom-2.5 right-2.5">
          <PlayButton size="sm" playing={playing && !paused} decorative />
        </span>
      </div>
      <div className="flex items-center gap-1.5 min-w-0">
        {playing && <NowPlayingBars paused={paused} />}
        <Text
          as="div"
          size="md"
          weight="medium"
          tone={playing ? 'accent' : 'primary'}
          truncate
          className="flex-1 min-w-0"
        >
          {title}
        </Text>
      </div>
    </>
  );

  if (onSubtitleClick && subtitle) {
    return (
      <div className="group w-full text-left" onContextMenu={onContextMenu}>
        <button
          type="button"
          onClick={onClick}
          className="bragi-pressable block w-full text-left cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent rounded-lg"
        >
          {coverAndTitle}
        </button>
        <button
          type="button"
          onClick={onSubtitleClick}
          className="mt-0.5 block max-w-full text-left text-[13px] leading-[18px] text-ink-secondary hover:text-ink-primary hover:underline truncate cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent rounded-sm"
        >
          {subtitle}
        </button>
      </div>
    );
  }

  return (
    <button
      type="button"
      onClick={onClick}
      onContextMenu={onContextMenu}
      className={clsx(
        'group bragi-pressable w-full text-left cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent rounded-lg',
      )}
    >
      {coverAndTitle}
      {subtitle && (
        <Text as="div" size="sm" tone="secondary" truncate className="mt-0.5">
          {subtitle}
        </Text>
      )}
    </button>
  );
}
MediaCard.displayName = 'MediaCard';
