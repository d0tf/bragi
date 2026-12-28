// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { HomeShelf, TrackItem } from '@/types/bragi';

const { useAppStore } = await import('@/stores/appStore');
const { HomePage, getTimeOfDay } = await import('@/pages/HomePage');

const makeTrack = (idx: number): TrackItem => ({
  video_id: `homeVid00${idx}`,
  title: `Home Song ${idx}`,
  artist: `Home Artist ${idx} • 1M plays`,
  artist_id: `UC_HOME_${idx}`,
  album: `Home Album ${idx}`,
  duration_secs: 180 + idx,
  thumbnail_url: '',
});

const QUICK_PICKS_SHELF: HomeShelf = {
  title: 'Quick picks',
  subtitle: 'Start radio from a song',
  items: [1, 2, 3].map((i) => ({
    id: `homeVid00${i}`,
    title: `Home Song ${i}`,
    subtitle: `Home Artist ${i} • 1M plays`,
    thumbnail_url: '',
    kind: 'track',
    video_id: `homeVid00${i}`,
    artist_id: `UC_HOME_${i}`,
    duration_secs: 180 + i,
  })),
};

const ALBUMS_SHELF: HomeShelf = {
  title: 'Recommended albums',
  subtitle: 'Fresh picks',
  items: Array.from({ length: 8 }, (_, idx) => ({
    id: `MPREb_${idx + 1}`,
    title: `Album ${idx + 1}`,
    subtitle: `Album Artist ${idx + 1} • 2025`,
    thumbnail_url: '',
    kind: 'album',
    video_id: null,
    artist_id: `UC_ALBUM_${idx + 1}`,
  })),
};

