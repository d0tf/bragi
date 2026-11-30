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
});
