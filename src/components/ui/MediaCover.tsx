import React, { useEffect, useRef, useState } from 'react';
import { clsx } from 'clsx';
import { Music } from 'lucide-react';
import { isAllowedArtworkUrl, isGoogleArtworkHost } from '@/lib/tauri';

export interface MediaCoverProps {
  src?: string | null;
  fallbackSrc?: string | readonly (string | null | undefined)[] | null;
  alt: string;
  className?: string;
  imgClassName?: string;
  iconSize?: number;
  loading?: 'lazy' | 'eager';
  fallbackIcon?: React.ReactNode;
}

function extractHostname(url: string): string {
  try {
    return new URL(url).hostname.toLowerCase().replace(/\.$/, '');
  } catch {
    return '';
  }
}

function buildMediaCandidates(
  src?: string | null,
  fallbackSrc?: string | readonly (string | null | undefined)[] | null,
): string[] {
  const rawList: (string | null | undefined)[] = [src];
  if (Array.isArray(fallbackSrc)) {
    rawList.push(...fallbackSrc);
  } else if (typeof fallbackSrc === 'string') {
    rawList.push(fallbackSrc);
  }

  const out: string[] = [];
  for (const item of rawList) {
    const clean = item?.trim() ?? '';
    if (clean && isAllowedArtworkUrl(clean) && !out.includes(clean)) {
      out.push(clean);
    }
  }
  return out;
}

export const MediaCover = React.memo(function MediaCover({
  src,
  fallbackSrc,
  alt,
  className,
  imgClassName,
  iconSize = 18,
  loading = 'lazy',
  fallbackIcon,
}: MediaCoverProps) {
  const candidates = buildMediaCandidates(src, fallbackSrc);
  const candidatesKey = candidates.join('\n');

  const [prevCandidatesKey, setPrevCandidatesKey] = useState(candidatesKey);
  const [candidateIdx, setCandidateIdx] = useState(0);
  const [retryAttempt, setRetryAttempt] = useState(0);
  const [waitingRetry, setWaitingRetry] = useState(false);
  const [failed, setFailed] = useState(false);
  const retryTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  if (prevCandidatesKey !== candidatesKey) {
    setPrevCandidatesKey(candidatesKey);
    setCandidateIdx(0);
    setRetryAttempt(0);
    setWaitingRetry(false);
    setFailed(false);
  }

  useEffect(() => {
    if (retryTimerRef.current !== null) {
      clearTimeout(retryTimerRef.current);
      retryTimerRef.current = null;
    }

    return () => {
      if (retryTimerRef.current !== null) {
        clearTimeout(retryTimerRef.current);
        retryTimerRef.current = null;
      }
    };
  }, [candidatesKey]);

  const activeSrc = candidates[candidateIdx] ?? '';
  const isDecorative = alt === '';

  if (!activeSrc || failed) {
    return (
      <div
        aria-label={isDecorative ? undefined : alt}
        aria-hidden={isDecorative ? true : undefined}
        className={clsx(
          'flex items-center justify-center bg-bg-raised text-ink-muted',
          className,
        )}
      >
        {fallbackIcon ?? <Music size={iconSize} strokeWidth={1.65} />}
      </div>
    );
  }

  if (waitingRetry) {
    return (
      <div
        aria-label={isDecorative ? undefined : alt}
        aria-hidden={isDecorative ? true : undefined}
        className={clsx('bg-bg-raised', className)}
      />
    );
  }

  const handleError = () => {
    const activeHost = extractHostname(activeSrc);
    const isGoogleCdn = isGoogleArtworkHost(activeHost);
    const hasCrossHostFallback = candidates
      .slice(candidateIdx + 1)
      .some((u) => extractHostname(u) !== activeHost);

    // Google's artwork CDN occasionally returns transient HTTP 429 on bursts.
    // Retry with jittered backoff before falling back (1 fast retry when a cross-CDN
    // fallback like i.ytimg.com exists, 2 retries for albums/artists/playlists).
    const maxRetries = isGoogleCdn ? (hasCrossHostFallback ? 1 : 2) : 0;

    if (retryAttempt < maxRetries) {
      const baseMs = retryAttempt === 0 ? 450 : 1400;
      const jitterMs = Math.floor(Math.random() * 350);
      setWaitingRetry(true);
      if (retryTimerRef.current !== null) {
        clearTimeout(retryTimerRef.current);
      }
      retryTimerRef.current = setTimeout(() => {
        retryTimerRef.current = null;
        setRetryAttempt((n) => n + 1);
        setWaitingRetry(false);
      }, baseMs + jitterMs);
      return;
    }

    if (candidateIdx + 1 < candidates.length) {
      setCandidateIdx((idx) => idx + 1);
      setRetryAttempt(0);
    } else {
      setFailed(true);
    }
  };

  return (
    <img
      key={`${candidateIdx}-${retryAttempt}`}
      src={activeSrc}
      alt={alt}
      loading={loading}
      decoding="async"
      referrerPolicy="no-referrer"
      onError={handleError}
      className={clsx('object-cover bg-bg-raised', className, imgClassName)}
    />
  );
});
MediaCover.displayName = 'MediaCover';
