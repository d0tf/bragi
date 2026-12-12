// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AmbientVideoInfo } from '@/types/bragi';

const mockResolveAmbientVideo =
  vi.fn<(videoId: string, title: string, artist: string) => Promise<AmbientVideoInfo | null>>();

vi.mock('@/lib/tauri', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/tauri')>();
  return {
    ...actual,
    bragiApi: {
      ...actual.bragiApi,
      resolveAmbientVideo: mockResolveAmbientVideo,
    },
  };
});

const { AmbientBackdrop } = await import('@/components/overlays/lyrics/AmbientBackdrop');

const SAMPLE_TRACK = {
  video_id: 'HBuKgYt4aeM',
  title: 'DUNE',
  artist: 'Hachi',
};

describe('AmbientBackdrop', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockResolveAmbientVideo.mockResolvedValue({
      key: 'mv-key-1',
      mime_type: 'video/mp4',
      duration_secs: 210,
      is_music_video: true,
    });
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('stays inert when ambientEnabled is false', () => {
    const { container } = render(
      <AmbientBackdrop
        open
        isCover
        ambientEnabled={false}
        reducedMotion={false}
        highResCover="https://i.ytimg.com/vi/HBuKgYt4aeM/maxresdefault.jpg"
        track={SAMPLE_TRACK}
        isPlaying
        positionSecs={12}
      />,
    );

    expect(mockResolveAmbientVideo).not.toHaveBeenCalled();
    expect(container.querySelector('img')).toBeNull();
    expect(container.querySelector('video')).toBeNull();
  });

  it('skips video resolution under reducedMotion while falling back cover art on image error', () => {
    const { container } = render(
      <AmbientBackdrop
        open
        isCover={false}
        ambientEnabled
        reducedMotion
        highResCover="https://lh3.googleusercontent.com/cover=w1200-h1200-l90-rj"
        track={SAMPLE_TRACK}
        isPlaying
        positionSecs={10}
      />,
    );

    expect(mockResolveAmbientVideo).not.toHaveBeenCalled();
    expect(container.querySelector('video')).toBeNull();

    const img = container.querySelector('img') as HTMLImageElement;
    expect(img).toBeTruthy();
    expect(img.src).toBe('https://lh3.googleusercontent.com/cover=w1200-h1200-l90-rj');

    // First error switches to i.ytimg.com fallback; second error hides image
    fireEvent.error(img);
    expect(img.src).toBe('https://i.ytimg.com/vi/HBuKgYt4aeM/hqdefault.jpg');
    fireEvent.error(img);
    expect(container.querySelector('img')).toBeNull();
  });

  it('resolves ambient video, syncs play/pause & A/V drift, and clears video on playback error', async () => {
    const { container, rerender } = render(
      <AmbientBackdrop
        open
        isCover
        ambientEnabled
        reducedMotion={false}
        highResCover=""
        track={SAMPLE_TRACK}
        isPlaying
        positionSecs={10}
      />,
    );

    await waitFor(() => {
      expect(mockResolveAmbientVideo).toHaveBeenCalledWith('HBuKgYt4aeM', 'DUNE', 'Hachi');
      expect(container.querySelector('video')).toBeTruthy();
    });

    const video = container.querySelector('video') as HTMLVideoElement;
    expect(video.src).toBe('http://bragi-media.localhost/video/mv-key-1');

    let pausedState = true;
    let currentTimeVal = 0;
    let playbackRateVal = 1;
    const playMock = vi.fn(async () => {
      pausedState = false;
    });
    const pauseMock = vi.fn(() => {
      pausedState = true;
    });

    Object.defineProperty(video, 'duration', { configurable: true, get: () => 200 });
    Object.defineProperty(video, 'paused', { configurable: true, get: () => pausedState });
    Object.defineProperty(video, 'seeking', { configurable: true, get: () => false });
    Object.defineProperty(video, 'currentTime', {
      configurable: true,
      get: () => currentTimeVal,
      set: (v: number) => {
        currentTimeVal = v;
      },
    });
    Object.defineProperty(video, 'playbackRate', {
      configurable: true,
      get: () => playbackRateVal,
      set: (v: number) => {
        playbackRateVal = v;
      },
    });
    video.play = playMock;
    video.pause = pauseMock;

    fireEvent.loadedMetadata(video);
    expect(currentTimeVal).toBe(10);

    fireEvent.canPlay(video);
    expect(playMock).toHaveBeenCalledTimes(1);

    // Soft drift (~1s ahead) nudges playbackRate without hard seeking
    rerender(
      <AmbientBackdrop
        open
        isCover
        ambientEnabled
        reducedMotion={false}
        highResCover=""
        track={SAMPLE_TRACK}
        isPlaying
        positionSecs={11}
      />,
    );
    expect(playbackRateVal).toBeGreaterThan(1);
    expect(currentTimeVal).toBe(10);

    // User seek jump (> 2.5s) resets playbackRate to 1 and hard-seeks video
    rerender(
      <AmbientBackdrop
        open
        isCover
        ambientEnabled
        reducedMotion={false}
        highResCover=""
        track={SAMPLE_TRACK}
        isPlaying
        positionSecs={85}
      />,
    );
    expect(playbackRateVal).toBe(1);
    expect(currentTimeVal).toBe(85);

    // Pausing audio pauses ambient video
    rerender(
      <AmbientBackdrop
        open
        isCover
        ambientEnabled
        reducedMotion={false}
        highResCover=""
        track={SAMPLE_TRACK}
        isPlaying={false}
        positionSecs={85}
      />,
    );
    expect(pauseMock).toHaveBeenCalledTimes(1);

    // Video decode/network error clears video element cleanly
    fireEvent.error(video);
    expect(container.querySelector('video')).toBeNull();
  });

  it('ignores stale ambient video resolution after track changes', async () => {
    let resolveFirst!: (val: AmbientVideoInfo | null) => void;
    mockResolveAmbientVideo
      .mockImplementationOnce(
        () =>
          new Promise<AmbientVideoInfo | null>((resolve) => {
            resolveFirst = resolve;
          }),
      )
      .mockResolvedValueOnce({
        key: 'mv-key-2',
        mime_type: 'video/mp4',
        duration_secs: 180,
        is_music_video: true,
      });

    const { container, rerender } = render(
      <AmbientBackdrop
        open
        isCover
        ambientEnabled
        reducedMotion={false}
        highResCover=""
        track={SAMPLE_TRACK}
        isPlaying
        positionSecs={0}
      />,
    );

    rerender(
      <AmbientBackdrop
        open
        isCover
        ambientEnabled
        reducedMotion={false}
        highResCover=""
        track={{ video_id: 'nextTrack02', title: 'Next', artist: 'Artist' }}
        isPlaying
        positionSecs={0}
      />,
    );

    await waitFor(() => {
      const video = container.querySelector('video') as HTMLVideoElement | null;
      expect(video?.src).toBe('http://bragi-media.localhost/video/mv-key-2');
    });

    await act(async () => {
      resolveFirst({
        key: 'mv-key-stale',
        mime_type: 'video/mp4',
        duration_secs: 150,
        is_music_video: true,
      });
    });

    const video = container.querySelector('video') as HTMLVideoElement | null;
    expect(video?.src).toBe('http://bragi-media.localhost/video/mv-key-2');
  });
});
