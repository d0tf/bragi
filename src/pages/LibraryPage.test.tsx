// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { LibraryData } from '@/lib/tauri';
import type { TrackItem } from '@/types/bragi';

const { useAppStore } = await import('@/stores/appStore');
const { LibraryPage } = await import('@/pages/LibraryPage');

const makeTrack = (prefix: string, idx: number): TrackItem => ({
  video_id: `${prefix}_${idx}`,
  title: `${prefix} Song ${idx}`,
  artist: `${prefix} Artist ${idx}`,
  artist_id: `UC_${prefix}_${idx}`,
  album: `${prefix} Album ${idx}`,
  duration_secs: 180 + idx,
  thumbnail_url: '',
});

const SAMPLE_LIBRARY: LibraryData = {
  liked_tracks: [makeTrack('Liked', 1), makeTrack('Liked', 2)],
  playlists: [
    {
      id: 'PL_FOCUS',
      title: 'Late Night Focus',
      subtitle: '12 songs',
      thumbnail_url: '',
      kind: 'playlist',
    },
  ],
  history: [makeTrack('History', 1)],
  local_recent: [makeTrack('Recent', 1)],
  sync_notice: null,
};

describe('LibraryPage', () => {
  const origActions = {
    loadLibrary: useAppStore.getState().loadLibrary,
    playTrack: useAppStore.getState().playTrack,
    openCollection: useAppStore.getState().openCollection,
    openArtist: useAppStore.getState().openArtist,
    setAuthModalOpen: useAppStore.getState().setAuthModalOpen,
    setContextMenuTarget: useAppStore.getState().setContextMenuTarget,
  };

  beforeEach(() => {
    vi.clearAllMocks();
    window.matchMedia = vi.fn().mockImplementation((query: string) => ({
      matches: query.includes('prefers-reduced-motion'),
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }));

    useAppStore.setState({
      auth: {
        is_logged_in: false,
        account_name: null,
        account_handle: null,
        avatar_url: null,
      },
      libraryData: SAMPLE_LIBRARY,
      libraryLoading: false,
      libraryFilter: 'all',
      librarySearchQuery: '',
      libraryVisibleCounts: { liked: 60, history: 60, recent: 60 },
      authModalOpen: false,
      player: {
        ...useAppStore.getState().player,
        current_track: null,
        is_playing: false,
      },
      ...origActions,
      loadLibrary: vi.fn(async () => {}),
    });
  });

  afterEach(() => {
    useAppStore.setState(origActions);
    cleanup();
    vi.restoreAllMocks();
  });

  it('loads library on mount, prompts guest sign-in, and renders sync notices', () => {
    const loadLibrarySpy = vi.fn(async () => {});
    useAppStore.setState({
      loadLibrary: loadLibrarySpy,
      libraryData: {
        ...SAMPLE_LIBRARY,
        sync_notice: 'Partial sync from cache',
      },
    });

    render(<LibraryPage />);

    expect(loadLibrarySpy).toHaveBeenCalledWith(false);
    expect(screen.getByText('Sync your YouTube Music library')).toBeTruthy();
    expect(screen.getByText('Partial sync from cache')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: 'Sign in' }));
    expect(useAppStore.getState().authModalOpen).toBe(true);

    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }));
    expect(loadLibrarySpy).toHaveBeenCalledWith(true);
  });

  it('switches filter chips, filters across sections, and shows empty/no-match states', () => {
    render(<LibraryPage />);

    // Filter to Liked songs
    fireEvent.click(screen.getByRole('button', { name: /Liked songs/i }));
    expect(useAppStore.getState().libraryFilter).toBe('liked');
    expect(screen.queryByText('Saved playlists')).toBeNull();
    expect(screen.getByText('Liked Song 1')).toBeTruthy();

    // Filter by inline search query with zero matches -> clear filter
    const searchInput = screen.getByRole('textbox', { name: 'Filter liked songs...' });
    fireEvent.change(searchInput, { target: { value: 'zzzz-nonexistent' } });
    expect(screen.getByText(/No matching items for/i)).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: 'Clear filter' }));
    expect(useAppStore.getState().librarySearchQuery).toBe('');
    expect(screen.getByText('Liked Song 1')).toBeTruthy();

    // Empty section copy when playlists is empty
    act(() => {
      useAppStore.setState({
        libraryData: { ...SAMPLE_LIBRARY, playlists: [] },
        libraryFilter: 'playlists',
      });
    });
    expect(screen.getByText('No saved playlists yet')).toBeTruthy();
  });

  it('opens playlists, plays liked/history tracks, and paginates large track tables', () => {
    const playTrackSpy = vi.fn(async () => {});
    const openCollectionSpy = vi.fn(async () => {});
    const openArtistSpy = vi.fn(async () => {});
    const largeLiked = Array.from({ length: 65 }, (_, idx) => makeTrack('Bulk', idx + 1));

    useAppStore.setState({
      auth: {
        is_logged_in: true,
        account_name: 'Skald',
        account_handle: '@skald',
        avatar_url: null,
      },
      libraryData: {
        ...SAMPLE_LIBRARY,
        liked_tracks: largeLiked,
      },
      libraryFilter: 'liked',
      playTrack: playTrackSpy,
      openCollection: openCollectionSpy,
      openArtist: openArtistSpy,
    });

    render(<LibraryPage />);

    // Pagination initially caps at visibleCounts.liked (60) and expands on click
    expect(screen.getByText('Bulk Song 60')).toBeTruthy();
    expect(screen.queryByText('Bulk Song 61')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: /Show 5 more \(5 remaining\)/i }));
    expect(screen.getByText('Bulk Song 65')).toBeTruthy();

    // Play all & Shuffle on Liked songs
    fireEvent.click(screen.getByRole('button', { name: 'Play all' }));
    expect(playTrackSpy).toHaveBeenCalledWith(largeLiked[0], largeLiked, 0);

    fireEvent.click(screen.getByRole('button', { name: 'Shuffle' }));
    expect(playTrackSpy).toHaveBeenCalledTimes(2);

    // Artist click navigates to artist
    fireEvent.click(screen.getByRole('button', { name: 'Bulk Artist 1' }));
    expect(openArtistSpy).toHaveBeenCalledWith('Bulk Artist 1', 'UC_Bulk_1');

    // Switch to Playlists chip and open a playlist
    fireEvent.click(screen.getByRole('button', { name: /Playlists/i }));
    fireEvent.click(screen.getByText('Late Night Focus'));
    expect(openCollectionSpy).toHaveBeenCalledWith('PL_FOCUS', 'playlist');
  });

  it('shows initial loading state when libraryData is null and libraryLoading is true', () => {
    useAppStore.setState({
      libraryData: null,
      libraryLoading: true,
    });
    render(<LibraryPage />);
    expect(screen.getByText('Loading library...')).toBeTruthy();
  });
});
