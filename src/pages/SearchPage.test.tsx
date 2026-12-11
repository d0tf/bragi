// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { TrackItem } from '@/types/bragi';

const mockSearchMusic = vi.fn();

vi.mock('@/lib/tauri', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/tauri')>();
  return {
    ...actual,
    bragiApi: {
      ...actual.bragiApi,
      searchMusic: mockSearchMusic,
    },
  };
});

const { useAppStore } = await import('@/stores/appStore');
const { SearchPage } = await import('@/pages/SearchPage');

const OLD_TRACK: TrackItem = {
  video_id: 'oldVid00001',
  title: 'Cached Track Alpha',
  artist: 'Artist One',
  album: 'Album One',
  duration_secs: 185,
  thumbnail_url: '',
};

const FRESH_TRACK: TrackItem = {
  video_id: 'newVid00002',
  title: 'Refreshed Track Beta',
  artist: 'Artist Two',
  album: 'Album Two',
  duration_secs: 210,
  thumbnail_url: '',
};

const THIRD_TRACK: TrackItem = {
  video_id: 'thirdVid003',
  title: 'Search Track Gamma',
  artist: 'Artist Three',
  album: 'Album Three',
  duration_secs: 240,
  thumbnail_url: '',
};

describe('SearchPage', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useAppStore.setState({
      searchQuery: 'yeat',
      searchCache: {
        yeat: { tracks: [OLD_TRACK], collections: [] },
      },
    });
  });

  afterEach(() => {
    cleanup();
  });

  it('renders cached results without redundant fetch and immediately updates when searchCache refreshes', () => {
    render(<SearchPage />);

    expect(screen.getAllByText('Cached Track Alpha').length).toBeGreaterThan(0);
    expect(mockSearchMusic).not.toHaveBeenCalled();

    act(() => {
      useAppStore.getState().cacheSearchResults('yeat', [FRESH_TRACK], []);
    });

    expect(screen.getAllByText('Refreshed Track Beta').length).toBeGreaterThan(0);
    expect(screen.queryByText('Cached Track Alpha')).toBeNull();
  });

  it('seeds a single-track queue from Top result and Songs rows so Auto-Discover Radio populates Up Next', () => {
    const playTrackSpy = vi.fn().mockResolvedValue(undefined);
    const togglePlayPauseSpy = vi.fn().mockResolvedValue(undefined);
    const origPlayTrack = useAppStore.getState().playTrack;
    const origTogglePlayPause = useAppStore.getState().togglePlayPause;

    useAppStore.setState({
      searchQuery: 'metallica one',
      searchCache: {
        'metallica one': {
          tracks: [OLD_TRACK, FRESH_TRACK, THIRD_TRACK],
          collections: [],
        },
      },
      player: {
        ...useAppStore.getState().player,
        current_track: null,
        is_playing: false,
      },
      playTrack: playTrackSpy,
      togglePlayPause: togglePlayPauseSpy,
    });

    try {
      render(<SearchPage />);

      // Top result PlayButton seeds only the selected track
      fireEvent.click(screen.getByRole('button', { name: 'Play Cached Track Alpha' }));
      expect(playTrackSpy).toHaveBeenNthCalledWith(1, OLD_TRACK, [OLD_TRACK], 0);

      // Clicking a Songs row seeds only that track (never the full search results array)
      fireEvent.click(screen.getByText('Refreshed Track Beta'));
      expect(playTrackSpy).toHaveBeenNthCalledWith(2, FRESH_TRACK, [FRESH_TRACK], 0);
      expect(togglePlayPauseSpy).not.toHaveBeenCalled();
    } finally {
      useAppStore.setState({
        playTrack: origPlayTrack,
        togglePlayPause: origTogglePlayPause,
      });
    }
  });

  it('toggles play/pause when clicking Top result PlayButton for the currently active track', () => {
    const playTrackSpy = vi.fn().mockResolvedValue(undefined);
    const togglePlayPauseSpy = vi.fn().mockResolvedValue(undefined);
    const origPlayTrack = useAppStore.getState().playTrack;
    const origTogglePlayPause = useAppStore.getState().togglePlayPause;

    useAppStore.setState({
      searchQuery: 'metallica one',
      searchCache: {
        'metallica one': {
          tracks: [OLD_TRACK, FRESH_TRACK],
          collections: [],
        },
      },
      player: {
        ...useAppStore.getState().player,
        current_track: OLD_TRACK,
        is_playing: true,
      },
      playTrack: playTrackSpy,
      togglePlayPause: togglePlayPauseSpy,
    });

    try {
      render(<SearchPage />);

      fireEvent.click(screen.getByRole('button', { name: 'Pause Cached Track Alpha' }));
      expect(togglePlayPauseSpy).toHaveBeenCalledTimes(1);
      expect(playTrackSpy).not.toHaveBeenCalled();
    } finally {
      useAppStore.setState({
        playTrack: origPlayTrack,
        togglePlayPause: origTogglePlayPause,
      });
    }
  });
});
