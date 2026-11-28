import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  X,
  SkipBack,
  SkipForward,
  Shuffle,
  Repeat,
  Repeat1,
  RefreshCw,
  MicVocal,
  Music,
  Heart,
  Film,
  Languages,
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
  SegmentedControl,
  Text,
} from '@/components/ui';
import { AsciiField } from '@/components/ui/AsciiField';
import { gsap, prefersReducedMotion, useGSAP } from '@/lib/motion';
import {
  bragiApi,
  buildAmbientVideoUrl,
  cleanArtistName,
  formatTime,
  upgradeArtworkUrl,
} from '@/lib/tauri';
import { useAppStore, type StageMode } from '@/stores/appStore';
import type { AmbientVideoInfo, LyricLine, LyricsProviderId } from '@/types/bragi';

/**
 * Full-stage Now Playing & Karaoke Lyrics overlay (DESIGN.md v2).
 * - Single persistent DOM layout with GSAP Flip morphing seamlessly between `cover` and `lyrics`.
 * - Ambient Music Video stays mounted and playing continuously across mode switches:
 *   full-stage in Cover mode, strictly fitted inside the right Lyrics section in Lyrics mode.
 * - Strictly 2 lyrics providers (LRCLIB & YouTube Music), neutral source/view switchers.
 */
