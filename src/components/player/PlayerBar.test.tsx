// @vitest-environment happy-dom
import { act, cleanup, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { useAppStore } from '@/stores/appStore';
import { PlayerBar } from '@/components/player/PlayerBar';
import type { TrackItem } from '@/types/bragi';

const SAMPLE_TRACK: TrackItem = {
  video_id: 'dQw4w9WgXcQ',
  title: 'Isolated Tick Song',
  artist: 'Tick Artist',
  album: 'Tick Album',
  duration_secs: 200,
  thumbnail_url: '',
};

describe('PlayerBar', () => {
  beforeEach(() => {
    useAppStore.setState({
      seekPreviewSecs: null,
      player: {
        ...useAppStore.getState().player,
        current_track: SAMPLE_TRACK,
        is_playing: true,
        is_buffering: false,
        position_secs: 10,
        duration_secs: 200,
        sponsor_segments: [],
      },
    });
  });

  afterEach(() => {
    cleanup();
  });

  it('updates seekbar and time readout cleanly on player:tick position changes', () => {
    render(<PlayerBar />);

    expect(screen.getByText('Isolated Tick Song')).toBeTruthy();
    expect(screen.getByText('0:10 / 3:20')).toBeTruthy();
    const seekInput = screen.getByRole('slider', { name: 'Seek position' }) as HTMLInputElement;
    expect(seekInput.value).toBe('10');

    act(() => {
      const prev = useAppStore.getState().player;
      useAppStore.setState({
        player: {
          ...prev,
          position_secs: 45,
        },
      });
    });

    expect(screen.getByText('0:45 / 3:20')).toBeTruthy();
    expect(seekInput.value).toBe('45');
  });
});
