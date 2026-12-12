// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { User } from 'lucide-react';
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

  it('resets candidate state synchronously when src changes after fallback without flashing stale index or placeholder', () => {
    const src1Primary = 'https://i.ytimg.com/vi/trackOne111/maxresdefault.jpg';
    const src1Fallback = 'https://i.ytimg.com/vi/trackOne111/hqdefault.jpg';
    const src2Primary = 'https://i.ytimg.com/vi/trackTwo222/maxresdefault.jpg';
    const src2Fallback = 'https://i.ytimg.com/vi/trackTwo222/hqdefault.jpg';

    const { container, rerender } = render(
      <MediaCover src={src1Primary} fallbackSrc={[src1Fallback]} alt="Cover" />,
    );

    // Fall back to candidate 1 on first track
    fireEvent.error(screen.getByRole('img', { name: 'Cover' }));
    expect((screen.getByRole('img', { name: 'Cover' }) as HTMLImageElement).src).toBe(src1Fallback);

    // Observe DOM mutations during rerender to ensure candidate 1 or placeholder never flashes
    const seenSrcs: string[] = [];
    let sawPlaceholder = false;
    const observer = new MutationObserver(() => {
      const img = container.querySelector('img');
      if (img) {
        seenSrcs.push(img.getAttribute('src') ?? '');
      } else {
        sawPlaceholder = true;
      }
    });
    observer.observe(container, { childList: true, subtree: true, attributes: true });

    rerender(<MediaCover src={src2Primary} fallbackSrc={[src2Fallback]} alt="Cover" />);
    observer.disconnect();

    const updated = screen.getByRole('img', { name: 'Cover' }) as HTMLImageElement;
    expect(updated.src).toBe(src2Primary);
    expect(seenSrcs).not.toContain(src2Fallback);
    expect(sawPlaceholder).toBe(false);
  });

  it('immediately recovers from failed placeholder and cancels pending retry timers when src changes', () => {
    const googleUrl = 'https://yt3.googleusercontent.com/coverFail=w120-h120-l90-rj';
    const nextUrl = 'https://i.ytimg.com/vi/nextTrack33/maxresdefault.jpg';

    const { rerender } = render(<MediaCover src={googleUrl} alt="Cover" />);

    // First failure schedules a Google CDN retry timer and enters waitingRetry state
    fireEvent.error(screen.getByRole('img', { name: 'Cover' }));
    expect(screen.queryByRole('img', { name: 'Cover' })).toBeNull();

    // Switching src while waitingRetry immediately displays the new primary image
    rerender(<MediaCover src={nextUrl} alt="Cover" />);
    expect((screen.getByRole('img', { name: 'Cover' }) as HTMLImageElement).src).toBe(nextUrl);

    // Advancing timers must not affect the new image
    act(() => {
      vi.advanceTimersByTime(5000);
    });
    expect((screen.getByRole('img', { name: 'Cover' }) as HTMLImageElement).src).toBe(nextUrl);
  });

  it('omits aria-label, sets aria-hidden="true" on both fallback and retry divs when alt is empty, and renders custom fallbackIcon', () => {
    const googleUrl = 'https://lh3.googleusercontent.com/avatar=s64';

    const { container, rerender } = render(
      <MediaCover
        src={null}
        alt=""
        fallbackIcon={<User data-testid="custom-fallback" size={14} />}
      />,
    );

    const emptyDiv = container.firstElementChild as HTMLElement;
    expect(emptyDiv.tagName).toBe('DIV');
    expect(emptyDiv.hasAttribute('aria-label')).toBe(false);
    expect(emptyDiv.getAttribute('aria-hidden')).toBe('true');
    expect(screen.getByTestId('custom-fallback')).toBeTruthy();

    rerender(
      <MediaCover
        src={googleUrl}
        alt=""
        fallbackIcon={<User data-testid="custom-fallback" size={14} />}
      />,
    );

    const img = container.querySelector('img') as HTMLImageElement;
    expect(img).toBeTruthy();
    expect(img.getAttribute('alt')).toBe('');

    // Trigger Google CDN retry state (waitingRetry div)
    fireEvent.error(img);
    const retryDiv = container.firstElementChild as HTMLElement;
    expect(retryDiv.tagName).toBe('DIV');
    expect(retryDiv.hasAttribute('aria-label')).toBe(false);
    expect(retryDiv.getAttribute('aria-hidden')).toBe('true');
  });
});
