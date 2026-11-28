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
 * YouTube Music-inspired full-width top-edge seekbar + crisp Obsidian Player Bar.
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
  const duration = Math.max(player.duration_secs, track?.duration_secs ?? 0, 1);
  const currentPos = draggingSeek ?? player.position_secs;
  const progressPct = Math.min(100, Math.max(0, (currentPos / duration) * 100));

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
      className="h-[76px] shrink-0 bg-bg-deep relative z-20 flex flex-col"
    >
      {/* Full-width top-edge Seekbar (YouTube Music Desktop style) */}
      <div
        className="group relative w-full h-3 -mt-1.5 flex items-center cursor-pointer z-30"
        onMouseMove={(e) => {
          if (!track) return;
          const rect = e.currentTarget.getBoundingClientRect();
          const pct = Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width));
          setHoverSeek({ pct: pct * 100, secs: pct * duration });
        }}
        onMouseLeave={() => setHoverSeek(null)}
      >
        {/* Hover timestamp tooltip */}
        {hoverSeek && track && (
          <div
            style={{ left: `clamp(28px, ${hoverSeek.pct}%, calc(100% - 28px))` }}
            className="pointer-events-none absolute -top-7 -translate-x-1/2 rounded-md bg-bg-card bragi-floating px-2 py-0.5 font-mono text-[11px] tabular-nums text-ink-primary"
          >
            {formatTime(hoverSeek.secs)}
          </div>
        )}

        {/* Expanding rail */}
        <div className="w-full h-[2.5px] group-hover:h-[5px] bg-bg-raised transition-[height] duration-150 ease-[var(--ease-out)] relative overflow-hidden">
          {/* SponsorBlock colored markers */}
          {player.sponsor_segments.map((seg) => {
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
                className={`absolute top-0 bottom-0 opacity-75 ${SPONSOR_COLORS[seg.category] ?? 'bg-amber-400'}`}
              />
            );
          })}

          {/* Skaldic Crimson played progress */}
          <div
            style={{ width: `${progressPct}%` }}
            className="h-full bg-accent relative z-10"
          />
        </div>

        {/* Tactile seek thumb on hover */}
        {track && (
          <div
            style={{ left: `${progressPct}%` }}
            className="pointer-events-none absolute top-1/2 -translate-x-1/2 -translate-y-1/2 h-3 w-3 rounded-full bg-accent shadow-[0_0_0_2px_var(--bragi-bg-deep)] opacity-0 scale-75 group-hover:opacity-100 group-hover:scale-100 transition-[opacity,transform] duration-150 ease-[var(--ease-out)] z-20"
          />
        )}

        <input
          type="range"
          aria-label="Seek position"
          min={0}
          max={duration}
          step={0.1}
          value={currentPos}
          disabled={!track}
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

      {/* Main 3-column controls row */}
      <div className="flex-1 px-4 flex items-center justify-between gap-4">
        {/* Left: Transport + Timestamps (or Track info on left — clean balanced layout) */}
        <div className="w-[310px] min-w-0 flex items-center gap-3">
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
                <div className="flex items-center gap-2 min-w-0">
                  <Text as="span" size="xs" tone="secondary" truncate>
                    {track.artist}
                  </Text>
                </div>
              </div>
            </>
          ) : (
            <div className="flex items-center gap-3">
              <div className="h-11 w-11 rounded-lg bg-bg-card border border-border-hairline flex items-center justify-center text-ink-muted shrink-0">
                <Music size={17} strokeWidth={1.75} />
              </div>
              <div>
                <Text as="div" size="sm" tone="secondary" weight="medium">
                  Nothing playing
                </Text>
                <Text as="div" size="xs" tone="muted">
                  Pick a song from Home or Search
                </Text>
              </div>
            </div>
          )}
        </div>

        {/* Center: Transport Controls + Crisp Tabular Time Readout */}
        <div className="flex items-center gap-3">
          <Text as="span" size="xs" tone="muted" align="right" mono className="w-10">
            {formatTime(currentPos)}
          </Text>

          <div className="flex items-center gap-1.5">
            <IconButton
              label="Shuffle"
              size="sm"
              active={player.shuffle}
              onClick={() => void toggleShuffle()}
            >
              <Shuffle size={15} strokeWidth={1.75} />
            </IconButton>
            <IconButton
              label="Previous"
              size="sm"
              disabled={!track}
              onClick={() => void playPrev()}
            >
              <SkipBack size={16} strokeWidth={1.75} />
            </IconButton>
            <IconButton
              label={player.is_playing ? 'Pause' : 'Play'}
              variant="accent"
              size="lg"
              disabled={!track}
              onClick={() => void togglePlayPause()}
            >
              {player.is_buffering ? (
                <span className="h-4 w-4 rounded-full border-2 border-accent-ink border-t-transparent animate-spin" />
              ) : player.is_playing ? (
                <Pause size={17} strokeWidth={2} />
              ) : (
                <Play size={17} strokeWidth={2} className="translate-x-[1px]" />
              )}
            </IconButton>
            <IconButton
              label="Next"
              size="sm"
              disabled={!track}
              onClick={() => void playNext()}
            >
              <SkipForward size={16} strokeWidth={1.75} />
            </IconButton>
            <IconButton
              label={`Repeat: ${player.repeat_mode}`}
              size="sm"
              active={player.repeat_mode !== 'off'}
              onClick={() => void cycleRepeat()}
            >
              {player.repeat_mode === 'one' ? (
                <Repeat1 size={15} strokeWidth={1.75} />
              ) : (
                <Repeat size={15} strokeWidth={1.75} />
              )}
            </IconButton>
          </div>

          <Text as="span" size="xs" tone="muted" mono className="w-10">
            {track ? formatTime(duration) : '0:00'}
          </Text>
        </div>

        {/* Right: Quality Changer, EQ, Lyrics Stage, Queue, Precise Volume */}
        <div className="w-[310px] flex items-center justify-end gap-1.5">
          {/* Origin-Aware Quality Changer Popover */}
          <div className="relative" ref={qualityMenuRef}>
            <button
              type="button"
              onClick={() => setQualityMenuOpen((v) => !v)}
              title="Audio Stream Quality"
              className="bragi-pressable h-7 px-2 rounded-md bg-bg-card border border-border-hairline hover:border-border-strong flex items-center gap-1.5 cursor-pointer"
            >
              <Gauge size={12} strokeWidth={1.75} className="text-accent" />
              <Text as="span" size="xs" tone="secondary" mono>
                {player.active_stream
                  ? `${player.active_stream.codec} ${player.active_stream.bitrate_kbps}k`
                  : (config?.quality_changer.preference ?? 'auto').toUpperCase()}
              </Text>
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
                        <Text as="span" size="xs" weight="medium" tone={selected ? 'accent' : 'primary'}>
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

          {/* Precise Volume Control */}
          <div className="flex items-center gap-1.5 pl-1">
            <IconButton
              label={player.is_muted ? 'Unmute' : 'Mute'}
              size="sm"
              onClick={() => void setVolume(player.volume_percent, !player.is_muted)}
            >
              <VolumeIcon size={15} strokeWidth={1.75} />
            </IconButton>
            <div
              className="group w-20 relative h-4 flex items-center"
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
            <Text as="span" size="xs" tone="muted" align="right" mono className="w-8">
              {player.is_muted ? '0%' : `${Math.round(player.volume_percent)}%`}
            </Text>
          </div>
        </div>
      </div>
    </footer>
  );
}