describe('HomePage', () => {
  const origActions = {
    loadHome: useAppStore.getState().loadHome,
    loadLibrary: useAppStore.getState().loadLibrary,
    openCollection: useAppStore.getState().openCollection,
    openArtist: useAppStore.getState().openArtist,
    playTrack: useAppStore.getState().playTrack,
    togglePlayPause: useAppStore.getState().togglePlayPause,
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
      homeShelves: [QUICK_PICKS_SHELF, ALBUMS_SHELF],
      homeLoading: false,
      auth: {
        is_logged_in: true,
        account_name: 'Skald',
        account_handle: '@skald',
        avatar_url: null,
      },
      libraryData: {
        liked_tracks: [makeTrack(1), makeTrack(2)],
        playlists: [],
        history: [],
        local_recent: [makeTrack(9)],
        sync_notice: null,
      },
      player: {
        ...useAppStore.getState().player,
        current_track: null,
        is_playing: false,
        is_buffering: false,
      },
      ...origActions,
    });
  });

  afterEach(() => {
    useAppStore.setState(origActions);
    cleanup();
    vi.restoreAllMocks();
  });

  it('computes time-of-day greetings across all day windows', () => {
    expect(getTimeOfDay(new Date('2026-12-12T02:00:00')).greeting).toBe('Late night');
    expect(getTimeOfDay(new Date('2026-12-12T09:00:00')).greeting).toBe('Good morning');
    expect(getTimeOfDay(new Date('2026-12-12T14:00:00')).greeting).toBe('Good afternoon');
    expect(getTimeOfDay(new Date('2026-12-12T19:00:00')).eyebrow).toContain('evening');
    expect(getTimeOfDay(new Date('2026-12-12T22:00:00')).eyebrow).toContain('night');
  });

  it('renders loading and empty error states with retry trigger', () => {
    const loadHomeSpy = vi.fn(async () => {});
    useAppStore.setState({
      homeShelves: [],
      homeLoading: true,
      loadHome: loadHomeSpy,
    });

    render(<HomePage />);
    expect(screen.getByText('Loading recommendations...')).toBeTruthy();

    act(() => {
      useAppStore.setState({ homeLoading: false });
    });
    expect(screen.getByText('Could not load recommendations')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(loadHomeSpy).toHaveBeenCalledWith(true);
  });

  it('renders personalized hero, resume card, and More options refresh menu', () => {
    const loadHomeSpy = vi.fn(async () => {});
    const loadLibrarySpy = vi.fn(async () => {});
    const playTrackSpy = vi.fn(async () => {});
    const togglePlaySpy = vi.fn(async () => {});
    const openArtistSpy = vi.fn(async () => {});

    useAppStore.setState({
      loadHome: loadHomeSpy,
      loadLibrary: loadLibrarySpy,
      playTrack: playTrackSpy,
      togglePlayPause: togglePlaySpy,
      openArtist: openArtistSpy,
    });

    render(<HomePage />);

    expect(screen.getByText(/Skald/)).toBeTruthy();
    expect(screen.getByText('Synced with YouTube Music')).toBeTruthy();
    expect(screen.getByText('2 liked songs')).toBeTruthy();

    // Resume card plays local_recent[0] when nothing is playing
    const resumePlayBtn = screen.getByRole('button', { name: 'Play Home Song 9' });
    fireEvent.click(resumePlayBtn);
    expect(playTrackSpy).toHaveBeenCalledWith(
      expect.objectContaining({ video_id: 'homeVid009' }),
      [expect.objectContaining({ video_id: 'homeVid009' })],
      0,
    );

    // When resume track becomes current_track, Resume PlayButton toggles play/pause
    act(() => {
      useAppStore.setState({
        player: {
          ...useAppStore.getState().player,
          current_track: makeTrack(9),
          is_playing: true,
        },
      });
    });
    fireEvent.click(screen.getByRole('button', { name: 'Pause' }));
    expect(togglePlaySpy).toHaveBeenCalledTimes(1);

    // Clicking artist in Resume card navigates to artist
    fireEvent.click(screen.getByRole('button', { name: 'Home Artist 9' }));
    expect(openArtistSpy).toHaveBeenCalledWith('Home Artist 9 • 1M plays', 'UC_HOME_9');

    // More options popover opens, closes on outside click, and triggers refresh
    const moreBtn = screen.getByRole('button', { name: 'More options' });
    fireEvent.click(moreBtn);
    expect(screen.getByRole('button', { name: 'Refresh home' })).toBeTruthy();

    fireEvent.mouseDown(document.body);
    expect(screen.queryByRole('button', { name: 'Refresh home' })).toBeNull();

    fireEvent.click(moreBtn);
    fireEvent.click(screen.getByRole('button', { name: 'Refresh home' }));
    expect(loadHomeSpy).toHaveBeenCalledWith(true);
    expect(loadLibrarySpy).toHaveBeenCalledWith(true);
    expect(screen.queryByRole('button', { name: 'Refresh home' })).toBeNull();
  });

  it('plays quick picks tracks/Play all and expands/opens collection shelves', () => {
    const playTrackSpy = vi.fn(async () => {});
    const openCollectionSpy = vi.fn(async () => {});
    const openArtistSpy = vi.fn(async () => {});
    const contextSpy = vi.fn();

    useAppStore.setState({
      playTrack: playTrackSpy,
      openCollection: openCollectionSpy,
      openArtist: openArtistSpy,
      setContextMenuTarget: contextSpy,
    });

    render(<HomePage />);

    // Quick picks Play all queues all quick-pick tracks
    fireEvent.click(screen.getByRole('button', { name: 'Play all' }));
    expect(playTrackSpy).toHaveBeenCalledWith(
      expect.objectContaining({ video_id: 'homeVid001' }),
      expect.arrayContaining([
        expect.objectContaining({ video_id: 'homeVid001' }),
        expect.objectContaining({ video_id: 'homeVid003' }),
      ]),
      0,
    );

    // Individual Quick picks row click plays that track
    fireEvent.click(screen.getByText('Home Song 2'));
    expect(playTrackSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({ video_id: 'homeVid002', artist: 'Home Artist 2' }),
      [expect.objectContaining({ video_id: 'homeVid002' })],
      0,
    );

    // Shelf shows initial 6 items and expands on "Show all"
    expect(screen.getByText('Album 6')).toBeTruthy();
    expect(screen.queryByText('Album 7')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'Show all' }));
    expect(screen.getByText('Album 8')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Show less' })).toBeTruthy();

    fireEvent.click(screen.getByText('Album 1'));
    expect(openCollectionSpy).toHaveBeenCalledWith('MPREb_1', 'album');

    fireEvent.click(screen.getByRole('button', { name: 'Album Artist 1' }));
    expect(openArtistSpy).toHaveBeenCalledWith('Album Artist 1', 'UC_ALBUM_1');

    fireEvent.contextMenu(screen.getByText('Album 2'));
    expect(contextSpy).toHaveBeenCalledWith({
      collection: { id: 'MPREb_2', kind: 'album', title: 'Album 2' },
    });
  });

  it('renders Song mixes (layout: track_list) below shelf 0 as a 12-item compact grid with Play all and Show all', () => {
    const playTrackSpy = vi.fn(async () => {});
    const songMixesShelf: HomeShelf = {
      title: 'Song mixes',
      subtitle: null,
      layout: 'track_list',
      items: Array.from({ length: 14 }, (_, idx) => ({
        id: `mixVid${idx + 1}`,
        title: `Mix Song ${idx + 1}`,
        subtitle: `Mix Artist ${idx + 1}`,
        thumbnail_url: `https://i.ytimg.com/vi/mixVid${idx + 1}/hqdefault.jpg`,
        kind: 'track' as const,
        video_id: `mixVid${idx + 1}`,
        duration_secs: 180,
        artist_id: `UC_MIX_${idx + 1}`,
      })),
    };

    useAppStore.setState({
      homeShelves: [ALBUMS_SHELF, songMixesShelf],
      playTrack: playTrackSpy,
    });

    render(<HomePage />);

    expect(screen.getByText('Mix Song 12')).toBeTruthy();
    expect(screen.queryByText('Mix Song 13')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'Play all' }));
    expect(playTrackSpy).toHaveBeenCalledWith(
      expect.objectContaining({ video_id: 'mixVid1' }),
      expect.arrayContaining([
        expect.objectContaining({ video_id: 'mixVid1' }),
        expect.objectContaining({ video_id: 'mixVid14' }),
      ]),
      0,
    );

    const showAllButtons = screen.getAllByRole('button', { name: 'Show all' });
    fireEvent.click(showAllButtons[showAllButtons.length - 1]);
    expect(screen.getByText('Mix Song 14')).toBeTruthy();

    fireEvent.click(screen.getByText('Mix Song 2'));
    expect(playTrackSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({ video_id: 'mixVid2', artist: 'Mix Artist 2' }),
      [expect.objectContaining({ video_id: 'mixVid2' })],
      0,
    );
  });
});
