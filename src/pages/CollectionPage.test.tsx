// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { CollectionDetail, ShelfItem, TrackItem } from '@/types/bragi';

const { useAppStore } = await import('@/stores/appStore');
const { CollectionPage } = await import('@/pages/CollectionPage');

const makeTrack = (idx: number): TrackItem => ({
  video_id: `colVid00${idx}`,
  title: `Collection Song ${idx}`,
  artist: `Collection Artist • 500K plays`,
  artist_id: 'UC_COL_ARTIST',
  album: 'Test Album',
  duration_secs: 200 + idx,
  thumbnail_url: '',
});

const makeShelf = (prefix: string, count: number, kind: ShelfItem['kind']): ShelfItem[] =>
  Array.from({ length: count }, (_, idx) => ({
    id: `${prefix}_${idx + 1}`,
    title: `${prefix} ${idx + 1}`,
    subtitle: `${2020 + idx}`,
    thumbnail_url: '',
    kind,
  }));

describe('CollectionPage', () => {
  const origActions = {
    navigateBack: useAppStore.getState().navigateBack,
    openCollection: useAppStore.getState().openCollection,
    openArtist: useAppStore.getState().openArtist,
    playTrack: useAppStore.getState().playTrack,
    copyShareLink: useAppStore.getState().copyShareLink,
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
      activeCollection: null,
      collectionLoading: false,
      player: {
        ...useAppStore.getState().player,
        current_track: null,
        is_playing: false,
      },
      ...origActions,
    });
  });

  afterEach(() => {
    useAppStore.setState({ activeCollection: null, collectionLoading: false, ...origActions });
    cleanup();
    vi.restoreAllMocks();
  });

  it('renders nothing when idle and renders Back + Loading spinner when loading without data', () => {
    const navigateBackSpy = vi.fn();
    useAppStore.setState({ navigateBack: navigateBackSpy });

    const { container } = render(<CollectionPage />);
    expect(container.firstChild).toBeNull();

    act(() => {
      useAppStore.setState({ collectionLoading: true });
    });
    expect(screen.getByText('Loading...')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Back' }));
    expect(navigateBackSpy).toHaveBeenCalledTimes(1);
  });

  it('renders album/playlist metadata, play/shuffle/share actions, inline track filter, and pagination', () => {
    const playTrackSpy = vi.fn(async () => {});
    const openArtistSpy = vi.fn(async () => {});
    const copyShareSpy = vi.fn(async () => {});
    const tracks = Array.from({ length: 105 }, (_, idx) => makeTrack(idx + 1));

    const albumDetail: CollectionDetail = {
      id: 'OLAK5uy_testAlbum',
      title: 'Northern Echoes',
      subtitle: 'Hachi',
      thumbnail_url: 'https://lh3.googleusercontent.com/cover=w500-h500',
      kind: 'album',
      tracks,
    };

    useAppStore.setState({
      activeCollection: albumDetail,
      playTrack: playTrackSpy,
      openArtist: openArtistSpy,
      copyShareLink: copyShareSpy,
    });

    render(<CollectionPage />);

    expect(screen.getByRole('heading', { name: 'Northern Echoes' })).toBeTruthy();
    expect(screen.getByText('105 tracks')).toBeTruthy();

    // Clicking album subtitle opens artist page
    fireEvent.click(screen.getByRole('button', { name: 'Hachi' }));
    expect(openArtistSpy).toHaveBeenCalledWith('Hachi', 'UC_COL_ARTIST');

    // Play all, Shuffle, Share
    fireEvent.click(screen.getByRole('button', { name: 'Play all' }));
    expect(playTrackSpy).toHaveBeenCalledWith(tracks[0], tracks, 0);

    fireEvent.click(screen.getByRole('button', { name: 'Shuffle' }));
    expect(playTrackSpy).toHaveBeenCalledTimes(2);

    fireEvent.click(screen.getByRole('button', { name: 'Share' }));
    expect(copyShareSpy).toHaveBeenCalledWith(
      'https://bragi.teamtom.club/listen?list=OLAK5uy_testAlbum',
    );

    // Pagination initially caps at 100 tracks and loads remaining 5 on demand
    expect(screen.getByText('Collection Song 100')).toBeTruthy();
    expect(screen.queryByText('Collection Song 101')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: /Show 5 more \(5 remaining\)/i }));
    expect(screen.getByText('Collection Song 105')).toBeTruthy();

    // Filter tracks with match and empty-match clear flow
    const filterInput = screen.getByRole('textbox', { name: 'Filter tracks' });
    fireEvent.change(filterInput, { target: { value: 'Song 105' } });
    expect(screen.getByText('1 / 105')).toBeTruthy();
    expect(screen.getByText('Collection Song 105')).toBeTruthy();

    fireEvent.change(filterInput, { target: { value: 'missing-track-xyz' } });
    expect(screen.getByText(/No matching tracks for/i)).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Clear filter' }));
    expect(screen.getByText('Collection Song 1')).toBeTruthy();
  });

  it('renders artist discography shelves, top songs expansion, and expandable bio', () => {
    const openCollectionSpy = vi.fn(async () => {});
    const playTrackSpy = vi.fn(async () => {});
    const tracks = Array.from({ length: 12 }, (_, idx) => makeTrack(idx + 1));
    const longBio = `${'A'.repeat(270)} tail text`;

    const artistDetail: CollectionDetail = {
      id: 'UC_HACHI_01',
      title: 'Hachi',
      subtitle: 'Artist',
      thumbnail_url: '',
      kind: 'artist',
      subscriber_count: 1_250_000,
      description: longBio,
      tracks,
      albums: makeShelf('LP', 8, 'album'),
      singles: makeShelf('Single', 2, 'album'),
      playlists: makeShelf('Featured', 1, 'playlist'),
      similar_artists: makeShelf('Similar', 1, 'artist'),
    };

    useAppStore.setState({
      activeCollection: artistDetail,
      openCollection: openCollectionSpy,
      playTrack: playTrackSpy,
    });

    render(<CollectionPage />);

    expect(screen.getByText('1.3M subscribers')).toBeTruthy();
    expect(screen.getByText('12 songs')).toBeTruthy();
    expect(screen.getByText('10 releases')).toBeTruthy();

    // Top songs starts at 10 and expands to all 12
    expect(screen.getByText('Collection Song 10')).toBeTruthy();
    expect(screen.queryByText('Collection Song 11')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Show all (12)' }));
    expect(screen.getByText('Collection Song 12')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: 'Play top songs' }));
    expect(playTrackSpy).toHaveBeenCalledWith(tracks[0], tracks, 0);

    // Discography shelf starts at 6 and expands to 8; clicking opens collection
    expect(screen.getByText('LP 6')).toBeTruthy();
    expect(screen.queryByText('LP 7')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Show all (8)' }));
    expect(screen.getByText('LP 8')).toBeTruthy();

    fireEvent.click(screen.getByText('LP 1'));
    expect(openCollectionSpy).toHaveBeenCalledWith('LP_1', 'album');

    expect(screen.getByText('Singles & EPs')).toBeTruthy();
    expect(screen.getByText('Featured on')).toBeTruthy();
    expect(screen.getByText('Fans might also like')).toBeTruthy();

    // Long artist bio toggles Read more / Show less
    expect(screen.queryByText(/tail text/)).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Read more' }));
    expect(screen.getByText(/tail text/)).toBeTruthy();
    const showLessBtns = screen.getAllByRole('button', { name: 'Show less' });
    fireEvent.click(showLessBtns[showLessBtns.length - 1]);
    expect(screen.queryByText(/tail text/)).toBeNull();
  });
});
