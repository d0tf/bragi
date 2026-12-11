// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MediaCover } from '@/components/ui';

describe('MediaCover', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it('renders img with no-referrer policy and async decoding', () => {
    render(
      <MediaCover
        src="https://yt3.googleusercontent.com/cover1=w120-h120-l90-rj"
        alt="DUNE"
      />,
    );

    const img = screen.getByRole('img', { name: 'DUNE' }) as HTMLImageElement;
    expect(img.getAttribute('referrerpolicy')).toBe('no-referrer');
    expect(img.getAttribute('decoding')).toBe('async');
    expect(img.src).toBe('https://yt3.googleusercontent.com/cover1=w120-h120-l90-rj');
  });

  it('retries Google CDN once with backoff before falling back to i.ytimg.com', () => {
    const primary = 'https://yt3.googleusercontent.com/cover2=w120-h120-l90-rj';
    const fallback = 'https://i.ytimg.com/vi/HBuKgYt4aeM/hqdefault.jpg';

    render(<MediaCover src={primary} fallbackSrc={fallback} alt="DUNE" />);

    // First failure on Google CDN schedules a single retry before falling back
    fireEvent.error(screen.getByRole('img', { name: 'DUNE' }));
    expect(screen.queryByRole('img', { name: 'DUNE' })).toBeNull();

    act(() => {
      vi.advanceTimersByTime(1200);
    });

    const retried = screen.getByRole('img', { name: 'DUNE' }) as HTMLImageElement;
    expect(retried.src).toBe(primary);

    // Second failure advances immediately to the cross-CDN i.ytimg.com fallback
    fireEvent.error(retried);
    const fallbackImg = screen.getByRole('img', { name: 'DUNE' }) as HTMLImageElement;
    expect(fallbackImg.src).toBe(fallback);
  });

  it('advances immediately without retry delay on non-Google-CDN 404 (e.g. maxresdefault)', () => {
    const maxres = 'https://i.ytimg.com/vi/HBuKgYt4aeM/maxresdefault.jpg';
    const hq = 'https://i.ytimg.com/vi/HBuKgYt4aeM/hqdefault.jpg';

    render(<MediaCover src={maxres} fallbackSrc={[hq]} alt="Track" />);

    fireEvent.error(screen.getByRole('img', { name: 'Track' }));
    const nextImg = screen.getByRole('img', { name: 'Track' }) as HTMLImageElement;
    expect(nextImg.src).toBe(hq);

    // Exhausting all candidates renders the fallback music icon placeholder
    fireEvent.error(nextImg);
    expect(screen.queryByRole('img', { name: 'Track' })).toBeNull();
    expect(screen.getByLabelText('Track')).toBeTruthy();
  });

  it('skips disallowed or lookalike artwork URLs and falls back to valid CDN or placeholder', () => {
    const validFallback = 'https://i.ytimg.com/vi/HBuKgYt4aeM/hqdefault.jpg';

    const { rerender } = render(
      <MediaCover
        src="https://evilgoogleusercontent.com/fake.jpg"
        fallbackSrc={[
          'data:image/svg+xml,<svg/>',
          'http://lh3.googleusercontent.com/insecure.jpg',
          validFallback,
        ]}
        alt="Safe Cover"
      />,
    );

    const img = screen.getByRole('img', { name: 'Safe Cover' }) as HTMLImageElement;
    expect(img.src).toBe(validFallback);

    rerender(
      <MediaCover
        src="data:image/png;base64,AAAA"
        fallbackSrc={['//evil.com/a.jpg', '/\\evil.com/b.jpg', 'https://example.com/c.jpg']}
        alt="Blocked Cover"
      />,
    );

    expect(screen.queryByRole('img', { name: 'Blocked Cover' })).toBeNull();
    expect(screen.getByLabelText('Blocked Cover')).toBeTruthy();
  });
});
