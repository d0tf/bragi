import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  SkipBack,
  SkipForward,
  Shuffle,
  Repeat,
  Repeat1,
  MicVocal,
  Music,
  Heart,
  Share2,
  Play,
  Pause,
} from 'lucide-react';
import {
  Badge,
  Button,
  Heading,
  IconButton,
  Lyric,
  MediaCover,
  Mono,
  PlayButton,
  Text,
} from '@/components/ui';
import { AsciiField } from '@/components/ui/AsciiField';
import { gsap, prefersReducedMotion, useGSAP } from '@/lib/motion';
import { buildCleanTrackShareUrl } from '@/lib/share';
import {
  cleanArtistName,
  formatTime,
  trackThumbnailFallbackUrl,
  upgradeArtworkUrl,
} from '@/lib/tauri';
import { useSeekScrubber } from '@/lib/useSeekScrubber';
import { useAppStore, type StageMode } from '@/stores/appStore';
import type { LyricsProviderId } from '@/types/bragi';
import { AmbientBackdrop } from './lyrics/AmbientBackdrop';
import { InstrumentalDots, KaraokeLineText } from './lyrics/KaraokeLine';
import { LyricsToolbar } from './lyrics/LyricsToolbar';

/**
 * Full-stage Now Playing & Karaoke Lyrics overlay (DESIGN.md v2).
 * - Single persistent DOM layout with symmetrical GSAP crossfades between `cover` and `lyrics`.
 * - Ambient Music Video stays mounted and playing continuously across mode switches:
 *   full-stage in Cover mode, strictly fitted inside the right Lyrics section in Lyrics mode.
 * - Strictly 2 lyrics providers (LRCLIB & YouTube Music), neutral source/view switchers.
 */
export function LyricsStage() {
  const open = useAppStore((s) => s.lyricsOpen);
  const hasTrack = useAppStore((s) => Boolean(s.player.current_track));
  const [isRendered, setIsRendered] = useState(open && hasTrack);

  useLayoutEffect(() => {
    if (open && hasTrack) {
      setIsRendered(true);
    } else if (!hasTrack) {
      setIsRendered(false);
    }
  }, [open, hasTrack]);

  const handleExited = useCallback(() => {
    setIsRendered(false);
  }, []);

  const shouldRender = isRendered || (open && hasTrack);
  if (!shouldRender) return null;

  return <LyricsStageContent open={open} onExited={handleExited} />;
}

