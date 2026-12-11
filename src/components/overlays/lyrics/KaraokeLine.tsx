import { useEffect, useRef, useState } from 'react';
import { Lyric, LyricActive } from '@/components/ui';
import type { LyricLine } from '@/types/bragi';

export function KaraokeLineText({
  line,
  isActive,
  isNeighbor,
  isPast,
  currentMs,
  isPlaying,
  videoId,
}: {
  line: LyricLine;
  isActive: boolean;
  isNeighbor: boolean;
  isPast: boolean;
  currentMs: number;
  isPlaying: boolean;
  videoId: string;
}) {
  if (isActive && line.words.length > 0) {
    return (
      <ActiveWordSyncedLine
        line={line}
        basePosMs={currentMs}
        isPlaying={isPlaying}
        videoId={videoId}
      />
    );
  }

  if (isActive) {
    return <LyricActive>{line.text}</LyricActive>;
  }

  return <Lyric tone={isPast ? 'muted' : isNeighbor ? 'secondary' : 'muted'}>{line.text}</Lyric>;
}

function ActiveWordSyncedLine({
  line,
  basePosMs,
  isPlaying,
  videoId,
}: {
  line: LyricLine;
  basePosMs: number;
  isPlaying: boolean;
  videoId: string;
}) {
  const anchorRef = useRef({ posMs: basePosMs, wallMs: performance.now() });
  const [liveMs, setLiveMs] = useState(basePosMs);

  useEffect(() => {
    anchorRef.current = { posMs: basePosMs, wallMs: performance.now() };
    setLiveMs(basePosMs);
  }, [basePosMs, videoId]);

  useEffect(() => {
    if (!isPlaying) return;
    anchorRef.current.wallMs = performance.now();
    let rafId = 0;
    const step = () => {
      const elapsed = Math.min(250, Math.max(0, performance.now() - anchorRef.current.wallMs));
      setLiveMs(anchorRef.current.posMs + elapsed);
      rafId = requestAnimationFrame(step);
    };
    rafId = requestAnimationFrame(step);
    return () => cancelAnimationFrame(rafId);
  }, [isPlaying]);

  return (
    <LyricActive className="flex flex-wrap gap-x-[0.28em] gap-y-1">
      {line.words.map((w, i) => {
        const span = Math.max(80, w.end_ms - w.time_ms);
        const pct = Math.min(100, Math.max(0, ((liveMs - w.time_ms) / span) * 100));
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
    </LyricActive>
  );
}

export function InstrumentalDots({ progress }: { progress: number }) {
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
