import { useEffect, useMemo, useRef, useState } from 'react';
import {
  SkipBack,
  SkipForward,
  Shuffle,
  Repeat,
  Repeat1,
  Volume2,
  Volume1,
  VolumeX,
  MicVocal,
  ListMusic,
  Heart,
  Share2,
  Music,
} from 'lucide-react';
import {
  Badge,
  IconButton,
  MediaCover,
  Mono,
  PlayButton,
  Text,
} from '@/components/ui';
import { buildCleanTrackShareUrl } from '@/lib/share';
import {
  isEditableEventTarget,
  matchesShortcut,
  resolvePlaybackShortcuts,
} from '@/lib/shortcuts';
import { cleanArtistName, formatTime, trackThumbnailFallbackUrl } from '@/lib/tauri';
import { useSeekScrubber } from '@/lib/useSeekScrubber';
import { useAppStore } from '@/stores/appStore';
import type { QualityPreference } from '@/types/bragi';

const QUALITY_OPTIONS: { id: QualityPreference; label: string; desc: string }[] = [
  { id: 'auto', label: 'Auto (best)', desc: 'Highest adaptive bitrate available' },
  { id: 'best', label: 'Best', desc: 'Up to 256 kbps AAC / 160 kbps Opus' },
  { id: 'high', label: 'High', desc: 'Balanced 128–160 kbps' },
  { id: 'medium', label: 'Medium', desc: 'Standard 128 kbps' },
  { id: 'low', label: 'Data saver', desc: 'Low bandwidth 48–70 kbps' },
];

function computeSeekMetrics(
  positionSecs: number,
  durationSecs: number,
  trackDurationSecs: number,
  seekPreviewSecs: number | null,
) {
  const rawDuration = Math.max(durationSecs, trackDurationSecs);
  const hasDuration = rawDuration > 0.5;
  const duration = hasDuration ? rawDuration : 0;
  const rawPos = seekPreviewSecs ?? positionSecs;
  const currentPos = hasDuration ? Math.min(duration, Math.max(0, rawPos)) : Math.max(0, rawPos);
  const progressPct = hasDuration
    ? Math.min(100, Math.max(0, (currentPos / duration) * 100))
    : 0;
  return { hasDuration, duration, currentPos, progressPct };
}

/** Isolated 12 Hz top-edge seekbar so PlayerBar never re-renders on player:tick. */
function PlayerSeekBar() {
  const track = useAppStore((s) => s.player.current_track);
  const positionSecs = useAppStore((s) => s.player.position_secs);
  const durationSecs = useAppStore((s) => s.player.duration_secs);
  const sponsorSegments = useAppStore((s) => s.player.sponsor_segments);
  const seekPreviewSecs = useAppStore((s) => s.seekPreviewSecs);
  const seekTo = useAppStore((s) => s.seekTo);
  const setSeekPreviewSecs = useAppStore((s) => s.setSeekPreviewSecs);

  const [hoverSeek, setHoverSeek] = useState<{ pct: number; secs: number } | null>(null);
  const { rangeProps: seekRangeProps } = useSeekScrubber({ seekTo, setSeekPreviewSecs });

  const { hasDuration, duration, currentPos, progressPct } = computeSeekMetrics(
    positionSecs,
    durationSecs,
    track?.duration_secs ?? 0,
    seekPreviewSecs,
  );

  return (
    <div
      data-no-stage-toggle="true"
      className="group absolute inset-x-0 -top-[5px] h-3.5 flex items-center cursor-pointer z-30"
      onMouseMove={(e) => {
        if (!track || !hasDuration) return;
        const rect = e.currentTarget.getBoundingClientRect();
        const pct = Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width));
        setHoverSeek({ pct: pct * 100, secs: pct * duration });
      }}
      onMouseLeave={() => setHoverSeek(null)}
    >
      {hoverSeek && track && hasDuration && (
        <div
          style={{ left: `clamp(28px, ${hoverSeek.pct}%, calc(100% - 28px))` }}
          className="pointer-events-none absolute -top-7 -translate-x-1/2 rounded-sm bg-bg-card bragi-floating px-2 py-0.5 z-40"
        >
          <Mono tone="primary">{formatTime(hoverSeek.secs)}</Mono>
        </div>
      )}

      <div className="w-full h-[3px] group-hover:h-[5px] bg-bg-raised transition-[height] duration-150 ease-[var(--ease-out)] relative overflow-hidden">
        {hasDuration &&
          sponsorSegments.map((seg) => {
            const leftPct = Math.min(100, Math.max(0, (seg.start / duration) * 100));
            const widthPct = Math.min(
              100 - leftPct,
              Math.max(0.5, ((seg.end - seg.start) / duration) * 100),
            );
            return (
              <div
                key={seg.uuid}
                title={`SponsorBlock: ${seg.category} (${formatTime(seg.start)}–${formatTime(seg.end)})`}
                style={{ left: `${leftPct}%`, width: `${widthPct}%` }}
                className="absolute top-0 bottom-0 bg-moss opacity-80"
              />
            );
          })}

        <div
          style={{ width: `${progressPct}%` }}
          className="h-full bg-accent relative z-10"
        />
      </div>

      {track && hasDuration && (
        <div
          style={{ left: `${progressPct}%` }}
          className={`pointer-events-none absolute top-1/2 -translate-x-1/2 -translate-y-1/2 h-3 w-3 rounded-full bg-ink-primary ring-2 ring-accent transition-[opacity,transform] duration-150 ease-[var(--ease-out)] z-20 ${
            seekPreviewSecs !== null
              ? 'opacity-100 scale-100'
              : 'opacity-0 scale-75 group-hover:opacity-100 group-hover:scale-100'
          }`}
        />
      )}

      <input
        type="range"
        aria-label="Seek position"
        min={0}
        max={hasDuration ? duration : 1}
        step={0.1}
        value={hasDuration ? currentPos : 0}
        disabled={!track || !hasDuration}
        {...seekRangeProps}
        className="bragi-range absolute inset-0 w-full opacity-0 cursor-pointer z-30"
      />
    </div>
  );
}

