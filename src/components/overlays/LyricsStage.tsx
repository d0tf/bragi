import { useEffect, useMemo, useRef, useState } from 'react';
import {
  X,
  SkipBack,
  SkipForward,
  ArrowDown,
  RefreshCw,
  MicVocal,
  Music,
  Minus,
  Plus,
} from 'lucide-react';
import {
  Badge,
  Button,
  Heading,
  IconButton,
  Lyric,
  LyricActive,
  MediaCover,
  Mono,
  PlayButton,
  Text,
} from '@/components/ui';
import { AsciiField } from '@/components/ui/AsciiField';
import { formatTime } from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';
import type { LyricLine, LyricsProviderId } from '@/types/bragi';

/**
 * Full-stage Lyrics overlay (DESIGN.md §8).
 * - Strictly 2 providers (LRCLIB & YouTube Music), neutral source selector.
 * - Active line rendered cleanly in LyricActive (ink-primary) with NO crimson side bar.
 * - Bottom wave AsciiField band (~220px) + --ease-drawer entrance.
 */
export function LyricsStage() {
  const open = useAppStore((s) => s.lyricsOpen);
  const setOpen = useAppStore((s) => s.setLyricsOpen);
  const player = useAppStore((s) => s.player);
  const config = useAppStore((s) => s.config);
  const lyrics = useAppStore((s) => s.lyrics);
  const lyricsLoading = useAppStore((s) => s.lyricsLoading);
  const loadLyrics = useAppStore((s) => s.loadLyrics);
  const seekTo = useAppStore((s) => s.seekTo);
  const togglePlayPause = useAppStore((s) => s.togglePlayPause);
  const playNext = useAppStore((s) => s.playNext);
  const playPrev = useAppStore((s) => s.playPrev);

  const scrollContainerRef = useRef<HTMLDivElement>(null);
  const lineRefs = useRef<Map<number, HTMLButtonElement>>(new Map());
  const [userScrolled, setUserScrolled] = useState(false);
  const [selectedProvider, setSelectedProvider] = useState<LyricsProviderId | null>(null);
  const [syncOffsetMs, setSyncOffsetMs] = useState(0);
  const [draggingSeek, setDraggingSeek] = useState<number | null>(null);
  const [interpolatedMs, setInterpolatedMs] = useState(0);
  const anchorRef = useRef<{ posMs: number; wallMs: number }>({ posMs: 0, wallMs: 0 });
  const programmaticScrollUntil = useRef(0);

  const track = player.current_track;
  const showTimeCodes = config?.synced_lyrics.show_time_codes ?? false;

  useEffect(() => {
    const posMs = player.position_secs * 1000;
    anchorRef.current = { posMs, wallMs: performance.now() };
    setInterpolatedMs(posMs);
  }, [player.position_secs, track?.video_id]);

  const hasWordSync = useMemo(
    () => Boolean(lyrics?.synced && lyrics.lines.some((l) => l.words.length > 0)),
    [lyrics],
  );

  useEffect(() => {
    if (!open || !player.is_playing || !hasWordSync) return;
    let rafId = 0;
    const step = () => {
      const elapsed = Math.min(250, Math.max(0, performance.now() - anchorRef.current.wallMs));
      setInterpolatedMs(anchorRef.current.posMs + elapsed);
      rafId = requestAnimationFrame(step);
    };
    rafId = requestAnimationFrame(step);
    return () => cancelAnimationFrame(rafId);
  }, [open, player.is_playing, hasWordSync]);

  const currentMs = Math.max(
    0,
    (hasWordSync ? interpolatedMs : player.position_secs * 1000) + syncOffsetMs,
  );

  const activeIndex = useMemo(() => {
    if (!lyrics?.synced || lyrics.lines.length === 0) return -1;
    let idx = -1;
    for (let i = 0; i < lyrics.lines.length; i++) {
      if (currentMs >= lyrics.lines[i].time_ms) {
        idx = i;
      } else {
        break;
      }
    }
    return idx;
  }, [lyrics, currentMs]);

  const interludeInfo = useMemo(() => {
    if (!lyrics?.synced || lyrics.lines.length === 0) return null;
    const first = lyrics.lines[0];
    if (activeIndex === -1 && first.time_ms >= 5000 && currentMs < first.time_ms) {
      return { afterIndex: -1, progress: Math.min(1, Math.max(0, currentMs / first.time_ms)) };
    }
    if (activeIndex >= 0) {
      const cur = lyrics.lines[activeIndex];
      if (cur.text.trim() === '' && cur.duration_ms >= 4500) {
        return {
          afterIndex: activeIndex,
          progress: Math.min(1, Math.max(0, (currentMs - cur.time_ms) / Math.max(1, cur.duration_ms))),
        };
      }
    }
    return null;
  }, [lyrics, activeIndex, currentMs]);

  const scrollToActive = (smooth = true) => {
    const container = scrollContainerRef.current;
    const el = lineRefs.current.get(activeIndex);
    if (!container || !el) return;
    const targetTop = el.offsetTop - container.clientHeight * 0.38 + el.clientHeight * 0.5;
    programmaticScrollUntil.current = Date.now() + 650;
    container.scrollTo({
      top: Math.max(0, targetTop),
      behavior: smooth ? 'smooth' : 'auto',
    });
  };

  useEffect(() => {
    if (!open || userScrolled || activeIndex < 0) return;
    scrollToActive(true);
  }, [open, activeIndex, userScrolled]);

  useEffect(() => {
    setUserScrolled(false);
    setSelectedProvider(null);
    setSyncOffsetMs(0);
  }, [track?.video_id]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, setOpen]);

  if (!open || !track) return null;

  const rawDuration = Math.max(player.duration_secs, track.duration_secs ?? 0);
  const hasDuration = rawDuration > 0.5;
  const duration = hasDuration ? rawDuration : 0;
  const currentPos = hasDuration
    ? Math.min(duration, Math.max(0, draggingSeek ?? player.position_secs))
    : Math.max(0, draggingSeek ?? player.position_secs);
  const progressPct = hasDuration ? Math.min(100, Math.max(0, (currentPos / duration) * 100)) : 0;

  const handleManualScroll = () => {
    if (Date.now() < programmaticScrollUntil.current) return;
    if (lyrics?.synced) setUserScrolled(true);
  };

  const adjustSync = (deltaMs: number) => {
    setSyncOffsetMs((prev) => Math.max(-5000, Math.min(5000, prev + deltaMs)));
  };

  const formattedOffset = `${syncOffsetMs >= 0 ? '+' : ''}${(syncOffsetMs / 1000).toFixed(1)}s`;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Lyrics stage"
      className="bragi-stage-enter fixed inset-x-0 top-12 bottom-20 z-30 bg-bg-canvas overflow-hidden flex"
    >
      {/* Bottom wave AsciiField band (~220px, masked upward — DESIGN.md §5 & §8) */}
      <div className="absolute inset-x-0 bottom-0 h-[220px] pointer-events-none z-0">
        <AsciiField mode="wave" mask="bottom" />
      </div>

      {/* Top-right tools: sync offset (+0.0s) · neutral source selector · reload · close */}
      <div className="absolute top-4 right-5 z-20 flex items-center gap-2">
        {lyrics?.synced && (
          <div className="inline-flex items-center rounded-md bg-bg-card bragi-surface p-0.5 h-9">
            <IconButton
              label="Delay lyrics 0.2 seconds"
              size="sm"
              onClick={() => adjustSync(-200)}
            >
              <Minus size={13} strokeWidth={1.75} />
            </IconButton>
            <button
              type="button"
              onClick={() => setSyncOffsetMs(0)}
              title="Reset lyrics timing offset"
              className="h-7 px-2 rounded-sm hover:bg-bg-raised cursor-pointer min-w-[52px] text-center"
            >
              <Mono tone={syncOffsetMs === 0 ? 'secondary' : 'primary'}>
                {formattedOffset}
              </Mono>
            </button>
            <IconButton
              label="Advance lyrics 0.2 seconds"
              size="sm"
              onClick={() => adjustSync(200)}
            >
              <Plus size={13} strokeWidth={1.75} />
            </IconButton>
          </div>
        )}

        <div className="inline-flex items-center rounded-md bg-bg-card bragi-surface p-0.5 h-9">
          {(['lrclib', 'ytmusic'] as LyricsProviderId[]).map((pid) => {
            const active = (lyrics?.provider ?? selectedProvider) === pid;
            return (
              <button
                key={pid}
                type="button"
                aria-pressed={active}
                onClick={() => {
                  setSelectedProvider(pid);
                  void loadLyrics(pid);
                }}
                className={`bragi-pressable h-8 px-3 rounded-sm cursor-pointer ${
                  active
                    ? 'bg-bg-hover text-ink-primary'
                    : 'text-ink-secondary hover:text-ink-primary'
                }`}
              >
                <Text
                  as="span"
                  size="xs"
                  weight="medium"
                  tone={active ? 'primary' : 'secondary'}
                >
                  {pid === 'lrclib' ? 'LRCLIB' : 'YouTube Music'}
                </Text>
              </button>
            );
          })}
        </div>

        <IconButton
          label="Reload lyrics"
          variant="raised"
          onClick={() => void loadLyrics(selectedProvider ?? lyrics?.provider ?? null)}
        >
          <RefreshCw size={15} strokeWidth={1.75} className={lyricsLoading ? 'animate-spin' : ''} />
        </IconButton>

        <IconButton
          label="Close lyrics"
          variant="raised"
          onClick={() => setOpen(false)}
        >
          <X size={16} strokeWidth={1.75} />
        </IconButton>
      </div>

      {/* Left Column: 320px art, title, artist · album, seekbar, transport, badge */}
      <div className="relative z-10 w-[400px] lg:w-[440px] shrink-0 flex flex-col items-center justify-center p-10 border-r border-hairline">
        <div className="w-full max-w-[320px] space-y-5">
          <MediaCover
            src={track.thumbnail_url}
            alt={track.title}
            iconSize={48}
            loading="eager"
            className="w-full aspect-square rounded-xl bragi-floating"
          />

          <div className="space-y-1">
            <Heading level={1} className="truncate">
              {track.title}
            </Heading>
            <Text size="md" tone="secondary" truncate>
              {track.album ? `${track.artist} · ${track.album}` : track.artist}
            </Text>
          </div>

          {/* Inline stage seekbar with mono times */}
          <div className="space-y-1.5">
            <div className="group relative h-4 flex items-center cursor-pointer">
              <div className="w-full h-1 group-hover:h-1.5 rounded-full bg-bg-raised overflow-hidden transition-[height] duration-150">
                <div style={{ width: `${progressPct}%` }} className="h-full bg-accent rounded-full" />
              </div>
              <input
                type="range"
                aria-label="Seek position"
                min={0}
                max={hasDuration ? duration : 1}
                step={0.1}
                value={hasDuration ? currentPos : 0}
                disabled={!hasDuration}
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
                className="bragi-range absolute inset-0 w-full opacity-0 cursor-pointer"
              />
            </div>
            <div className="flex items-center justify-between">
              <Mono tone="muted">{formatTime(currentPos)}</Mono>
              <Mono tone="muted">{hasDuration ? formatTime(duration) : '--:--'}</Mono>
            </div>
          </div>

          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-2">
              <IconButton label="Previous" variant="raised" onClick={() => void playPrev()}>
                <SkipBack size={18} strokeWidth={1.75} />
              </IconButton>
              <PlayButton
                size="md"
                playing={player.is_playing}
                loading={player.is_buffering}
                onClick={() => void togglePlayPause()}
              />
              <IconButton label="Next" variant="raised" onClick={() => void playNext()}>
                <SkipForward size={18} strokeWidth={1.75} />
              </IconButton>
            </div>

            {lyrics && (
              <Badge variant={lyrics.synced ? 'accent' : 'neutral'} mono={false}>
                {hasWordSync
                  ? 'Word-synced'
                  : lyrics.synced
                    ? 'Line-synced'
                    : 'Plain lyrics'}
              </Badge>
            )}
          </div>
        </div>
      </div>

      {/* Right Column: Vertically centered lyrics (no crimson left bar — DESIGN.md §8) */}
      <div className="relative z-10 flex-1 min-w-0 flex flex-col">
        {lyricsLoading ? (
          <div className="flex-1 flex flex-col items-center justify-center gap-3">
            <span className="h-6 w-6 rounded-full border-2 border-accent border-t-transparent animate-spin" />
            <Text size="sm" tone="secondary">
              Loading lyrics...
            </Text>
          </div>
        ) : !lyrics ? (
          <div className="flex-1 flex flex-col items-center justify-center gap-3 p-8 text-center">
            <div className="h-12 w-12 rounded-lg bg-bg-card bragi-surface flex items-center justify-center text-ink-muted">
              <MicVocal size={20} strokeWidth={1.75} />
            </div>
            <Heading level={3}>No lyrics found</Heading>
            <Text size="sm" tone="secondary">
              {selectedProvider === 'lrclib'
                ? 'Not found on LRCLIB. Try switching to YouTube Music.'
                : selectedProvider === 'ytmusic'
                  ? 'Not found on YouTube Music. Try switching to LRCLIB.'
                  : 'Checked both LRCLIB and YouTube Music.'}
            </Text>
          </div>
        ) : lyrics.instrumental ? (
          <div className="flex-1 flex flex-col items-center justify-center gap-3 p-8 text-center">
            <div className="h-12 w-12 rounded-lg bg-bg-card bragi-surface flex items-center justify-center text-accent">
              <Music size={20} strokeWidth={1.75} />
            </div>
            <Heading level={2}>Instrumental track</Heading>
            <Text size="sm" tone="secondary">
              No vocals on this recording.
            </Text>
          </div>
        ) : lyrics.synced && lyrics.lines.length > 0 ? (
          <>
            <div
              ref={scrollContainerRef}
              onScroll={handleManualScroll}
              className="lyrics-eased-mask flex-1 overflow-y-auto px-12 py-[30vh] space-y-5 scroll-smooth"
            >
              {interludeInfo && interludeInfo.afterIndex === -1 && (
                <InstrumentalDots progress={interludeInfo.progress} />
              )}

              {lyrics.lines.map((line, idx) => {
                const isActive = idx === activeIndex;
                const distance = activeIndex === -1 ? idx + 1 : Math.abs(idx - activeIndex);
                const isNeighbor = distance === 1;

                if (line.text.trim() === '') {
                  if (interludeInfo && interludeInfo.afterIndex === idx) {
                    return (
                      <div key={idx} className="py-2">
                        <InstrumentalDots progress={interludeInfo.progress} />
                      </div>
                    );
                  }
                  return null;
                }

                const opacity = isActive
                  ? 1
                  : userScrolled
                    ? 0.78
                    : isNeighbor
                      ? 0.68
                      : Math.max(0.24, 0.52 - (distance - 1) * 0.08);

                return (
                  <button
                    key={`${line.time_ms}-${idx}`}
                    ref={(node) => {
                      if (node) lineRefs.current.set(idx, node);
                      else lineRefs.current.delete(idx);
                    }}
                    type="button"
                    onClick={() => {
                      setUserScrolled(false);
                      void seekTo(Math.max(0, (line.time_ms - syncOffsetMs) / 1000));
                    }}
                    style={{ opacity }}
                    className="block w-full text-left transition-opacity duration-250 ease-[var(--ease-out)] hover:opacity-100 cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent rounded-md py-1"
                  >
                    <div className="flex items-baseline gap-4">
                      {showTimeCodes && (
                        <Mono tone="muted" className="shrink-0">
                          {formatTime(line.time_ms / 1000)}
                        </Mono>
                      )}
                      <KaraokeLineText
                        line={line}
                        isActive={isActive}
                        isNeighbor={isNeighbor}
                        currentMs={currentMs}
                      />
                    </div>
                  </button>
                );
              })}
            </div>

            {userScrolled && activeIndex >= 0 && (
              <div className="bragi-toast-enter absolute bottom-6 right-8 z-20">
                <Button
                  variant="primary"
                  size="sm"
                  onClick={() => {
                    setUserScrolled(false);
                    scrollToActive(true);
                  }}
                >
                  <ArrowDown size={14} strokeWidth={1.75} />
                  Back to live line
                </Button>
              </div>
            )}
          </>
        ) : (
          <div className="flex-1 overflow-y-auto px-12 py-16">
            <pre className="font-sans text-[18px] leading-[1.8] text-ink-primary whitespace-pre-wrap max-w-[65ch]">
              {lyrics.plain_text}
            </pre>
          </div>
        )}
      </div>
    </div>
  );
}

