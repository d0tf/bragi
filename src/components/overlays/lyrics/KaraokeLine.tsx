import { useCallback, useEffect, useLayoutEffect, useRef } from 'react';
import { Lyric, LyricActive } from '@/components/ui';
import { useAppStore } from '@/stores/appStore';
import type { LyricLine } from '@/types/bragi';

export function KaraokeLineText({
  line,
  isActive,
  isNeighbor,
  isPast,
  isPlaying,
  videoId,
  currentMs,
}: {
  line: LyricLine;
  isActive: boolean;
  isNeighbor: boolean;
  isPast: boolean;
  isPlaying: boolean;
  videoId: string;
  currentMs?: number;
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
  basePosMs?: number;
  isPlaying: boolean;
  videoId: string;
}) {
  const isScrubbing = useAppStore((s) => s.seekPreviewSecs !== null);
  const effectivePlaying = isPlaying && !isScrubbing;
  const anchorRef = useRef({ posMs: 0, wallMs: performance.now() });
  const wordRefs = useRef<(HTMLSpanElement | null)[]>([]);

  const applyWordStyles = useCallback(
    (ms: number) => {
      for (let i = 0; i < line.words.length; i++) {
        const el = wordRefs.current[i];
        if (!el) continue;
        const w = line.words[i];
        const span = Math.max(80, w.end_ms - w.time_ms);
        const pct = Math.min(100, Math.max(0, ((ms - w.time_ms) / span) * 100));
        const lit = pct > 0 && pct < 100;
        el.style.transform = lit ? 'translateY(-1.5px)' : '';
        el.style.backgroundImage = `linear-gradient(90deg, var(--bragi-ink-primary) ${pct}%, var(--bragi-ink-muted) ${pct}%)`;
      }
    },
    [line],
  );

  useLayoutEffect(() => {
    wordRefs.current.length = line.words.length;
    const st = useAppStore.getState();
    const ms = basePosMs ?? (st.seekPreviewSecs ?? st.player.position_secs) * 1000;
    anchorRef.current = { posMs: ms, wallMs: performance.now() };
    applyWordStyles(ms);
  }, [basePosMs, line, videoId, applyWordStyles]);

  useEffect(() => {
    if (basePosMs !== undefined) return;
    return useAppStore.subscribe((state, prevState) => {
      const nextRaw = state.seekPreviewSecs ?? state.player.position_secs;
      const prevRaw = prevState.seekPreviewSecs ?? prevState.player.position_secs;
      if (nextRaw !== prevRaw) {
        const ms = nextRaw * 1000;
        anchorRef.current = { posMs: ms, wallMs: performance.now() };
        applyWordStyles(ms);
      }
    });
  }, [basePosMs, applyWordStyles]);

  useEffect(() => {
    if (!effectivePlaying) return;
    anchorRef.current.wallMs = performance.now();
    let rafId = 0;
    const step = () => {
      const elapsed = Math.min(250, Math.max(0, performance.now() - anchorRef.current.wallMs));
      applyWordStyles(anchorRef.current.posMs + elapsed);
      rafId = requestAnimationFrame(step);
    };
    rafId = requestAnimationFrame(step);
    return () => cancelAnimationFrame(rafId);
  }, [effectivePlaying, applyWordStyles]);

  return (
    <LyricActive className="flex flex-wrap gap-x-[0.28em] gap-y-1">
      {line.words.map((w, i) => (
        <span
          key={`${w.time_ms}-${i}`}
          ref={(el) => {
            wordRefs.current[i] = el;
          }}
          className="karaoke-line-fill transition-transform duration-150 ease-[var(--ease-out)]"
        >
          {w.word}
        </span>
      ))}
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
