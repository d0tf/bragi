import { useCallback, useEffect, useRef, useState } from 'react';
import { prefersReducedMotion } from '@/lib/motion';
import type { StageMode } from '@/stores/appStore';
import type { LyricsResult } from '@/types/bragi';

export interface UseLyricsAutoScrollOptions {
  open: boolean;
  stageMode: StageMode;
  queueOpen: boolean;
  videoId: string | undefined;
  lyrics: LyricsResult | null;
  activeIndex: number;
}

export function useLyricsAutoScroll({
  open,
  stageMode,
  queueOpen,
  videoId,
  lyrics,
  activeIndex,
}: UseLyricsAutoScrollOptions) {
  const scrollContainerRef = useRef<HTMLDivElement>(null);
  const lineRefs = useRef<Map<number, HTMLButtonElement>>(new Map());
  const [userScrolled, setUserScrolled] = useState(false);

  const scrollToActive = useCallback(
    (smooth = true) => {
      const container = scrollContainerRef.current;
      const el = lineRefs.current.get(activeIndex);
      if (!container || !el || container.clientHeight === 0) return;
      const targetTop = el.offsetTop - container.clientHeight * 0.36 + el.clientHeight * 0.5;
      container.scrollTo({
        top: Math.max(0, targetTop),
        behavior: smooth && !prefersReducedMotion() ? 'smooth' : 'auto',
      });
    },
    [activeIndex],
  );

  // Instant snap to live line whenever opening Lyrics, switching Cover -> Lyrics, or when lyrics arrive
  // biome-ignore lint/correctness/useExhaustiveDependencies: snap only on stage/track/lyrics changes; line progression is handled separately below
  useEffect(() => {
    if (!open || stageMode !== 'lyrics') return;
    setUserScrolled(false);
    if (activeIndex < 0) return;
    let raf2 = 0;
    const raf1 = requestAnimationFrame(() => {
      raf2 = requestAnimationFrame(() => {
        scrollToActive(false);
      });
    });
    return () => {
      cancelAnimationFrame(raf1);
      cancelAnimationFrame(raf2);
    };
  }, [open, stageMode, videoId, lyrics]);

  // Keep active line centered when toggling Queue while synced
  useEffect(() => {
    if (!open || stageMode !== 'lyrics' || userScrolled || activeIndex < 0) return;
    const raf = requestAnimationFrame(() => scrollToActive(false));
    return () => cancelAnimationFrame(raf);
  }, [queueOpen, open, stageMode, userScrolled, activeIndex, scrollToActive]);

  // Smoothly follow line progression while user hasn't manually scrolled away
  useEffect(() => {
    if (!open || stageMode !== 'lyrics' || userScrolled || activeIndex < 0) return;
    scrollToActive(true);
  }, [open, stageMode, activeIndex, userScrolled, scrollToActive]);

  // Reset manual scroll lock on track change
  useEffect(() => {
    setUserScrolled(false);
  }, [videoId]);

  const markManualScroll = () => {
    if (lyrics?.synced && !userScrolled) {
      setUserScrolled(true);
    }
  };

  const handleLyricsPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    // Only treat clicks inside the scrollbar gutter as manual scroll drag intent.
    const rect = e.currentTarget.getBoundingClientRect();
    if (e.clientX >= rect.right - 20) {
      markManualScroll();
    }
  };

  const handleLyricsKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (
      e.key === 'ArrowUp' ||
      e.key === 'ArrowDown' ||
      e.key === 'PageUp' ||
      e.key === 'PageDown' ||
      e.key === 'Home' ||
      e.key === 'End'
    ) {
      markManualScroll();
    }
  };

  return {
    scrollContainerRef,
    lineRefs,
    userScrolled,
    setUserScrolled,
    scrollToActive,
    markManualScroll,
    handleLyricsPointerDown,
    handleLyricsKeyDown,
  };
}
