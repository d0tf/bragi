import { useEffect, useRef, useState } from 'react';
import {
  Play,
  Pause,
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
  SlidersHorizontal,
  Gauge,
  Music,
} from 'lucide-react';
import { IconButton, MediaCover, Text, Badge } from '@/components/ui';
import { formatTime } from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';
import type { QualityPreference } from '@/types/bragi';

const QUALITY_OPTIONS: { id: QualityPreference; label: string; desc: string }[] = [
  { id: 'auto', label: 'Auto (Best)', desc: 'Highest adaptive bitrate available' },
  { id: 'best', label: 'Best', desc: 'Up to 256 kbps AAC / 160 kbps Opus' },
  { id: 'high', label: 'High', desc: 'Balanced ~128–160 kbps' },
  { id: 'medium', label: 'Medium', desc: '~128 kbps standard quality' },
  { id: 'low', label: 'Data Saver', desc: '~48–70 kbps low bandwidth' },
];

const SPONSOR_COLORS: Record<string, string> = {
  music_offtopic: 'bg-amber-400',
  sponsor: 'bg-moss',
  intro: 'bg-sky-400',
  outro: 'bg-sky-400',
  interaction: 'bg-ember',
  selfpromo: 'bg-amber-300',
};

/**
 * Clean 3-column desktop PlayerBar with Spotify/Apple Music-style centered seekbar between timestamps.
 */
