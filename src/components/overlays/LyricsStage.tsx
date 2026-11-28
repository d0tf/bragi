import { useEffect, useMemo, useRef, useState } from 'react';
import {
  X,
  Play,
  Pause,
  SkipBack,
  SkipForward,
  ArrowDown,
  RefreshCw,
  MicVocal,
  Music,
} from 'lucide-react';
import { Badge, Button, Heading, IconButton, MediaCover, Text } from '@/components/ui';
import { formatTime } from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';
import type { LyricLine, LyricsProviderId } from '@/types/bragi';

/**
 * Custom Bragi Karaoke Stage (Strictly 2 Providers: LRClib & YouTube Music).
 * - True word-by-word sweep ONLY when real word-level timestamps exist (Enhanced LRC).
 * - Crisp full-line highlight for line-synced lyrics (YouTube Music / standard LRC) — never fakes mid-word cuts.
 * - 60fps interpolated playback clock + zero-GPU-blur ambient wash.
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
  const [interpolatedMs, setInterpolatedMs] = useState(0);
  const anchorRef = useRef<{ posMs: number; wallMs: number }>({ posMs: 0, wallMs: 0 });
  const programmaticScrollUntil = useRef(0);

  const track = player.current_track;
  const ambientBackdrop = config?.synced_lyrics.ambient_backdrop ?? true;
  const showTimeCodes = config?.synced_lyrics.show_time_codes ?? false;

  // Keep local high-resolution anchor synced with Rust 12 Hz ticks
  useEffect(() => {
    const posMs = player.position_secs * 1000;
    anchorRef.current = { posMs, wallMs: performance.now() };
    setInterpolatedMs(posMs);
  }, [player.position_secs, track?.video_id]);

  // Smooth 60fps clock interpolation ONLY when stage is open & playing with word-level karaoke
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

  const currentMs = hasWordSync ? interpolatedMs : player.position_secs * 1000;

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
      const progress = Math.min(1, Math.max(0, currentMs / first.time_ms));
      return { afterIndex: -1, progress };
    }
    if (activeIndex >= 0) {
      const cur = lyrics.lines[activeIndex];
      if (cur.text.trim() === '' && cur.duration_ms >= 4500) {
        const progress = Math.min(
          1,
          Math.max(0, (currentMs - cur.time_ms) / Math.max(1, cur.duration_ms)),
        );
        return { afterIndex: activeIndex, progress };
      }
    }
    return null;
  }, [lyrics, activeIndex, currentMs]);

  const scrollToActive = (smooth = true) => {
    const container = scrollContainerRef.current;
    const el = lineRefs.current.get(activeIndex);
    if (!container || !el) return;
    const targetTop =
      el.offsetTop - container.clientHeight * 0.36 + el.clientHeight * 0.5;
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

  const handleManualScroll = () => {
    if (Date.now() < programmaticScrollUntil.current) return;
    if (lyrics?.synced) {
      setUserScrolled(true);
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Synced Lyrics Stage"
      className="bragi-stage-enter fixed inset-x-0 top-11 bottom-[84px] z-30 bg-bg-canvas overflow-hidden flex"
    >
      {/* Lightweight zero-texture ambient gradient wash */}
      {ambientBackdrop && (
        <div
          aria-hidden="true"
          className="absolute inset-0 pointer-events-none"
          style={{
            background:
              'radial-gradient(ellipse 65% 60% at 22% 45%, rgba(244, 63, 94, 0.11), transparent 70%), radial-gradient(ellipse 55% 55% at 78% 60%, rgba(244, 63, 94, 0.06), transparent 72%)',
          }}
        />
      )}

      {/* Top-right stage controls: Provider Switch + Refresh + Close */}
      <div className="absolute top-4 right-5 z-20 flex items-center gap-2">
        <div className="inline-flex items-center rounded-lg bg-bg-card border border-border-hairline p-1">
          {(['lrclib', 'ytmusic'] as LyricsProviderId[]).map((pid) => {
            const active = (lyrics?.provider ?? selectedProvider) === pid;
            return (
              <button
                key={pid}
                type="button"
                onClick={() => {
                  setSelectedProvider(pid);
                  void loadLyrics(pid);
                }}
                className={`bragi-pressable h-7 px-2.5 rounded-sm text-[11px] font-medium cursor-pointer ${
                  active
                    ? 'bg-accent text-accent-ink'
                    : 'text-ink-secondary hover:text-ink-primary'
                }`}
              >
                {pid === 'lrclib' ? 'LRClib' : 'YouTube Music'}
              </button>
            );
          })}
        </div>

        <IconButton
          label="Refetch lyrics"
          variant="raised"
          size="sm"
          onClick={() => void loadLyrics(selectedProvider ?? lyrics?.provider ?? null)}
        >
          <RefreshCw size={13} strokeWidth={1.75} className={lyricsLoading ? 'animate-spin' : ''} />
        </IconButton>

        <IconButton
          label="Close Lyrics Stage"
          variant="raised"
          size="sm"
          onClick={() => setOpen(false)}
        >
          <X size={15} strokeWidth={1.75} />
        </IconButton>
      </div>

      {/* Left Column: Album Artwork + Metadata + Transport */}
      <div className="relative z-10 w-[38%] max-w-[440px] shrink-0 flex flex-col items-center justify-center p-10 border-r border-border-hairline">
        <div className="w-full max-w-[290px] space-y-6">
          <MediaCover
            src={track.thumbnail_url}
            alt={track.title}
            iconSize={48}
            loading="eager"
            className="w-full aspect-square rounded-2xl bragi-floating"
          />

          <div className="space-y-1.5">
            <Heading level={2} className="truncate">
              {track.title}
            </Heading>
            <Text size="md" tone="secondary" truncate>
              {track.artist}
            </Text>
            {track.album && (
              <Text size="xs" tone="muted" truncate>
                {track.album}
              </Text>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {lyrics && (
              <Badge variant={lyrics.synced ? 'accent' : 'neutral'}>
                {hasWordSync
                  ? 'Word-Synced Karaoke'
                  : lyrics.synced
                    ? 'Line-Synced'
                    : 'Plain Lyrics'}
              </Badge>
            )}
            {lyrics?.inexact && <Badge variant="neutral">Closest Match</Badge>}
            {lyrics?.instrumental && <Badge variant="moss">Instrumental</Badge>}
          </div>

          <div className="flex items-center gap-3 pt-1">
            <IconButton label="Previous" variant="raised" onClick={() => void playPrev()}>
              <SkipBack size={16} strokeWidth={1.75} />
            </IconButton>
            <IconButton
              label={player.is_playing ? 'Pause' : 'Play'}
              variant="accent"
              size="lg"
              onClick={() => void togglePlayPause()}
            >
              {player.is_playing ? (
                <Pause size={18} strokeWidth={2} />
              ) : (
                <Play size={18} strokeWidth={2} className="translate-x-[1px]" />
              )}
            </IconButton>
            <IconButton label="Next" variant="raised" onClick={() => void playNext()}>
              <SkipForward size={16} strokeWidth={1.75} />
            </IconButton>
          </div>
        </div>
      </div>

      {/* Right Column: Custom Crisp Karaoke Stage */}
      <div className="relative z-10 flex-1 min-w-0 flex flex-col">
        {lyricsLoading ? (
          <div className="flex-1 flex flex-col items-center justify-center gap-3">
            <span className="h-6 w-6 rounded-full border-2 border-accent border-t-transparent animate-spin" />
            <Text size="sm" tone="secondary">
              Fetching synchronized lyrics from LRClib &amp; YouTube Music...
            </Text>
          </div>
        ) : !lyrics ? (
          <div className="flex-1 flex flex-col items-center justify-center gap-3 p-8 text-center">
            <div className="h-12 w-12 rounded-xl bg-bg-card bragi-surface flex items-center justify-center text-ink-muted">
              <MicVocal size={20} strokeWidth={1.75} />
            </div>
            <Heading level={3}>No lyrics available for this track</Heading>
            <Text size="sm" tone="muted">
              {selectedProvider === 'lrclib'
                ? 'Not found on LRClib — try switching to YouTube Music.'
                : selectedProvider === 'ytmusic'
                  ? 'Not found on YouTube Music — try switching to LRClib.'
                  : 'Checked both LRClib and YouTube Music.'}
            </Text>
          </div>
        ) : lyrics.instrumental ? (
          <div className="flex-1 flex flex-col items-center justify-center gap-3 p-8 text-center">
            <div className="h-12 w-12 rounded-xl bg-bg-card bragi-surface flex items-center justify-center text-accent">
              <Music size={20} strokeWidth={1.75} />
            </div>
            <Heading level={2}>Instrumental Track</Heading>
            <Text size="sm" tone="secondary">
              Sit back and enjoy the arrangement.
            </Text>
          </div>
        ) : lyrics.synced && lyrics.lines.length > 0 ? (
          <>
            <div
              ref={scrollContainerRef}
              onScroll={handleManualScroll}
              className="lyrics-eased-mask flex-1 overflow-y-auto px-12 py-[28vh] space-y-5 scroll-smooth"
            >
              {interludeInfo && interludeInfo.afterIndex === -1 && (
                <InstrumentalDots progress={interludeInfo.progress} />
              )}

              {lyrics.lines.map((line, idx) => {
                const isActive = idx === activeIndex;
                const distance = activeIndex === -1 ? idx + 1 : Math.abs(idx - activeIndex);
                const isPast = activeIndex !== -1 && idx < activeIndex;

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
                    ? 0.72
                    : isPast
                      ? Math.max(0.24, 0.44 - distance * 0.06)
                      : Math.max(0.28, 0.64 - distance * 0.09);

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
                      void seekTo(line.time_ms / 1000);
                    }}
                    style={{
                      opacity,
                      transform: isActive ? 'translateX(6px) scale(1.02)' : 'translateX(0) scale(1)',
                      transformOrigin: 'left center',
                    }}
                    className={`group relative block w-full text-left transition-[transform,opacity] duration-250 ease-[var(--ease-out)] hover:opacity-100 cursor-pointer focus-visible:outline-2 focus-visible:outline-accent rounded-lg py-1.5 pl-4 ${
                      isActive
                        ? 'before:content-[""] before:absolute before:left-0 before:top-2 before:bottom-2 before:w-[3px] before:rounded-full before:bg-accent'
                        : ''
                    }`}
                  >
                    <div className="flex items-baseline gap-4">
                      {showTimeCodes && (
                        <span className="font-mono text-[11px] tabular-nums text-ink-muted shrink-0">
                          {formatTime(line.time_ms / 1000)}
                        </span>
                      )}
                      <KaraokeLineText
                        line={line}
                        isActive={isActive}
                        isPast={isPast}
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
                  <ArrowDown size={13} strokeWidth={1.75} />
                  Back to live line
                </Button>
              </div>
            )}
          </>
        ) : (
          <div className="flex-1 overflow-y-auto px-12 py-16">
            <pre className="font-sans text-[19px] leading-[1.8] text-ink-primary/90 whitespace-pre-wrap max-w-[65ch]">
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
  isPast,
  currentMs,
}: {
  line: LyricLine;
  isActive: boolean;
  isPast: boolean;
  currentMs: number;
}) {
  // True word-by-word karaoke sweep ONLY when genuine word timestamps exist (Enhanced LRC)
  if (isActive && line.words.length > 0) {
    return (
      <span className="text-[28px] leading-[1.32] font-bold tracking-[-0.02em] flex flex-wrap gap-x-[0.28em] gap-y-1">
        {line.words.map((w, i) => {
          const span = Math.max(80, w.end_ms - w.time_ms);
          const pct = Math.min(100, Math.max(0, ((currentMs - w.time_ms) / span) * 100));
          const lit = pct > 0 && pct < 100;
          return (
            <span
              key={`${w.time_ms}-${i}`}
              className="karaoke-line-fill transition-transform duration-150 ease-[var(--ease-out)]"
              style={{
                transform: lit ? 'translateY(-1.5px)' : undefined,
                backgroundImage: `linear-gradient(90deg, var(--bragi-ink-primary) ${pct}%, var(--bragi-ink-muted) ${pct}%)`,
              }}
            >
              {w.word}
            </span>
          );
        })}
      </span>
    );
  }

  // Crisp full-line highlight for line-synced lyrics (YouTube Music & standard LRC):
  // never fakes a horizontal mid-word wipe across inter-line silence.
  if (isActive) {
    return (
      <span className="text-[28px] leading-[1.32] font-bold tracking-[-0.02em] text-ink-primary">
        {line.text}
      </span>
    );
  }

  return (
    <span
      className={`text-[24px] leading-[1.36] font-semibold tracking-[-0.015em] ${
        isPast ? 'text-ink-secondary' : 'text-ink-primary'
      }`}
    >
      {line.text}
    </span>
  );
}

function InstrumentalDots({ progress }: { progress: number }) {
  return (
    <div className="flex items-center gap-2.5 py-2 pl-4" aria-label="Instrumental interlude">
      {[0, 1, 2].map((i) => {
        const threshold = i / 3;
        const active = progress >= threshold;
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