function KaraokeLineText({
  line,
  isActive,
  isNeighbor,
  currentMs,
}: {
  line: LyricLine;
  isActive: boolean;
  isNeighbor: boolean;
  currentMs: number;
}) {
  if (isActive && line.words.length > 0) {
    return (
      <LyricActive className="flex flex-wrap gap-x-[0.28em] gap-y-1">
        {line.words.map((w, i) => {
          const span = Math.max(80, w.end_ms - w.time_ms);
          const pct = Math.min(100, Math.max(0, ((currentMs - w.time_ms) / span) * 100));
          return (
            <span
              key={`${w.time_ms}-${i}`}
              className="karaoke-line-fill"
              style={{
                backgroundImage: `linear-gradient(90deg, var(--bragi-ink-primary) ${pct}%, var(--bragi-ink-muted) ${pct}%)`,
              }}
            >
              {w.word}
            </span>
          );
        })}
      </LyricActive>
    );
  }

  if (isActive) {
    return <LyricActive>{line.text}</LyricActive>;
  }

  return <Lyric tone={isNeighbor ? 'secondary' : 'muted'}>{line.text}</Lyric>;
}

function InstrumentalDots({ progress }: { progress: number }) {
  return (
    <div className="flex items-center gap-2.5 py-2" aria-label="Instrumental interlude">
      {[0, 1, 2].map((i) => {
        const active = progress >= i / 3;
        return (
          <span
            key={i}
            style={{ animationDelay: `${i * 220}ms` }}
            className={`interlude-dot h-2.5 w-2.5 rounded-full transition-colors ${
              active ? 'bg-accent' : 'bg-ink-muted/60'
            }`}
          />
        );
      })}
    </div>
  );
}