export function PlayerBar() {
  const player = useAppStore((s) => s.player);
  const config = useAppStore((s) => s.config);
  const lyricsOpen = useAppStore((s) => s.lyricsOpen);
  const queueOpen = useAppStore((s) => s.queueOpen);
  const setLyricsOpen = useAppStore((s) => s.setLyricsOpen);
  const setQueueOpen = useAppStore((s) => s.setQueueOpen);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const togglePlayPause = useAppStore((s) => s.togglePlayPause);
  const playNext = useAppStore((s) => s.playNext);
  const playPrev = useAppStore((s) => s.playPrev);
  const seekTo = useAppStore((s) => s.seekTo);
  const setVolume = useAppStore((s) => s.setVolume);
  const stepVolume = useAppStore((s) => s.stepVolume);
  const switchQuality = useAppStore((s) => s.switchQuality);
  const toggleShuffle = useAppStore((s) => s.toggleShuffle);
  const cycleRepeat = useAppStore((s) => s.cycleRepeat);

  const [qualityMenuOpen, setQualityMenuOpen] = useState(false);
  const [draggingSeek, setDraggingSeek] = useState<number | null>(null);
  const [hoverSeek, setHoverSeek] = useState<{ pct: number; secs: number } | null>(null);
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

  // Local ArrowUp / ArrowDown / Space shortcuts (instant, zero animation)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return;
      if (e.code === 'Space' && player.current_track) {
        e.preventDefault();
        void togglePlayPause();
        return;
      }
      if (!config?.precise_volume.enabled || !config?.precise_volume.arrows_shortcut) return;
      if (e.code === 'ArrowUp') {
        e.preventDefault();
        void stepVolume(true);
      } else if (e.code === 'ArrowDown') {
        e.preventDefault();
        void stepVolume(false);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    config?.precise_volume.enabled,
    config?.precise_volume.arrows_shortcut,
    stepVolume,
    togglePlayPause,
    player.current_track,
  ]);

  const handleWheelVolume = (e: React.WheelEvent) => {
    if (!config?.precise_volume.enabled) return;
    e.preventDefault();
    void stepVolume(e.deltaY < 0);
  };

  const track = player.current_track;
  const rawDuration = Math.max(player.duration_secs, track?.duration_secs ?? 0);
  const hasDuration = rawDuration > 0.5;
  const duration = hasDuration ? rawDuration : 0;
  const rawPos = draggingSeek ?? player.position_secs;
  const currentPos = hasDuration ? Math.min(duration, Math.max(0, rawPos)) : Math.max(0, rawPos);
  const progressPct = hasDuration
    ? Math.min(100, Math.max(0, (currentPos / duration) * 100))
    : 0;

  const VolumeIcon =
    player.is_muted || player.volume_percent <= 0
      ? VolumeX
      : player.volume_percent < 45
        ? Volume1
        : Volume2;

  const eqActive = Boolean(config?.equalizer.enabled && !config?.equalizer.bypass);

  return (
    <footer
      onWheel={handleWheelVolume}
      className="h-[84px] shrink-0 bg-bg-deep border-t border-border-hairline relative z-20 px-3.5 grid grid-cols-[minmax(140px,1fr)_minmax(240px,480px)_minmax(max-content,1fr)] items-center gap-3"
    >
      {/* Left: Track Artwork & Info */}
      <div className="min-w-0 flex items-center gap-3">
        {track ? (
          <>
            <MediaCover
              src={track.thumbnail_url}
              alt={track.title}
              iconSize={18}
              loading="eager"
              className="h-11 w-11 rounded-lg border border-border-hairline shrink-0"
            />
            <div className="min-w-0 flex-1">
              <Text as="div" size="sm" weight="medium" tone="primary" truncate>
                {track.title}
              </Text>
              <Text as="div" size="xs" tone="secondary" truncate>
                {track.artist}
              </Text>
            </div>
          </>
        ) : (
          <div className="flex items-center gap-3">
            <div className="h-11 w-11 rounded-lg bg-bg-card border border-border-hairline flex items-center justify-center text-ink-muted shrink-0">
              <Music size={17} strokeWidth={1.75} />
            </div>
            <div className="min-w-0">
              <Text as="div" size="sm" tone="secondary" weight="medium" truncate>
                Nothing playing
              </Text>
              <Text as="div" size="xs" tone="muted" truncate>
                Pick a song from Home or Search
              </Text>
            </div>
          </div>
        )}
      </div>

      {/* Center: Transport Controls + Centered Seekbar Between Timestamps */}
      <div className="w-full min-w-0 flex flex-col items-center justify-center gap-1.5">
        <div className="flex items-center gap-2">
          <IconButton
            label="Shuffle"
            size="sm"
            active={player.shuffle}
            onClick={() => void toggleShuffle()}
          >
            <Shuffle size={14} strokeWidth={1.75} />
          </IconButton>
          <IconButton
            label="Previous"
            size="sm"
            disabled={!track}
            onClick={() => void playPrev()}
          >
            <SkipBack size={15} strokeWidth={1.75} />
          </IconButton>
          <IconButton
            label={player.is_playing ? 'Pause' : 'Play'}
            variant="accent"
            size="md"
            disabled={!track}
            onClick={() => void togglePlayPause()}
          >
            {player.is_buffering ? (
              <span className="h-3.5 w-3.5 rounded-full border-2 border-accent-ink border-t-transparent animate-spin" />
            ) : player.is_playing ? (
              <Pause size={16} strokeWidth={2} />
            ) : (
              <Play size={16} strokeWidth={2} className="translate-x-[1px]" />
            )}
          </IconButton>
          <IconButton
            label="Next"
            size="sm"
            disabled={!track}
            onClick={() => void playNext()}
          >
            <SkipForward size={15} strokeWidth={1.75} />
          </IconButton>
          <IconButton
            label={`Repeat: ${player.repeat_mode}`}
            size="sm"
            active={player.repeat_mode !== 'off'}
            onClick={() => void cycleRepeat()}
          >
            {player.repeat_mode === 'one' ? (
              <Repeat1 size={14} strokeWidth={1.75} />
            ) : (
              <Repeat size={14} strokeWidth={1.75} />
            )}
          </IconButton>
        </div>

        {/* Centered Seekbar Row */}
        <div className="w-full flex items-center gap-2.5">
          <Text as="span" size="xs" tone="muted" align="right" mono className="w-10 shrink-0">
            {track ? formatTime(currentPos) : '0:00'}
          </Text>

          <div
            className="group relative flex-1 h-4 flex items-center cursor-pointer"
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
                style={{ left: `clamp(22px, ${hoverSeek.pct}%, calc(100% - 22px))` }}
                className="pointer-events-none absolute -top-7 -translate-x-1/2 rounded-md bg-bg-card bragi-floating px-2 py-0.5 font-mono text-[10px] tabular-nums text-ink-primary z-30"
              >
                {formatTime(hoverSeek.secs)}
              </div>
            )}

            <div className="w-full h-1 group-hover:h-1.5 rounded-full bg-bg-raised transition-[height] duration-150 ease-[var(--ease-out)] relative overflow-hidden">
              {hasDuration &&
                player.sponsor_segments.map((seg) => {
                  const leftPct = Math.min(100, Math.max(0, (seg.start / duration) * 100));
                  const widthPct = Math.min(
                    100 - leftPct,
                    Math.max(0.6, ((seg.end - seg.start) / duration) * 100),
                  );
                  return (
                    <div
                      key={seg.uuid}
                      title={`SponsorBlock: ${seg.category} (${formatTime(seg.start)}–${formatTime(seg.end)})`}
                      style={{ left: `${leftPct}%`, width: `${widthPct}%` }}
                      className={`absolute top-0 bottom-0 opacity-80 ${SPONSOR_COLORS[seg.category] ?? 'bg-amber-400'}`}
                    />
                  );
                })}

              <div
                style={{ width: `${progressPct}%` }}
                className="h-full rounded-full bg-accent relative z-10"
              />
            </div>

            {track && hasDuration && (
              <div
                style={{ left: `${progressPct}%` }}
                className={`pointer-events-none absolute top-1/2 -translate-x-1/2 -translate-y-1/2 h-3 w-3 rounded-full bg-ink-primary ring-2 ring-accent shadow-sm transition-[opacity,transform] duration-150 ease-[var(--ease-out)] z-20 ${
                  draggingSeek !== null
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
              onChange={(e) => setDraggingSeek(Number(e.target.value))}
              onMouseUp={(e) => {
                const v = Number((e.target as HTMLInputElement).value);
                setDraggingSeek(null);
                void seekTo(v);
              }}
              onKeyUp={(e) => {
                const v = Number((e.target as HTMLInputElement).value);
                setDraggingSeek(null);
                void seekTo(v);
              }}
              className="bragi-range absolute inset-0 w-full opacity-0 cursor-pointer z-30"
            />
          </div>

          <Text as="span" size="xs" tone="muted" mono className="w-10 shrink-0">
            {track ? (hasDuration ? formatTime(duration) : '--:--') : '0:00'}
          </Text>
        </div>
      </div>

      {/* Right: Symmetrical Single-Line Quality Pill, EQ, Lyrics, Queue & Precise Volume */}
      <div className="flex items-center justify-end gap-1.5 shrink-0">
        <div className="relative shrink-0" ref={qualityMenuRef}>
          <button
            type="button"
            onClick={() => setQualityMenuOpen((v) => !v)}
            title="Audio Stream Quality"
            className="bragi-pressable h-7 px-2 rounded-md bg-bg-card border border-border-hairline hover:border-border-strong inline-flex items-center justify-center gap-1.5 whitespace-nowrap shrink-0 cursor-pointer"
          >
            <Gauge size={12} strokeWidth={1.75} className="text-accent shrink-0" />
            <span className="font-mono text-[11px] leading-none tabular-nums text-ink-secondary">
              {player.active_stream
                ? `${player.active_stream.codec} ${player.active_stream.bitrate_kbps}k`
                : (config?.quality_changer.preference ?? 'auto').toUpperCase()}
            </span>
          </button>

          {qualityMenuOpen && (
            <div className="bragi-popover-enter bragi-floating absolute bottom-10 right-0 w-64 rounded-xl bg-bg-card p-2 space-y-1 z-40">
              <div className="px-2 py-1 flex items-center justify-between">
                <Text as="span" size="xs" tone="muted" weight="medium">
                  Audio Quality
                </Text>
                {player.active_stream && (
                  <Badge variant="accent" mono>
                    {player.active_stream.quality_label}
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
                    className={`bragi-pressable w-full text-left px-2.5 py-2 rounded-sm cursor-pointer ${
                      selected
                        ? 'bg-accent-subtle text-ink-primary'
                        : 'hover:bg-bg-raised text-ink-secondary'
                    }`}
                  >
                    <div className="flex items-center justify-between">
                      <Text
                        as="span"
                        size="xs"
                        weight="medium"
                        tone={selected ? 'accent' : 'primary'}
                      >
                        {opt.label}
                      </Text>
                      {selected && (
                        <Text as="span" size="xs" tone="accent" mono>
                          Active
                        </Text>
                      )}
                    </div>
                    <Text as="div" size="xs" tone="muted">
                      {opt.desc}
                    </Text>
                  </button>
                );
              })}
            </div>
          )}
        </div>

        <IconButton
          label="Equalizer Studio"
          size="sm"
          active={eqActive}
          onClick={() => setActiveTab('equalizer')}
        >
          <SlidersHorizontal size={15} strokeWidth={1.75} />
        </IconButton>

        <IconButton
          label="Synced Lyrics Stage"
          size="sm"
          active={lyricsOpen}
          disabled={!track}
          onClick={() => setLyricsOpen(!lyricsOpen)}
        >
          <MicVocal size={15} strokeWidth={1.75} />
        </IconButton>

        <IconButton
          label="Up Next Queue"
          size="sm"
          active={queueOpen}
          onClick={() => setQueueOpen(!queueOpen)}
        >
          <ListMusic size={15} strokeWidth={1.75} />
        </IconButton>

        <div className="flex items-center gap-1.5 pl-1 shrink-0">
          <IconButton
            label={player.is_muted ? 'Unmute' : 'Mute'}
            size="sm"
            onClick={() => void setVolume(player.volume_percent, !player.is_muted)}
          >
            <VolumeIcon size={15} strokeWidth={1.75} />
          </IconButton>
          <div
            className="group w-16 xl:w-20 relative h-4 flex items-center"
            title={`Volume: ${player.volume_percent.toFixed(0)}% (Scroll to adjust)`}
          >
            <div className="w-full h-1.5 rounded-full bg-bg-raised overflow-hidden">
              <div
                style={{ width: `${player.is_muted ? 0 : player.volume_percent}%` }}
                className="h-full bg-ink-primary group-hover:bg-accent rounded-full transition-colors duration-150"
              />
            </div>
            <input
              type="range"
              aria-label="Volume"
              min={0}
              max={100}
              step={config?.precise_volume.step_percent ?? 1}
              value={player.is_muted ? 0 : player.volume_percent}
              onChange={(e) => void setVolume(Number(e.target.value), false)}
              className="bragi-range absolute inset-0 w-full opacity-0 cursor-pointer"
            />
          </div>
          <Text as="span" size="xs" tone="muted" align="right" mono className="w-8 shrink-0">
            {player.is_muted ? '0%' : `${Math.round(player.volume_percent)}%`}
          </Text>
        </div>
      </div>
    </footer>
  );
}