/** Isolated 12 Hz mono elapsed/duration readout. */
function PlayerTimeReadout() {
  const hasTrack = useAppStore((s) => Boolean(s.player.current_track));
  const trackDurationSecs = useAppStore((s) => s.player.current_track?.duration_secs ?? 0);
  const positionSecs = useAppStore((s) => s.player.position_secs);
  const durationSecs = useAppStore((s) => s.player.duration_secs);
  const seekPreviewSecs = useAppStore((s) => s.seekPreviewSecs);

  const { hasDuration, duration, currentPos } = computeSeekMetrics(
    positionSecs,
    durationSecs,
    trackDurationSecs,
    seekPreviewSecs,
  );

  return (
    <Mono tone="muted" className="pr-1 shrink-0">
      {hasTrack
        ? `${formatTime(currentPos)} / ${hasDuration ? formatTime(duration) : '--:--'}`
        : '0:00 / 0:00'}
    </Mono>
  );
}

/**
 * 80px PlayerBar with full-width top-edge seekbar (DESIGN.md §7).
 * Instant keyboard rules preserved: Space play/pause & ArrowUp/ArrowDown volume act with zero animation.
 */
export function PlayerBar() {
  const track = useAppStore((s) => s.player.current_track);
  const isPlaying = useAppStore((s) => s.player.is_playing);
  const isBuffering = useAppStore((s) => s.player.is_buffering);
  const volumePercent = useAppStore((s) => s.player.volume_percent);
  const isMuted = useAppStore((s) => s.player.is_muted);
  const shuffle = useAppStore((s) => s.player.shuffle);
  const repeatMode = useAppStore((s) => s.player.repeat_mode);
  const activeStream = useAppStore((s) => s.player.active_stream);
  const config = useAppStore((s) => s.config);
  const lyricsOpen = useAppStore((s) => s.lyricsOpen);
  const stageMode = useAppStore((s) => s.stageMode);
  const queueOpen = useAppStore((s) => s.queueOpen);
  const libraryData = useAppStore((s) => s.libraryData);
  const setLyricsOpen = useAppStore((s) => s.setLyricsOpen);
  const openStage = useAppStore((s) => s.openStage);
  const openArtist = useAppStore((s) => s.openArtist);
  const setQueueOpen = useAppStore((s) => s.setQueueOpen);
  const toggleLikeTrack = useAppStore((s) => s.toggleLikeTrack);
  const copyShareLink = useAppStore((s) => s.copyShareLink);
  const togglePlayPause = useAppStore((s) => s.togglePlayPause);
  const playNext = useAppStore((s) => s.playNext);
  const playPrev = useAppStore((s) => s.playPrev);
  const setVolume = useAppStore((s) => s.setVolume);
  const stepVolume = useAppStore((s) => s.stepVolume);
  const switchQuality = useAppStore((s) => s.switchQuality);
  const toggleShuffle = useAppStore((s) => s.toggleShuffle);
  const cycleRepeat = useAppStore((s) => s.cycleRepeat);

  const [qualityMenuOpen, setQualityMenuOpen] = useState(false);
  const qualityMenuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!qualityMenuOpen) return;
    const handler = (e: MouseEvent) => {
      if (qualityMenuRef.current && !qualityMenuRef.current.contains(e.target as Node)) {
        setQualityMenuOpen(false);
      }
    };
    window.addEventListener('mousedown', handler);
    return () => window.removeEventListener('mousedown', handler);
  }, [qualityMenuOpen]);

  // Customizable in-app playback shortcuts + ArrowUp/ArrowDown volume (instant, zero animation — DESIGN.md §6)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      if (isEditableEventTarget(e.target) || isEditableEventTarget(document.activeElement)) return;

      const isUnmodifiedSpace =
        (e.key === ' ' || e.code === 'Space') &&
        !e.ctrlKey &&
        !e.metaKey &&
        !e.altKey &&
        !e.shiftKey;
      if (
        isUnmodifiedSpace &&
        e.target instanceof Element &&
        e.target.closest(
          '[role="switch"], [role="checkbox"], [role="radio"], [role="option"], [role="menuitem"]',
        )
      ) {
        return;
      }

      const state = useAppStore.getState();
      if (state.authModalOpen) return;

      const shortcuts = resolvePlaybackShortcuts(state.config?.shortcuts);
      const { player: p } = state;

      if (matchesShortcut(e, shortcuts.play_pause)) {
        if (p.current_track) {
          e.preventDefault();
          void state.togglePlayPause();
        }
        return;
      }
      if (matchesShortcut(e, shortcuts.next_track)) {
        if (p.queue.length > 0) {
          e.preventDefault();
          void state.playNext();
        }
        return;
      }
      if (matchesShortcut(e, shortcuts.prev_track)) {
        if (p.current_track) {
          e.preventDefault();
          void state.playPrev();
        }
        return;
      }
      if (matchesShortcut(e, shortcuts.seek_forward)) {
        const trackDuration = Math.max(p.duration_secs, p.current_track?.duration_secs ?? 0);
        if (p.current_track && trackDuration > 0) {
          e.preventDefault();
          void state.seekTo(Math.min(trackDuration, p.position_secs + 5));
        }
        return;
      }
      if (matchesShortcut(e, shortcuts.seek_backward)) {
        if (p.current_track) {
          e.preventDefault();
          void state.seekTo(Math.max(0, p.position_secs - 5));
        }
        return;
      }
      if (matchesShortcut(e, shortcuts.toggle_mute)) {
        e.preventDefault();
        void state.setVolume(p.volume_percent, !p.is_muted);
        return;
      }
      if (matchesShortcut(e, shortcuts.toggle_lyrics)) {
        if (p.current_track) {
          e.preventDefault();
          state.setLyricsOpen(!state.lyricsOpen);
        }
        return;
      }
      if (matchesShortcut(e, shortcuts.toggle_queue)) {
        e.preventDefault();
        state.setQueueOpen(!state.queueOpen);
        return;
      }
      if (matchesShortcut(e, shortcuts.toggle_shuffle)) {
        e.preventDefault();
        void state.toggleShuffle();
        return;
      }
      if (matchesShortcut(e, shortcuts.cycle_repeat)) {
        e.preventDefault();
        void state.cycleRepeat();
        return;
      }

      if (!state.config?.precise_volume.enabled || !state.config?.precise_volume.arrows_shortcut) {
        return;
      }
      if (e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
      if (e.code === 'ArrowUp') {
        e.preventDefault();
        void state.stepVolume(true);
      } else if (e.code === 'ArrowDown') {
        e.preventDefault();
        void state.stepVolume(false);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  const handleWheelVolume = (e: React.WheelEvent) => {
    if (!config?.precise_volume.enabled) return;
    if (e.deltaY === 0 || e.ctrlKey || e.metaKey) return;
    e.preventDefault();
    void stepVolume(e.deltaY < 0);
  };

  const isLiked = useMemo(() => {
    if (!track || !libraryData) return false;
    return libraryData.liked_tracks.some((t) => t.video_id === track.video_id);
  }, [track, libraryData]);

  const VolumeIcon =
    isMuted || volumePercent <= 0
      ? VolumeX
      : volumePercent < 45
        ? Volume1
        : Volume2;

  const handleBarClick = (e: React.MouseEvent<HTMLElement>) => {
    if (!track) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest('button, input, a, [data-no-stage-toggle]')) return;
    if (lyricsOpen) {
      setLyricsOpen(false);
    } else {
      openStage('cover');
    }
  };

  return (
    <footer
      onWheel={handleWheelVolume}
      onClick={handleBarClick}
      className={`h-20 shrink-0 bg-bg-deep border-t border-hairline relative z-40 px-4 grid grid-cols-[minmax(180px,1fr)_auto_minmax(max-content,1fr)] items-center gap-4 ${
        track ? 'cursor-pointer' : ''
      }`}
    >
      {/* Full-width top-edge seekbar (isolated from PlayerBar re-renders) */}
      <PlayerSeekBar />

      {/* Left: Artwork + title (clicks anywhere on bar open Cover Stage) + clickable Artist link + Like button */}
      <div className="min-w-0 flex items-center gap-2">
        {track ? (
          <>
            <div className="min-w-0 flex items-center gap-3 text-left">
              <MediaCover
                src={track.thumbnail_url}
                fallbackSrc={trackThumbnailFallbackUrl(track.video_id)}
                alt={track.title}
                iconSize={18}
                loading="eager"
                className="h-12 w-12 rounded-sm bragi-surface shrink-0"
              />
              <div className="min-w-0">
                <Text as="div" size="md" weight="medium" tone="primary" truncate>
                  {track.title}
                </Text>
                <button
                  type="button"
                  onClick={() => void openArtist(track.artist, track.artist_id)}
                  className="block max-w-full text-left text-[13px] leading-[18px] text-ink-secondary hover:text-ink-primary hover:underline truncate cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent rounded-sm"
                >
                  {cleanArtistName(track.artist) || track.artist}
                </button>
              </div>
            </div>
            <IconButton
              label={isLiked ? 'Remove from liked songs' : 'Add to liked songs'}
              size="sm"
              pressed={isLiked}
              onClick={() => void toggleLikeTrack(track)}
            >
              <Heart
                size={16}
                fill={isLiked ? 'currentColor' : 'none'}
                strokeWidth={isLiked ? 0 : 1.75}
              />
            </IconButton>
            <IconButton
              label="Copy link"
              size="sm"
              onClick={() => {
                const url = buildCleanTrackShareUrl(track.video_id);
                if (url) void copyShareLink(url);
              }}
            >
              <Share2 size={15} strokeWidth={1.75} />
            </IconButton>
          </>
        ) : (
          <div className="flex items-center gap-3 min-w-0">
            <div className="h-12 w-12 rounded-sm bg-bg-card bragi-surface flex items-center justify-center text-ink-muted shrink-0">
              <Music size={18} strokeWidth={1.75} />
            </div>
            <div className="min-w-0">
              <Text as="div" size="md" tone="secondary" weight="medium" truncate>
                Nothing playing
              </Text>
              <Text as="div" size="sm" tone="muted" truncate>
                Pick a song to start listening
              </Text>
            </div>
          </div>
        )}
      </div>

      {/* Center: Transport controls only */}
      <div className="flex items-center justify-center gap-2 shrink-0">
        <IconButton
          label="Shuffle"
          pressed={shuffle}
          onClick={() => void toggleShuffle()}
        >
          <Shuffle size={18} strokeWidth={1.75} />
        </IconButton>
        <IconButton
          label="Previous"
          disabled={!track}
          onClick={() => void playPrev()}
        >
          <SkipBack size={20} strokeWidth={1.75} />
        </IconButton>
        <PlayButton
          size="md"
          playing={isPlaying}
          loading={isBuffering}
          disabled={!track}
          onClick={() => void togglePlayPause()}
        />
        <IconButton label="Next" disabled={!track} onClick={() => void playNext()}>
          <SkipForward size={20} strokeWidth={1.75} />
        </IconButton>
        <IconButton
          label={`Repeat: ${repeatMode}`}
          pressed={repeatMode !== 'off'}
          onClick={() => void cycleRepeat()}
        >
          {repeatMode === 'one' ? (
            <Repeat1 size={18} strokeWidth={1.75} />
          ) : (
            <Repeat size={18} strokeWidth={1.75} />
          )}
        </IconButton>
      </div>

      {/* Right: Mono time · quality badge · EQ · Lyrics · Queue · Volume (96px slider + %) */}
      <div className="flex items-center justify-end gap-2 shrink-0">
        <PlayerTimeReadout />

        <div className="relative shrink-0 flex items-center" ref={qualityMenuRef}>
          <button
            type="button"
            aria-label="Audio stream quality"
            aria-expanded={qualityMenuOpen}
            onClick={() => setQualityMenuOpen((v) => !v)}
            className="bragi-pressable inline-flex items-center justify-center cursor-pointer rounded-sm focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
          >
            <Badge variant={activeStream ? 'accent' : 'neutral'} mono>
              {activeStream
                ? `${activeStream.codec} ${activeStream.bitrate_kbps}k`
                : (config?.quality_changer.preference ?? 'auto').toUpperCase()}
            </Badge>
          </button>

          {qualityMenuOpen && (
            <div
              data-no-stage-toggle="true"
              className="bragi-popover-enter bragi-floating absolute bottom-10 right-0 w-64 rounded-lg bg-bg-card p-1 space-y-0.5 z-40"
            >
              <div className="px-2.5 py-1.5 flex items-center justify-between">
                <Text as="span" size="xs" tone="muted" weight="medium">
                  Audio quality
                </Text>
                {activeStream && (
                  <Badge variant="accent" mono>
                    {activeStream.quality_label}
                  </Badge>
                )}
              </div>
              {QUALITY_OPTIONS.map((opt) => {
                const selected = config?.quality_changer.preference === opt.id;
                return (
                  <button
                    key={opt.id}
                    type="button"
                    onClick={() => {
                      setQualityMenuOpen(false);
                      void switchQuality(opt.id);
                    }}
                    className={`bragi-pressable w-full text-left px-2.5 py-2 rounded-md cursor-pointer ${
                      selected
                        ? 'bg-bg-raised text-ink-primary'
                        : 'hover:bg-bg-raised text-ink-secondary'
                    }`}
                  >
                    <div className="flex items-center justify-between">
                      <Text as="span" size="sm" weight="medium" tone="primary">
                        {opt.label}
                      </Text>
                      {selected && <Mono tone="primary">Active</Mono>}
                    </div>
                    <Text as="div" size="xs" tone="secondary">
                      {opt.desc}
                    </Text>
                  </button>
                );
              })}
            </div>
          )}
        </div>

        <IconButton
          label="Lyrics"
          pressed={lyricsOpen && stageMode === 'lyrics'}
          disabled={!track}
          onClick={() => {
            if (lyricsOpen && stageMode === 'lyrics') {
              setLyricsOpen(false);
            } else {
              openStage('lyrics');
            }
          }}
        >
          <MicVocal size={18} strokeWidth={1.75} />
        </IconButton>

        <IconButton
          label="Up next queue"
          pressed={queueOpen}
          onClick={() => setQueueOpen(!queueOpen)}
        >
          <ListMusic size={18} strokeWidth={1.75} />
        </IconButton>

        <div className="flex items-center gap-1.5 pl-1 shrink-0">
          <IconButton
            label={isMuted ? 'Unmute' : 'Mute'}
            onClick={() => void setVolume(volumePercent, !isMuted)}
          >
            <VolumeIcon size={18} strokeWidth={1.75} />
          </IconButton>
          <div
            className="group w-24 relative h-4 flex items-center"
            title={`Volume: ${Math.round(volumePercent)}%`}
          >
            <div className="w-full h-1.5 rounded-full bg-bg-raised overflow-hidden">
              <div
                style={{ width: `${isMuted ? 0 : volumePercent}%` }}
                className="h-full bg-ink-primary group-hover:bg-accent rounded-full transition-colors duration-150"
              />
            </div>
            <input
              type="range"
              aria-label="Volume"
              min={0}
              max={100}
              step={config?.precise_volume.step_percent ?? 1}
              value={isMuted ? 0 : volumePercent}
              onChange={(e) => void setVolume(Number(e.target.value), false)}
              className="bragi-range absolute inset-0 w-full opacity-0 cursor-pointer"
            />
          </div>
          <Mono tone="muted" align="right" className="w-9 shrink-0">
            {isMuted ? '0%' : `${Math.round(volumePercent)}%`}
          </Mono>
        </div>
      </div>
    </footer>
  );
}
