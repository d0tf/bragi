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
import {
  bragiApi,
  buildAmbientVideoUrl,
  cleanArtistName,
  formatTime,
  upgradeArtworkUrl,
} from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';
import type { AmbientVideoInfo, LyricLine, LyricsProviderId } from '@/types/bragi';

/**
 * Full-stage Now Playing & Karaoke Lyrics overlay (DESIGN.md v2).
 * - Supports both Cover-only showcase (`stageMode === 'cover'`) and two-column Lyrics (`stageMode === 'lyrics'`).
 * - Strictly 2 lyrics providers (LRCLIB & YouTube Music), neutral source/view switchers.
 * - Wave AsciiField stays clear of readable text (bottom left in lyrics mode, bottom band in cover mode).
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
  const togglePlayPause = useAppStore((s) => s.togglePlayPause);
  const toggleLikeTrack = useAppStore((s) => s.toggleLikeTrack);
  const toggleShuffle = useAppStore((s) => s.toggleShuffle);
  const cycleRepeat = useAppStore((s) => s.cycleRepeat);
  const playNext = useAppStore((s) => s.playNext);
  const playPrev = useAppStore((s) => s.playPrev);

  const scrollContainerRef = useRef<HTMLDivElement>(null);
  const lineRefs = useRef<Map<number, HTMLButtonElement>>(new Map());
  const videoRef = useRef<HTMLVideoElement>(null);
  const [userScrolled, setUserScrolled] = useState(false);
  const [selectedProvider, setSelectedProvider] = useState<LyricsProviderId | null>(null);
  const [draggingSeek, setDraggingSeek] = useState<number | null>(null);
  const [interpolatedMs, setInterpolatedMs] = useState(0);
  const [ambientVideo, setAmbientVideo] = useState<AmbientVideoInfo | null>(null);
  const [ambientVideoReady, setAmbientVideoReady] = useState(false);
  const [reducedMotion, setReducedMotion] = useState(false);
  const anchorRef = useRef<{ posMs: number; wallMs: number }>({ posMs: 0, wallMs: 0 });
  const programmaticScrollUntil = useRef(0);
  const videoReqSeq = useRef(0);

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

  // Resolve lightweight muted ambient music video when Cover Stage + Video toggle is active
  useEffect(() => {
    const seq = ++videoReqSeq.current;
    setAmbientVideoReady(false);

    if (!open || stageMode !== 'cover' || !ambientEnabled || reducedMotion || !track) {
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
  }, [open, stageMode, ambientEnabled, reducedMotion, track?.video_id, track?.title, track?.artist]);

  // Keep muted ambient video play/pause & seek position synchronized with Rust audio engine
  useEffect(() => {
    const vid = videoRef.current;
    if (!vid || !ambientVideo || !ambientVideoReady || !open || stageMode !== 'cover') return;

    if (player.is_playing) {
      if (vid.paused) {
        void vid.play().catch(() => {});
      }
    } else if (!vid.paused) {
      vid.pause();
    }

    if (Number.isFinite(vid.duration) && vid.duration > 1) {
      const targetTime = player.position_secs % vid.duration;
      if (Math.abs(vid.currentTime - targetTime) > 1.8) {
        try {
          vid.currentTime = targetTime;
        } catch {
          // ignore while seeking buffer
        }
      }
    }
  }, [ambientVideo, ambientVideoReady, open, stageMode, player.is_playing, player.position_secs]);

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
      if (!container || !el) return;
      const targetTop = el.offsetTop - container.clientHeight * 0.36 + el.clientHeight * 0.5;
      programmaticScrollUntil.current = Date.now() + (smooth ? 900 : 350);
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

  const plainLines = lyrics?.plain_text ? lyrics.plain_text.split(/\r?\n/) : [];
  const plainRomanizedLines = lyrics?.romanized_plain_text
    ? lyrics.romanized_plain_text.split(/\r?\n/)
    : [];

  const seekSlider = (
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
  );

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={stageMode === 'cover' ? 'Now playing cover stage' : 'Lyrics stage'}
      className="bragi-stage-enter fixed inset-x-0 top-12 bottom-20 z-30 bg-bg-canvas overflow-hidden flex"
    >
      {/* Top-right tools: Cover | Lyrics mode switch · video backdrop (cover) · provider & romaji (lyrics) · close */}
      <div className="absolute top-4 right-5 z-20 flex items-center gap-2">
        <SegmentedControl
          ariaLabel="Stage view"
          value={stageMode}
          options={[
            { value: 'cover', label: 'Cover' },
            { value: 'lyrics', label: 'Lyrics' },
          ]}
          onChange={(mode) => openStage(mode)}
        />

        {stageMode === 'cover' && (
          <IconButton
            label={ambientEnabled ? 'Disable ambient music video' : 'Enable ambient music video'}
            variant="raised"
            pressed={ambientEnabled}
            onClick={toggleAmbientBackdrop}
          >
            <Film size={15} strokeWidth={1.75} />
          </IconButton>
        )}

        {stageMode === 'lyrics' && (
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
          label={stageMode === 'cover' ? 'Close now playing' : 'Close lyrics'}
          variant="raised"
          onClick={() => setOpen(false)}
        >
          <X size={16} strokeWidth={1.75} />
        </IconButton>
      </div>

      {stageMode === 'cover' ? (
        /* Full-Page Cover-Only Now Playing Stage with optional Apple Music-style ambient MV backdrop */
        <div className="relative flex-1 flex flex-col items-center justify-center p-10 overflow-hidden">
          {ambientEnabled && (
            <div
              aria-hidden="true"
              className="pointer-events-none absolute inset-0 z-0 overflow-hidden"
            >
              {/* Soft blurred high-res artwork whisper (instant ambience & graceful fallback) */}
              {highResCover && (
                <img
                  src={highResCover}
                  alt=""
                  className="bragi-stage-art-glow absolute inset-0 w-full h-full object-cover scale-110 blur-3xl transition-opacity duration-500"
                />
              )}

              {/* Subtle muted Music Video layer synced to playback */}
              {ambientVideo && !reducedMotion && (
                <video
                  key={ambientVideo.key}
                  ref={videoRef}
                  src={buildAmbientVideoUrl(ambientVideo.key)}
                  muted
                  playsInline
                  loop
                  preload="auto"
                  onCanPlay={(e) => {
                    const el = e.currentTarget;
                    if (Number.isFinite(el.duration) && el.duration > 1) {
                      try {
                        el.currentTime = player.position_secs % el.duration;
                      } catch {
                        // ignore seek init errors
                      }
                    }
                    if (player.is_playing) {
                      void el.play().catch(() => {});
                    }
                    setAmbientVideoReady(true);
                  }}
                  onError={() => {
                    setAmbientVideoReady(false);
                    setAmbientVideo(null);
                  }}
                  className={`absolute inset-0 w-full h-full object-cover scale-105 blur-[1.5px] transition-opacity duration-700 ${
                    ambientVideoReady ? 'bragi-stage-video' : 'opacity-0'
                  }`}
                />
              )}

              {/* Theme-tinted radial vignette veil keeping typography crisp in Obsidian Dark & Pure Light */}
              <div className="bragi-stage-veil absolute inset-0" />
            </div>
          )}

          <div className="absolute inset-x-0 bottom-0 h-[150px] pointer-events-none z-0">
            <AsciiField mode="wave" mask="bottom" />
          </div>

          <div className="relative z-10 w-full max-w-[380px] flex flex-col items-center space-y-6">
            <MediaCover
              src={highResCover}
              fallbackSrc={track.thumbnail_url}
              alt={track.title}
              iconSize={64}
              loading="eager"
              className="w-full max-w-[360px] aspect-square rounded-xl bragi-floating"
            />

            <div className="w-full flex items-start justify-between gap-3">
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

            {seekSlider}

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
          </div>
        </div>
      ) : (
        /* Two-Column Karaoke Lyrics Stage */
        <>
          <div className="relative z-10 w-[400px] lg:w-[440px] shrink-0 flex flex-col items-center justify-center p-10 border-r border-hairline overflow-hidden">
            <div className="absolute inset-x-0 bottom-0 h-[160px] pointer-events-none z-0">
              <AsciiField mode="wave" mask="bottom" />
            </div>

            <div className="relative z-10 w-full max-w-[320px] space-y-5">
              <MediaCover
                src={highResCover}
                fallbackSrc={track.thumbnail_url}
                alt={track.title}
                iconSize={48}
                loading="eager"
                className="w-full aspect-square rounded-xl bragi-floating"
              />

              <div className="flex items-start justify-between gap-2">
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

              {seekSlider}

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
                  <Badge variant={lyrics.synced ? 'accent' : 'neutral'}>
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

          {/* Right Column: Clean distraction-free Karaoke Lyrics */}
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
        </>
      )}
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