export function LyricsStage() {
  const open = useAppStore((s) => s.lyricsOpen);
  const stageMode = useAppStore((s) => s.stageMode);
  const setOpen = useAppStore((s) => s.setLyricsOpen);
  const openStage = useAppStore((s) => s.openStage);
  const openArtist = useAppStore((s) => s.openArtist);
  const player = useAppStore((s) => s.player);
  const config = useAppStore((s) => s.config);
  const libraryData = useAppStore((s) => s.libraryData);
  const lyrics = useAppStore((s) => s.lyrics);
  const lyricsLoading = useAppStore((s) => s.lyricsLoading);
  const loadLyrics = useAppStore((s) => s.loadLyrics);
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
  const videoRef = useRef<HTMLVideoElement>(null);
  const prevStageModeRef = useRef<StageMode | null>(null);
  const prevOpenRef = useRef(false);
  const modeSwitchSeqRef = useRef(0);
  const scrubValueRef = useRef<number | null>(null);

  const [isRendered, setIsRendered] = useState(open);
  const [isScrubbing, setIsScrubbing] = useState(false);
  const [userScrolled, setUserScrolled] = useState(false);
  const [selectedProvider, setSelectedProvider] = useState<LyricsProviderId | null>(null);
  const [interpolatedMs, setInterpolatedMs] = useState(0);
  const [ambientVideo, setAmbientVideo] = useState<AmbientVideoInfo | null>(null);
  const [ambientVideoReady, setAmbientVideoReady] = useState(false);
  const [reducedMotion, setReducedMotion] = useState(() => prefersReducedMotion());
  const anchorRef = useRef<{ posMs: number; wallMs: number }>({ posMs: 0, wallMs: 0 });
  const programmaticScrollUntil = useRef(0);
  const videoReqSeq = useRef(0);
  const latestPosRef = useRef(0);
  const prevAudioPosRef = useRef(0);
  const lastVideoSeekMsRef = useRef(0);
  const initialSeekDoneRef = useRef(false);

  latestPosRef.current = player.position_secs;

  // Keep DOM mounted synchronously when opening; exit animation unmounts on completion
  if (open && player.current_track && !isRendered) {
    setIsRendered(true);
  }

  const commitScrub = useCallback(() => {
    const target = scrubValueRef.current;
    scrubValueRef.current = null;
    setIsScrubbing(false);
    if (target !== null) {
      void seekTo(target);
    } else if (useAppStore.getState().seekPreviewSecs !== null) {
      setSeekPreviewSecs(null);
    }
  }, [seekTo, setSeekPreviewSecs]);

  useEffect(() => {
    if (!isScrubbing) return;
    const onRelease = () => commitScrub();
    window.addEventListener('pointerup', onRelease);
    window.addEventListener('pointercancel', onRelease);
    window.addEventListener('blur', onRelease);
    return () => {
      window.removeEventListener('pointerup', onRelease);
      window.removeEventListener('pointercancel', onRelease);
      window.removeEventListener('blur', onRelease);
    };
  }, [isScrubbing, commitScrub]);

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
    programmaticScrollUntil.current = Date.now() + 900;

    const reduce = reducedMotion || prefersReducedMotion();
    if (reduce) {
      openStage(nextMode);
      return;
    }

    // Begin fading the fixed 400/440px left panel veil immediately on click
    if (leftPanelBgRef.current) {
      gsap.to(leftPanelBgRef.current, {
        autoAlpha: nextMode === 'lyrics' ? 1 : 0,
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
      if (!isRendered || !stageRef.current) return;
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
          setIsRendered(false);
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
                setIsRendered(false);
              }
            },
          });
        }
      }

      prevOpenRef.current = open;
    },
    { dependencies: [open, isRendered, reducedMotion], scope: stageRef },
  );

  // Crisp symmetrical fade between Cover and Lyrics (zero lateral drag, continuous stationary <video>)
  useGSAP(
    () => {
      if (!isRendered) {
        prevStageModeRef.current = null;
        return;
      }
      if (!open) return;

      const reduce = reducedMotion || prefersReducedMotion();
      const isModeSwitch =
        prevStageModeRef.current !== null && prevStageModeRef.current !== stageMode;
      const targetLeftPanelAlpha = stageMode === 'lyrics' ? 1 : 0;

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
    { dependencies: [open, isRendered, stageMode, reducedMotion], scope: stageRef },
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

  // Resolve lightweight muted ambient music video while stage is rendered & backdrop toggle is ON
  useEffect(() => {
    const seq = ++videoReqSeq.current;
    initialSeekDoneRef.current = false;
    lastVideoSeekMsRef.current = 0;
    setAmbientVideoReady(false);

    if (!isRendered || !ambientEnabled || reducedMotion || !track) {
      setAmbientVideo(null);
      return;
    }

    setAmbientVideo(null);
    void bragiApi
      .resolveAmbientVideo(track.video_id, track.title, track.artist)
      .then((info) => {
        if (videoReqSeq.current !== seq) return;
        setAmbientVideo(info);
      })
      .catch(() => {
        if (videoReqSeq.current !== seq) return;
        setAmbientVideo(null);
      });
  }, [isRendered, ambientEnabled, reducedMotion, track?.video_id, track?.title, track?.artist]);

  // Smooth 3-zone A/V sync controller:
  // - Deadzone (<= 0.25s): 1.0x locked
  // - Soft glide (0.25s–2.5s): gentle playbackRate nudge (0.88x–1.14x) with zero seek stutter
  // - Hard jump (> 2.5s): guarded by !vid.seeking + 1500ms cooldown (bypassed on explicit user seek)
  useEffect(() => {
    const vid = videoRef.current;
    const prevPos = prevAudioPosRef.current;
    prevAudioPosRef.current = player.position_secs;

    if (!vid || !ambientVideo || !ambientVideoReady || !open) return;

    if (player.is_playing) {
      if (vid.paused) {
        void vid.play().catch(() => {});
      }
    } else if (!vid.paused) {
      vid.pause();
    }

    if (!Number.isFinite(vid.duration) || vid.duration <= 1) return;

    const targetTime = player.position_secs % vid.duration;
    const rawDrift = targetTime - vid.currentTime;
    const drift =
      Math.abs(rawDrift) > vid.duration * 0.5
        ? rawDrift - Math.sign(rawDrift) * vid.duration
        : rawDrift;
    const absDrift = Math.abs(drift);
    const now = performance.now();
    const userJumpedAudio = Math.abs(player.position_secs - prevPos) > 2.0;

    if (!player.is_playing) {
      if (vid.playbackRate !== 1) vid.playbackRate = 1;
      if (!vid.seeking && absDrift > 0.35 && (userJumpedAudio || now - lastVideoSeekMsRef.current > 350)) {
        lastVideoSeekMsRef.current = now;
        try {
          vid.currentTime = targetTime;
        } catch {
          // ignore while seeking buffer
        }
      }
      return;
    }

    // Never abort an in-flight HTTP Range seek
    if (vid.seeking) return;

    const canHardSeek = userJumpedAudio || now - lastVideoSeekMsRef.current > 1500;
    if (absDrift > 2.5 && canHardSeek) {
      if (vid.playbackRate !== 1) vid.playbackRate = 1;
      lastVideoSeekMsRef.current = now;
      try {
        vid.currentTime = targetTime;
      } catch {
        // ignore while seeking buffer
      }
    } else if (absDrift > 0.25 && absDrift <= 2.5) {
      const rate = Math.max(0.88, Math.min(1.14, 1 + drift * 0.16));
      if (Math.abs(vid.playbackRate - rate) > 0.015) {
        vid.playbackRate = rate;
      }
    } else if (vid.playbackRate !== 1) {
      vid.playbackRate = 1;
    }
  }, [ambientVideo, ambientVideoReady, open, player.is_playing, player.position_secs]);

  const isLiked = useMemo(() => {
    if (!track || !libraryData) return false;
    return libraryData.liked_tracks.some((t) => t.video_id === track.video_id);
  }, [track, libraryData]);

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
    if (!open || stageMode !== 'lyrics' || !player.is_playing || !hasWordSync) return;
    let rafId = 0;
    const step = () => {
      const elapsed = Math.min(250, Math.max(0, performance.now() - anchorRef.current.wallMs));
      setInterpolatedMs(anchorRef.current.posMs + elapsed);
      rafId = requestAnimationFrame(step);
    };
    rafId = requestAnimationFrame(step);
    return () => cancelAnimationFrame(rafId);
  }, [open, stageMode, player.is_playing, hasWordSync]);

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
      programmaticScrollUntil.current = Date.now() + (smooth ? 900 : 450);
      container.scrollTo({
        top: Math.max(0, targetTop),
        behavior: smooth ? 'smooth' : 'auto',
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

  if (!isRendered || !track) return null;

  const isCover = stageMode === 'cover';
  const rawDuration = Math.max(player.duration_secs, track.duration_secs ?? 0);
  const hasDuration = rawDuration > 0.5;
  const duration = hasDuration ? rawDuration : 0;
  const currentPos = hasDuration
    ? Math.min(duration, Math.max(0, seekPreviewSecs ?? player.position_secs))
    : Math.max(0, seekPreviewSecs ?? player.position_secs);
  const progressPct = hasDuration ? Math.min(100, Math.max(0, (currentPos / duration) * 100)) : 0;

  const handleManualScroll = () => {
    if (Date.now() < programmaticScrollUntil.current) return;
    if (lyrics?.synced) setUserScrolled(true);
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
      className={`fixed inset-x-0 top-12 bottom-20 z-30 bg-bg-canvas overflow-hidden flex ${
        open ? '' : 'pointer-events-none'
      }`}
    >
      {/* Persistent Stationary Ambient Music Video Backdrop:
          Stays mounted & playing uninterrupted across Cover <-> Lyrics fades */}
      <div
        aria-hidden="true"
        className="pointer-events-none absolute inset-0 z-0 overflow-hidden"
      >
        {ambientEnabled && (
          <>
            {highResCover && (
              <img
                src={highResCover}
                alt=""
                className={`absolute inset-0 w-full h-full object-cover scale-110 blur-3xl transition-opacity duration-500 ${
                  isCover ? 'bragi-stage-art-glow' : 'bragi-stage-art-glow-lyrics'
                }`}
              />
            )}

            {ambientVideo && !reducedMotion && (
              <video
                key={ambientVideo.key}
                ref={videoRef}
                src={buildAmbientVideoUrl(ambientVideo.key)}
                muted
                playsInline
                loop
                preload="auto"
                onLoadedMetadata={(e) => {
                  const el = e.currentTarget;
                  if (!initialSeekDoneRef.current && Number.isFinite(el.duration) && el.duration > 1) {
                    initialSeekDoneRef.current = true;
                    lastVideoSeekMsRef.current = performance.now();
                    try {
                      el.currentTime = latestPosRef.current % el.duration;
                    } catch {
                      // ignore seek init errors
                    }
                  }
                }}
                onCanPlay={(e) => {
                  const el = e.currentTarget;
                  if (player.is_playing && el.paused) {
                    void el.play().catch(() => {});
                  }
                  if (!ambientVideoReady) {
                    setAmbientVideoReady(true);
                  }
                }}
                onError={() => {
                  setAmbientVideoReady(false);
                  setAmbientVideo(null);
                }}
                className={`absolute inset-0 w-full h-full object-cover scale-105 transform-gpu transition-opacity duration-500 ${
                  isCover ? 'blur-[1.5px]' : 'blur-[3px]'
                } ${
                  ambientVideoReady
                    ? isCover
                      ? 'bragi-stage-video'
                      : 'bragi-stage-video-lyrics'
                    : 'opacity-0'
                }`}
              />
            )}

            <div
              className={`absolute inset-0 transition-opacity duration-300 ${
                isCover ? 'bragi-stage-veil' : 'bragi-stage-lyrics-veil'
              }`}
            />
          </>
        )}
      </div>

      {/* Fixed-width Left Lyrics Panel Veil: fades cleanly 0 <-> 1 over left 400/440px
          so ambient MV shines strictly in the right Lyrics section without stretching to full-width */}
      <div
        ref={leftPanelBgRef}
        aria-hidden="true"
        className="pointer-events-none absolute inset-y-0 left-0 w-[400px] lg:w-[440px] z-[1] bg-bg-canvas border-r border-hairline opacity-0"
      />

      {/* Top-right tools: Cover | Lyrics · Video backdrop · Lyrics source & Romaji · Close */}
      <div className="absolute top-4 right-5 z-20 flex items-center gap-2">
        <SegmentedControl
          ariaLabel="Stage view"
          value={stageMode}
          options={[
            { value: 'cover', label: 'Cover' },
            { value: 'lyrics', label: 'Lyrics' },
          ]}
          onChange={handleStageModeSwitch}
        />

        <IconButton
          label={ambientEnabled ? 'Disable ambient music video' : 'Enable ambient music video'}
          variant="raised"
          pressed={ambientEnabled}
          onClick={toggleAmbientBackdrop}
        >
          <Film size={15} strokeWidth={1.75} />
        </IconButton>

        {!isCover && (
          <>
            <SegmentedControl
              ariaLabel="Lyrics source"
              value={lyrics?.provider ?? selectedProvider}
              options={[
                { value: 'lrclib' as LyricsProviderId, label: 'LRCLIB' },
                { value: 'ytmusic' as LyricsProviderId, label: 'YouTube Music' },
              ]}
              onChange={(pid) => {
                setSelectedProvider(pid);
                void loadLyrics(pid);
              }}
            />

            {hasRomanization && (
              <button
                type="button"
                aria-pressed={showRomanization}
                onClick={toggleRomanization}
                className={`bragi-pressable inline-flex items-center justify-center gap-1.5 h-9 px-3 rounded-md text-[12px] leading-none font-medium whitespace-nowrap cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent ${
                  showRomanization
                    ? 'bg-bg-hover text-ink-primary bragi-inset-strong'
                    : 'bg-bg-card text-ink-secondary bragi-surface hover:text-ink-primary'
                }`}
              >
                <Languages size={14} strokeWidth={1.75} />
                <span>Romaji</span>
              </button>
            )}

            <IconButton
              label="Reload lyrics"
              variant="raised"
              onClick={() => void loadLyrics(selectedProvider ?? lyrics?.provider ?? null)}
            >
              <RefreshCw
                size={15}
                strokeWidth={1.75}
                className={lyricsLoading ? 'animate-spin' : ''}
              />
            </IconButton>
          </>
        )}

        <IconButton
          label={isCover ? 'Close now playing' : 'Close lyrics'}
          variant="raised"
          onClick={() => setOpen(false)}
        >
          <X size={16} strokeWidth={1.75} />
        </IconButton>
      </div>

      {/* Track Info Column */}
      <div
        className={`relative z-10 shrink-0 flex flex-col items-center justify-center p-10 overflow-hidden ${
          isCover ? 'w-full' : 'w-[400px] lg:w-[440px]'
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
          <div className={`w-full ${isCover ? 'max-w-[360px]' : 'max-w-[320px]'}`}>
            <MediaCover
              src={highResCover}
              fallbackSrc={track.thumbnail_url}
              alt={track.title}
              iconSize={isCover ? 64 : 48}
              loading="eager"
              className="w-full aspect-square rounded-xl bragi-floating"
            />
          </div>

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
                onPointerDown={() => setIsScrubbing(true)}
                onChange={(e) => {
                  const v = Number(e.target.value);
                  scrubValueRef.current = v;
                  setIsScrubbing(true);
                  setSeekPreviewSecs(v);
                }}
                onPointerUp={() => commitScrub()}
                onPointerCancel={() => commitScrub()}
                onKeyUp={(e) => {
                  const v = Number((e.target as HTMLInputElement).value);
                  scrubValueRef.current = v;
                  commitScrub();
                }}
                onBlur={() => {
                  if (scrubValueRef.current !== null) commitScrub();
                }}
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
                      transform: isActive
                        ? 'translateX(6px) scale(1.02)'
                        : 'translateX(0) scale(1)',
                      transformOrigin: 'left center',
                    }}
                    className={`relative block w-full text-left transition-[transform,opacity] duration-250 ease-[var(--ease-out)] hover:opacity-100 cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent rounded-md py-1.5 pl-4 ${
                      isActive
                        ? 'before:content-[""] before:absolute before:left-0 before:top-2 before:bottom-2 before:w-[3px] before:rounded-full before:bg-accent'
                        : ''
                    }`}
                  >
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

function KaraokeLineText({
  line,
  isActive,
  isNeighbor,
  isPast,
  currentMs,
}: {
  line: LyricLine;
  isActive: boolean;
  isNeighbor: boolean;
  isPast: boolean;
  currentMs: number;
}) {
  if (isActive && line.words.length > 0) {
    return (
      <LyricActive className="flex flex-wrap gap-x-[0.28em] gap-y-1">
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
      </LyricActive>
    );
  }

  if (isActive) {
    return <LyricActive>{line.text}</LyricActive>;
  }

  return <Lyric tone={isPast ? 'muted' : isNeighbor ? 'secondary' : 'muted'}>{line.text}</Lyric>;
}

function InstrumentalDots({ progress }: { progress: number }) {
  return (
    <div className="flex items-center gap-2.5 py-2 pl-4" aria-label="Instrumental interlude">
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
