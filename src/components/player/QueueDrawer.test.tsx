// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useAppStore } from '@/stores/appStore';
import { QueueDrawer } from '@/components/player/QueueDrawer';
import type { TrackItem } from '@/types/bragi';

const makeTrack = (idx: number): TrackItem => ({
  video_id: `queueVid00${idx}`,
  title: `Queue Song ${idx}`,
  artist: `Artist ${idx}`,
  album: null,
  duration_secs: 180,
  thumbnail_url: '',
});

describe('QueueDrawer', () => {
  const scrollIntoViewMock = vi.fn();
  const originalClientHeight = Object.getOwnPropertyDescriptor(
    HTMLElement.prototype,
    'clientHeight',
  );

  beforeEach(() => {
    scrollIntoViewMock.mockReset();
    HTMLElement.prototype.scrollIntoView = scrollIntoViewMock;

    const queue = [makeTrack(1), makeTrack(2), makeTrack(3)];
    useAppStore.setState({
      queueOpen: true,
      player: {
        ...useAppStore.getState().player,
        current_track: queue[1],
        queue,
        queue_index: 1,
        is_playing: true,
      },
    });
  });

  afterEach(() => {
    cleanup();
    if (originalClientHeight) {
      Object.defineProperty(HTMLElement.prototype, 'clientHeight', originalClientHeight);
    } else {
      delete (HTMLElement.prototype as { clientHeight?: number }).clientHeight;
    }
  });

  it('scrolls to active track once on open, never yanks on radio append, and jumps on button click', () => {
    render(<QueueDrawer />);

    expect(scrollIntoViewMock).toHaveBeenCalledTimes(1);

    // Appending newly discovered tracks must NOT yank scroll back to Now Playing
    act(() => {
      const current = useAppStore.getState().player;
      useAppStore.setState({
        player: {
          ...current,
          queue: [...current.queue, makeTrack(4), makeTrack(5)],
        },
      });
    });

    expect(scrollIntoViewMock).toHaveBeenCalledTimes(1);

    // Explicit header button jumps smoothly to Now Playing
    const jumpBtn = screen.getByRole('button', { name: /jump to now playing/i });
    fireEvent.click(jumpBtn);
    expect(scrollIntoViewMock).toHaveBeenCalledTimes(2);
  });

  it('falls back to direct rendering for large queues when viewport clientHeight is 0', () => {
    const queue = Array.from({ length: 200 }, (_, i) => makeTrack(i));
    useAppStore.setState({
      queueOpen: true,
      player: {
        ...useAppStore.getState().player,
        current_track: queue[120],
        queue,
        queue_index: 120,
        is_playing: true,
      },
    });

    render(<QueueDrawer />);

    expect(screen.getByText('Queue Song 0')).toBeTruthy();
    expect(screen.getByText('Queue Song 199')).toBeTruthy();
    expect(scrollIntoViewMock).toHaveBeenCalledTimes(1);

    const jumpBtn = screen.getByRole('button', { name: /jump to now playing/i });
    fireEvent.click(jumpBtn);
    expect(scrollIntoViewMock).toHaveBeenCalledTimes(2);
  });

  it('windows large queues (> 80) when clientHeight > 0 and jumps to now playing via scrollTop', () => {
    Object.defineProperty(HTMLElement.prototype, 'clientHeight', {
      configurable: true,
      get() {
        return 560;
      },
    });

    const queue = Array.from({ length: 200 }, (_, i) => makeTrack(i));
    useAppStore.setState({
      queueOpen: true,
      player: {
        ...useAppStore.getState().player,
        current_track: queue[120],
        queue,
        queue_index: 120,
        is_playing: true,
      },
    });

    const { container } = render(<QueueDrawer />);
    const aside = screen.getByRole('complementary', { name: /up next queue/i });
    const listEl = aside.querySelector('div.overflow-y-auto') as HTMLDivElement;
    expect(listEl).toBeTruthy();

    // Positioned centered around index 120 on open: 120 * 56 - 560 / 2 = 6440
    expect(listEl.scrollTop).toBe(6440);
    expect(scrollIntoViewMock).not.toHaveBeenCalled();

    // Only a bounded window around index 120 is mounted
    expect(screen.getByText('Queue Song 120')).toBeTruthy();
    expect(screen.queryByText('Queue Song 0')).toBeNull();
    expect(screen.queryByText('Queue Song 199')).toBeNull();
    expect(container.querySelector('[data-queue-spacer="top"]')).toBeTruthy();
    expect(container.querySelector('[data-queue-spacer="bottom"]')).toBeTruthy();

    // Scroll to top -> window moves to top rows and unmounts row 120
    listEl.scrollTop = 0;
    fireEvent.scroll(listEl);

    expect(screen.getByText('Queue Song 0')).toBeTruthy();
    expect(screen.queryByText('Queue Song 120')).toBeNull();

    // Radio append while scrolled must NOT yank scroll back to active track
    act(() => {
      const current = useAppStore.getState().player;
      useAppStore.setState({
        player: {
          ...current,
          queue: [...current.queue, makeTrack(200), makeTrack(201)],
        },
      });
    });
    expect(listEl.scrollTop).toBe(0);
    expect(screen.getByText('Queue Song 0')).toBeTruthy();

    // Jump to now playing restores scrollTop and mounts active row 120
    const jumpBtn = screen.getByRole('button', { name: /jump to now playing/i });
    fireEvent.click(jumpBtn);
    expect(listEl.scrollTop).toBe(6440);
    expect(screen.getByText('Queue Song 120')).toBeTruthy();
  });

  it('syncs scrollTop when queue crosses > 80 after scrolling in non-windowed mode', () => {
    Object.defineProperty(HTMLElement.prototype, 'clientHeight', {
      configurable: true,
      get() {
        return 560;
      },
    });

    const initialQueue = Array.from({ length: 75 }, (_, i) => makeTrack(i));
    useAppStore.setState({
      queueOpen: true,
      player: {
        ...useAppStore.getState().player,
        current_track: initialQueue[0],
        queue: initialQueue,
        queue_index: 0,
        is_playing: true,
      },
    });

    render(<QueueDrawer />);
    const aside = screen.getByRole('complementary', { name: /up next queue/i });
    const listEl = aside.querySelector('div.overflow-y-auto') as HTMLDivElement;
    expect(listEl).toBeTruthy();

    // User scrolls down near the bottom while queue.length <= 80
    listEl.scrollTop = 3800;
    fireEvent.scroll(listEl);

    // Auto-radio appends tracks, crossing VIRTUALIZE_THRESHOLD (75 -> 100)
    act(() => {
      const current = useAppStore.getState().player;
      const appended = Array.from({ length: 25 }, (_, i) => makeTrack(75 + i));
      useAppStore.setState({
        player: {
          ...current,
          queue: [...current.queue, ...appended],
        },
      });
    });

    // Window immediately renders around el.scrollTop (3800 / 56 ≈ index 67), not stuck at index 0
    expect(listEl.scrollTop).toBe(3800);
    expect(screen.getByText('Queue Song 67')).toBeTruthy();
    expect(screen.getByText('Queue Song 74')).toBeTruthy();
    expect(screen.queryByText('Queue Song 0')).toBeNull();
  });
});