function LyricsStageContent({ open, onExited }: { open: boolean; onExited: () => void }) {
  const stageMode = useAppStore((s) => s.stageMode);
  const queueOpen = useAppStore((s) => s.queueOpen);
  const setOpen = useAppStore((s) => s.setLyricsOpen);
  const openStage = useAppStore((s) => s.openStage);
  const openArtist = useAppStore((s) => s.openArtist);
  const player = useAppStore((s) => s.player);
  const config = useAppStore((s) => s.config);
  const libraryData = useAppStore((s) => s.libraryData);
  const lyrics = useAppStore((s) => s.lyrics);
  const lyricsLoading = useAppStore((s) => s.lyricsLoading);
  const loadLyrics = useAppStore((s) => s.loadLyrics);
  const copyShareLink = useAppStore((s) => s.copyShareLink);
  const updateConfig = useAppStore((s) => s.updateConfig);
  const seekTo = useAppStore((s) => s.seekTo);
  const seekPreviewSecs = useAppStore((s) => s.seekPreviewSecs);
  const setSeekPreviewSecs = useAppStore((s) => s.setSeekPreviewSecs);
  const togglePlayPause = useAppStore((s) => s.togglePlayPause);
  const toggleLikeTrack = useAppStore((s) => s.toggleLikeTrack);
  const toggleShuffle = useAppStore((s) => s.toggleShuffle);
  const cycleRepeat = useAppStore((s) => s.cycleRepeat);
  const playNext = useAppStore((s) => s.playNext);
  const playPrev = useAppStore((s) => s.playPrev);

  const stageRef = useRef<HTMLDivElement>(null);
  const leftPanelBgRef = useRef<HTMLDivElement>(null);
  const asciiWrapRef = useRef<HTMLDivElement>(null);
  const infoInnerRef = useRef<HTMLDivElement>(null);
  const lyricsPaneRef = useRef<HTMLDivElement>(null);
  const scrollContainerRef = useRef<HTMLDivElement>(null);
  const lineRefs = useRef<Map<number, HTMLButtonElement>>(new Map());
  const prevStageModeRef = useRef<StageMode | null>(null);
  const prevOpenRef = useRef(false);
  const modeSwitchSeqRef = useRef(0);

  const [userScrolled, setUserScrolled] = useState(false);
  const [selectedProvider, setSelectedProvider] = useState<LyricsProviderId | null>(null);
  const [reducedMotion, setReducedMotion] = useState(() => prefersReducedMotion());

  const { rangeProps: seekRangeProps } = useSeekScrubber({ seekTo, setSeekPreviewSecs });

  const track = player.current_track;
  const showTimeCodes = config?.synced_lyrics.show_time_codes ?? false;
  const ambientEnabled = config?.synced_lyrics.ambient_backdrop ?? false;
  const showRomanization = config?.synced_lyrics.show_romanization ?? true;

  const highResCover = useMemo(
    () => upgradeArtworkUrl(track?.thumbnail_url, 1200),
    [track?.thumbnail_url],
  );

  const hasRomanization = useMemo(
    () =>
      Boolean(
        lyrics?.lines.some((l) => Boolean(l.romanized?.trim())) ||
          lyrics?.romanized_plain_text?.trim(),
      ),
    [lyrics],
  );

  useEffect(() => {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return;
    const mq = window.matchMedia('(prefers-reduced-motion: reduce)');
    setReducedMotion(mq.matches);
    const onChange = (e: MediaQueryListEvent) => setReducedMotion(e.matches);
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, []);

  const handleStageModeSwitch = (nextMode: StageMode) => {
    if (nextMode === stageMode) return;
    const seq = ++modeSwitchSeqRef.current;

    const reduce = reducedMotion || prefersReducedMotion();
    if (reduce) {
      openStage(nextMode);
      return;
    }

    // Begin fading the fixed 400/440px left panel veil immediately on click
    if (leftPanelBgRef.current) {
      gsap.to(leftPanelBgRef.current, {
        autoAlpha: nextMode === 'lyrics' && !queueOpen ? 1 : 0,
        duration: 0.26,
        ease: 'power2.inOut',
        overwrite: 'auto',
      });
    }

    const outgoing = [
      infoInnerRef.current,
      asciiWrapRef.current,
      stageMode === 'lyrics' ? lyricsPaneRef.current : null,
    ].filter(Boolean) as HTMLElement[];

    if (outgoing.length === 0) {
      openStage(nextMode);
      return;
    }

    gsap.to(outgoing, {
      opacity: 0,
      duration: 0.11,
      ease: 'power2.in',
      overwrite: 'auto',
      onComplete: () => {
        if (modeSwitchSeqRef.current !== seq) return;
        openStage(nextMode);
      },
    });
  };

  // Symmetric Show & Close stage animation (replaces instant unmount on close)
  useGSAP(
    () => {
      if (!stageRef.current) return;
      const el = stageRef.current;
      const reduce = reducedMotion || prefersReducedMotion();

      if (open && !prevOpenRef.current) {
        if (reduce) {
          gsap.set(el, { opacity: 1, y: 0, scale: 1 });
        } else {
          gsap.fromTo(
            el,
            { opacity: 0, y: 22, scale: 0.985 },
            {
              opacity: 1,
              y: 0,
              scale: 1,
              duration: 0.28,
              ease: 'power3.out',
              overwrite: 'auto',
              clearProps: 'transform',
            },
          );
        }
      } else if (!open && prevOpenRef.current) {
        modeSwitchSeqRef.current += 1;
        if (reduce) {
          onExited();
        } else {
          gsap.to(el, {
            opacity: 0,
            y: 18,
            scale: 0.985,
            duration: 0.22,
            ease: 'power2.in',
            overwrite: 'auto',
            onComplete: () => {
              if (!useAppStore.getState().lyricsOpen) {
                onExited();
              }
            },
          });
        }
      }

      prevOpenRef.current = open;
    },
    { dependencies: [open, reducedMotion, onExited], scope: stageRef },
  );

  // Crisp symmetrical fade between Cover and Lyrics (zero lateral drag, continuous stationary <video>)
  useGSAP(
    () => {
      if (!open) return;

      const reduce = reducedMotion || prefersReducedMotion();
      const isModeSwitch =
        prevStageModeRef.current !== null && prevStageModeRef.current !== stageMode;
      const targetLeftPanelAlpha = stageMode === 'lyrics' && !queueOpen ? 1 : 0;

      if (leftPanelBgRef.current) {
        if (isModeSwitch && !reduce) {
          gsap.to(leftPanelBgRef.current, {
            autoAlpha: targetLeftPanelAlpha,
            duration: 0.24,
            ease: 'power2.out',
            overwrite: 'auto',
          });
        } else {
          gsap.set(leftPanelBgRef.current, { autoAlpha: targetLeftPanelAlpha });
        }
      }

      if (infoInnerRef.current) {
        if (isModeSwitch && !reduce) {
          gsap.fromTo(
            infoInnerRef.current,
            { opacity: 0, scale: 0.985 },
            {
              opacity: 1,
              scale: 1,
              duration: 0.22,
              ease: 'power2.out',
              overwrite: 'auto',
              clearProps: 'transform',
            },
          );
        } else {
          gsap.set(infoInnerRef.current, { opacity: 1, scale: 1, clearProps: 'transform' });
        }
      }

      if (asciiWrapRef.current) {
        if (isModeSwitch && !reduce) {
          gsap.fromTo(
            asciiWrapRef.current,
            { opacity: 0 },
            {
              opacity: 1,
              duration: 0.24,
              ease: 'power2.out',
              overwrite: 'auto',
            },
          );
        } else {
          gsap.set(asciiWrapRef.current, { opacity: 1 });
        }
      }

      if (lyricsPaneRef.current) {
        if (stageMode === 'lyrics') {
          if (isModeSwitch && !reduce) {
            gsap.fromTo(
              lyricsPaneRef.current,
              { autoAlpha: 0, y: 6 },
              {
                autoAlpha: 1,
                y: 0,
                duration: 0.24,
                ease: 'power2.out',
                overwrite: 'auto',
                clearProps: 'transform',
              },
            );
          } else {
            gsap.set(lyricsPaneRef.current, { autoAlpha: 1, y: 0, clearProps: 'transform' });
          }
        } else {
          gsap.set(lyricsPaneRef.current, { autoAlpha: 0, y: 0 });
        }
      }

      prevStageModeRef.current = stageMode;
    },
    { dependencies: [open, stageMode, queueOpen, reducedMotion], scope: stageRef },
  );

  const toggleAmbientBackdrop = () => {
    if (!config) return;
    const next = structuredClone(config);
    next.synced_lyrics.ambient_backdrop = !ambientEnabled;
    void updateConfig(next);
  };

  const toggleRomanization = () => {
    if (!config) return;
    const next = structuredClone(config);
    next.synced_lyrics.show_romanization = !showRomanization;
    void updateConfig(next);
  };

  const isLiked = useMemo(() => {
    if (!track || !libraryData) return false;
    return libraryData.liked_tracks.some((t) => t.video_id === track.video_id);
  }, [track, libraryData]);

  const hasWordSync = useMemo(
    () => Boolean(lyrics?.synced && lyrics.lines.some((l) => l.words.length > 0)),
    [lyrics],
  );

  const currentMs = (seekPreviewSecs ?? player.position_secs) * 1000;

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
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, stageMode, track?.video_id, lyrics]);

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

  if (!track) return null;

  const isCover = stageMode === 'cover';
  const showTrackProfile = isCover || !queueOpen;
  const rawDuration = Math.max(player.duration_secs, track.duration_secs ?? 0);
  const hasDuration = rawDuration > 0.5;
  const duration = hasDuration ? rawDuration : 0;
  const currentPos = hasDuration
    ? Math.min(duration, Math.max(0, seekPreviewSecs ?? player.position_secs))
    : Math.max(0, seekPreviewSecs ?? player.position_secs);
  const progressPct = hasDuration ? Math.min(100, Math.max(0, (currentPos / duration) * 100)) : 0;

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

  const plainLines = lyrics?.plain_text ? lyrics.plain_text.split(/\r?\n/) : [];
  const plainRomanizedLines = lyrics?.romanized_plain_text
    ? lyrics.romanized_plain_text.split(/\r?\n/)
    : [];

  return (
    <div
      ref={stageRef}
      role="dialog"
      aria-modal="true"
      aria-label={isCover ? 'Now playing cover stage' : 'Lyrics stage'}
      className={`fixed top-12 bottom-20 z-30 bg-bg-canvas overflow-hidden flex ${
        queueOpen ? 'left-0 right-[360px]' : 'inset-x-0'
      } ${open ? '' : 'pointer-events-none'}`}
    >
      {/* Persistent Stationary Ambient Music Video Backdrop:
          Stays mounted & playing uninterrupted across Cover <-> Lyrics fades */}
      <AmbientBackdrop
        open={open}
        isCover={isCover}
        ambientEnabled={ambientEnabled}
        reducedMotion={reducedMotion}
        highResCover={highResCover}
        track={track}
        isPlaying={player.is_playing}
        positionSecs={player.position_secs}
      />

      {/* Fixed-width Left Lyrics Panel Veil: fades cleanly 0 <-> 1 over left 400/440px
          so ambient MV shines strictly in the right Lyrics section without stretching to full-width */}
      <div
        ref={leftPanelBgRef}
        aria-hidden="true"
        className="pointer-events-none absolute inset-y-0 left-0 w-[400px] lg:w-[440px] z-[1] bg-bg-canvas border-r border-hairline opacity-0"
      />

      {/* Top-right tools: Cover | Lyrics · Video backdrop · Lyrics source & Romaji · Close */}
      <LyricsToolbar
        stageMode={stageMode}
        isCover={isCover}
        ambientEnabled={ambientEnabled}
        lyricsProvider={lyrics?.provider ?? null}
        selectedProvider={selectedProvider}
        hasRomanization={hasRomanization}
        showRomanization={showRomanization}
        lyricsLoading={lyricsLoading}
        onStageModeSwitch={handleStageModeSwitch}
        onToggleAmbient={toggleAmbientBackdrop}
        onSelectProvider={(pid) => {
          setSelectedProvider(pid);
          void loadLyrics(pid);
        }}
        onToggleRomanization={toggleRomanization}
        onReloadLyrics={() => void loadLyrics(selectedProvider ?? lyrics?.provider ?? null)}
        onClose={() => setOpen(false)}
      />

      {/* Track Info Column (hidden in Lyrics mode while QueueDrawer is open so Lyrics + Queue breathe cleanly) */}
      <div
        aria-hidden={!showTrackProfile}
        className={`relative z-10 shrink-0 flex flex-col items-center justify-center overflow-hidden ${
          !showTrackProfile
            ? 'w-0 p-0 pointer-events-none opacity-0'
            : isCover
              ? 'w-full p-10'
              : 'w-[400px] lg:w-[440px] p-10'
        }`}
      >
        <div
          ref={asciiWrapRef}
          className="absolute inset-x-0 bottom-0 h-[155px] overflow-hidden pointer-events-none z-0"
        >
          <AsciiField mode="wave" mask="bottom" />
        </div>

        <div
          ref={infoInnerRef}
          className={`relative z-10 w-full flex flex-col items-center ${
            isCover ? 'max-w-[380px] space-y-6' : 'max-w-[320px] space-y-5'
          }`}
        >
          <button
            type="button"
            aria-label={player.is_playing ? 'Pause' : 'Play'}
            title={player.is_playing ? 'Pause' : 'Play'}
            onClick={() => void togglePlayPause()}
            className={`group relative block w-full ${isCover ? 'max-w-[360px]' : 'max-w-[320px]'} rounded-xl cursor-pointer bragi-pressable focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-accent`}
          >
            <MediaCover
              src={highResCover}
              fallbackSrc={[track.thumbnail_url, trackThumbnailFallbackUrl(track.video_id)]}
              alt={track.title}
              iconSize={isCover ? 64 : 48}
              loading="eager"
              className="w-full aspect-square rounded-xl bragi-floating"
            />
            <span
              aria-hidden="true"
              className={`pointer-events-none absolute inset-0 rounded-xl flex items-center justify-center transition-opacity duration-200 ${
                player.is_playing
                  ? 'bg-bg-deep/30 opacity-0 group-hover:opacity-100'
                  : 'bg-bg-deep/40 opacity-100'
              }`}
            >
              <span className="h-14 w-14 rounded-full bg-bg-card/85 text-ink-primary bragi-floating flex items-center justify-center backdrop-blur-sm">
                {player.is_playing ? (
                  <Pause size={24} fill="currentColor" strokeWidth={0} />
                ) : (
                  <Play size={24} fill="currentColor" strokeWidth={0} className="translate-x-0.5" />
                )}
              </span>
            </span>
          </button>

          <div className="w-full flex items-start justify-between gap-2.5">
            <div className="min-w-0 flex-1 space-y-1">
              <Heading level={1} className="truncate">
                {track.title}
              </Heading>
              <div className="flex items-center gap-1.5 min-w-0">
                <button
                  type="button"
                  onClick={() => void openArtist(track.artist, track.artist_id)}
                  className="text-[14px] leading-[20px] text-ink-secondary hover:text-ink-primary hover:underline truncate cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent rounded-sm"
                >
                  {cleanArtistName(track.artist) || track.artist}
                </button>
                {track.album && (
                  <Text as="span" size="md" tone="muted" truncate>
                    · {track.album}
                  </Text>
                )}
              </div>
            </div>
            <div className="flex items-center gap-1 shrink-0">
              <IconButton
                label={isLiked ? 'Remove from liked songs' : 'Add to liked songs'}
                pressed={isLiked}
                onClick={() => void toggleLikeTrack(track)}
              >
                <Heart
                  size={18}
                  fill={isLiked ? 'currentColor' : 'none'}
                  strokeWidth={isLiked ? 0 : 1.75}
                />
              </IconButton>
              <IconButton
                label="Copy link"
                onClick={() => {
                  const url = buildCleanTrackShareUrl(track.video_id);
                  if (url) void copyShareLink(url);
                }}
              >
                <Share2 size={17} strokeWidth={1.75} />
              </IconButton>
            </div>
          </div>

          {/* Seek slider */}
          <div className="space-y-1.5 w-full">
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
                {...seekRangeProps}
                className="bragi-range absolute inset-0 w-full opacity-0 cursor-pointer"
              />
            </div>
            <div className="flex items-center justify-between">
              <Mono tone="muted">{formatTime(currentPos)}</Mono>
              <Mono tone="muted">{hasDuration ? formatTime(duration) : '--:--'}</Mono>
            </div>
          </div>

          {/* Transport controls */}
          {isCover ? (
            <div className="flex items-center justify-center gap-3">
              <IconButton
                label="Shuffle"
                pressed={player.shuffle}
                onClick={() => void toggleShuffle()}
              >
                <Shuffle size={18} strokeWidth={1.75} />
              </IconButton>
              <IconButton label="Previous" variant="raised" onClick={() => void playPrev()}>
                <SkipBack size={19} strokeWidth={1.75} />
              </IconButton>
              <PlayButton
                size="md"
                playing={player.is_playing}
                loading={player.is_buffering}
                onClick={() => void togglePlayPause()}
              />
              <IconButton label="Next" variant="raised" onClick={() => void playNext()}>
                <SkipForward size={19} strokeWidth={1.75} />
              </IconButton>
              <IconButton
                label={`Repeat: ${player.repeat_mode}`}
                pressed={player.repeat_mode !== 'off'}
                onClick={() => void cycleRepeat()}
              >
                {player.repeat_mode === 'one' ? (
                  <Repeat1 size={18} strokeWidth={1.75} />
                ) : (
                  <Repeat size={18} strokeWidth={1.75} />
                )}
              </IconButton>
            </div>
          ) : (
            <div className="w-full flex items-center justify-between gap-3">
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
                <Badge variant={lyrics.synced ? 'accent' : 'neutral'}>
                  {hasWordSync
                    ? 'Word-synced'
                    : lyrics.synced
                      ? 'Line-synced'
                      : 'Plain lyrics'}
                </Badge>
              )}
            </div>
          )}
        </div>
      </div>

      {/* Right Column: Karaoke Lyrics (always mounted, seamlessly glides in/out over right-fitted MV backdrop) */}
      <div
        ref={lyricsPaneRef}
        aria-hidden={isCover}
        className={`relative z-10 flex flex-col ${
          isCover
            ? 'w-0 flex-none overflow-hidden pointer-events-none opacity-0'
            : 'flex-1 min-w-0'
        }`}
      >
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
              data-lyrics-scroll="true"
              onWheel={markManualScroll}
              onTouchMove={markManualScroll}
              onPointerDown={handleLyricsPointerDown}
              onKeyDown={handleLyricsKeyDown}
              className="lyrics-eased-mask flex-1 overflow-y-auto px-12 py-[28vh] space-y-5"
            >
              {interludeInfo && interludeInfo.afterIndex === -1 && (
                <InstrumentalDots progress={interludeInfo.progress} />
              )}

              {lyrics.lines.map((line, idx) => {
                const isActive = idx === activeIndex;
                const distance = activeIndex === -1 ? idx + 1 : Math.abs(idx - activeIndex);
                const isPast = activeIndex !== -1 && idx < activeIndex;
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
                    : isPast
                      ? Math.max(0.24, 0.44 - distance * 0.06)
                      : isNeighbor
                        ? 0.68
                        : Math.max(0.28, 0.56 - (distance - 1) * 0.08);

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
                      transform: isActive ? 'scale(1.02)' : 'scale(1)',
                      transformOrigin: 'left center',
                    }}
                    className="relative block w-full text-left transition-[transform,opacity] duration-250 ease-[var(--ease-out)] hover:opacity-100 cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent rounded-md py-1.5"
                  >
                    <span
                      aria-hidden="true"
                      className={`pointer-events-none absolute -left-5 top-2.5 bottom-2.5 w-[3px] rounded-full bg-accent transition-[opacity,transform] duration-250 ease-[var(--ease-out)] ${
                        isActive ? 'opacity-100 scale-y-100' : 'opacity-0 scale-y-50'
                      }`}
                    />
                    <div className="flex items-baseline gap-4">
                      {showTimeCodes && (
                        <Mono tone="muted" className="shrink-0">
                          {formatTime(line.time_ms / 1000)}
                        </Mono>
                      )}
                      <div className="min-w-0 flex-1">
                        <KaraokeLineText
                          line={line}
                          isActive={isActive}
                          isNeighbor={isNeighbor}
                          isPast={isPast}
                          currentMs={currentMs}
                          isPlaying={open && stageMode === 'lyrics' && player.is_playing && seekPreviewSecs === null}
                          videoId={track.video_id}
                        />
                        {showRomanization &&
                          line.romanized &&
                          line.romanized.trim() !== line.text.trim() && (
                            <Text
                              as="div"
                              size={isActive ? 'lg' : 'md'}
                              weight={isActive ? 'medium' : 'normal'}
                              tone={isActive ? 'secondary' : 'muted'}
                              className={isActive ? 'mt-1.5' : 'mt-1'}
                            >
                              {line.romanized}
                            </Text>
                          )}
                      </div>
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
                  Back to live line
                </Button>
              </div>
            )}
          </>
        ) : (
          <div className="lyrics-eased-mask flex-1 overflow-y-auto px-12 py-20 space-y-3">
            {plainLines.map((line, idx) =>
              line.trim() === '' ? (
                <div key={idx} className="h-4" aria-hidden="true" />
              ) : (
                <div key={idx}>
                  <Lyric tone="primary">{line}</Lyric>
                  {showRomanization &&
                    plainRomanizedLines[idx]?.trim() &&
                    plainRomanizedLines[idx].trim() !== line.trim() && (
                      <Text as="div" size="md" tone="secondary" className="mt-0.5">
                        {plainRomanizedLines[idx]}
                      </Text>
                    )}
                </div>
              ),
            )}
          </div>
        )}
      </div>
    </div>
  );
}
