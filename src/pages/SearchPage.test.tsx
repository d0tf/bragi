// @vitest-environment happy-dom
import { act, cleanup, render, screen } from '@testing-library/react';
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
});
