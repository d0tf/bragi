import { useEffect, useRef, useState } from 'react';
import { bragiApi, buildAmbientVideoUrl, trackThumbnailFallbackUrl } from '@/lib/tauri';
import type { AmbientVideoInfo } from '@/types/bragi';

export interface AmbientBackdropProps {
  open: boolean;
  isCover: boolean;
  ambientEnabled: boolean;
  reducedMotion: boolean;
  highResCover: string;
  track: { video_id: string; title: string; artist: string };
  isPlaying: boolean;
  positionSecs: number;
}

export function AmbientBackdrop({
  open,
  isCover,
  ambientEnabled,
  reducedMotion,
  highResCover,
  track,
  isPlaying,
  positionSecs,
}: AmbientBackdropProps) {
  const videoRef = useRef<HTMLVideoElement>(null);
  const [ambientVideo, setAmbientVideo] = useState<AmbientVideoInfo | null>(null);
  const [ambientVideoReady, setAmbientVideoReady] = useState(false);
  const [coverFailed, setCoverFailed] = useState(false);
  const videoReqSeq = useRef(0);
  const latestPosRef = useRef(0);
  const prevAudioPosRef = useRef(0);
  const lastVideoSeekMsRef = useRef(0);
  const initialSeekDoneRef = useRef(false);

  latestPosRef.current = positionSecs;

  useEffect(() => {
    setCoverFailed(false);
  }, [highResCover]);

  // Resolve lightweight muted ambient music video while stage is rendered & backdrop toggle is ON
  useEffect(() => {
    const seq = ++videoReqSeq.current;
    initialSeekDoneRef.current = false;
    lastVideoSeekMsRef.current = 0;
    setAmbientVideoReady(false);

    if (!ambientEnabled || reducedMotion) {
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

    return () => {
      videoReqSeq.current += 1;
    };
  }, [ambientEnabled, reducedMotion, track.video_id, track.title, track.artist]);

  // Smooth 3-zone A/V sync controller:
  // - Deadzone (<= 0.25s): 1.0x locked
  // - Soft glide (0.25s–2.5s): gentle playbackRate nudge (0.88x–1.14x) with zero seek stutter
  // - Hard jump (> 2.5s): guarded by !vid.seeking + 1500ms cooldown (bypassed on explicit user seek)
  useEffect(() => {
    const vid = videoRef.current;
    const prevPos = prevAudioPosRef.current;
    prevAudioPosRef.current = positionSecs;

    if (!vid || !ambientVideo || !ambientVideoReady || !open) return;

    if (isPlaying) {
      if (vid.paused) {
        void vid.play().catch(() => {});
      }
    } else if (!vid.paused) {
      vid.pause();
    }

    if (!Number.isFinite(vid.duration) || vid.duration <= 1) return;

    const targetTime = positionSecs % vid.duration;
    const rawDrift = targetTime - vid.currentTime;
    const drift =
      Math.abs(rawDrift) > vid.duration * 0.5
        ? rawDrift - Math.sign(rawDrift) * vid.duration
        : rawDrift;
    const absDrift = Math.abs(drift);
    const now = performance.now();
    const userJumpedAudio = Math.abs(positionSecs - prevPos) > 2.0;

    if (!isPlaying) {
      if (vid.playbackRate !== 1) vid.playbackRate = 1;
      if (
        !vid.seeking &&
        absDrift > 0.35 &&
        (userJumpedAudio || now - lastVideoSeekMsRef.current > 350)
      ) {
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
  }, [ambientVideo, ambientVideoReady, open, isPlaying, positionSecs]);

  return (
    <div
      aria-hidden="true"
      className="pointer-events-none absolute inset-0 z-0 overflow-hidden"
    >
      {ambientEnabled && (
        <>
          {(highResCover || trackThumbnailFallbackUrl(track.video_id)) && !coverFailed && (
            <img
              src={highResCover || trackThumbnailFallbackUrl(track.video_id)}
              alt=""
              referrerPolicy="no-referrer"
              onError={(e) => {
                const fallback = trackThumbnailFallbackUrl(track.video_id);
                if (fallback && e.currentTarget.src !== fallback) {
                  e.currentTarget.src = fallback;
                } else {
                  setCoverFailed(true);
                }
              }}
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
                el.muted = true;
                el.volume = 0;
                if (
                  !initialSeekDoneRef.current &&
                  Number.isFinite(el.duration) &&
                  el.duration > 1
                ) {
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
                el.muted = true;
                el.volume = 0;
                if (isPlaying && el.paused) {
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
  );
}
