// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useAppStore } from '@/stores/appStore';
import { AppContextMenu } from '@/components/overlays/AppContextMenu';
import type { TrackItem } from '@/types/bragi';

const TRACK_A: TrackItem = {
  video_id: 'dQw4w9WgXcQ',
  title: 'Never Gonna',
  artist: 'Rick Astley',
  album: null,
  duration_secs: 213,
  thumbnail_url: '',
};

const TRACK_B: TrackItem = {
  video_id: '9bZkp7q19f0',
  title: 'Second Track',
  artist: 'Artist B',
  album: null,
  duration_secs: 200,
  thumbnail_url: '',
};

describe('AppContextMenu', () => {
  const origActions = {
    playNextInQueue: useAppStore.getState().playNextInQueue,
    addToQueue: useAppStore.getState().addToQueue,
    removeFromQueue: useAppStore.getState().removeFromQueue,
    copyShareLink: useAppStore.getState().copyShareLink,
    togglePlayPause: useAppStore.getState().togglePlayPause,
    refreshCurrentView: useAppStore.getState().refreshCurrentView,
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
      navIndex: 0,
      navHistory: [{ activeTab: 'home', activeCollection: null }],
      lyricsOpen: false,
      stageMode: 'lyrics',
      queueOpen: false,
      contextMenuTarget: null,
      player: {
        ...useAppStore.getState().player,
        current_track: TRACK_A,
        is_playing: true,
        queue: [TRACK_A, TRACK_B],
        queue_index: 0,
      },
      ...origActions,
    });
  });

  afterEach(() => {
    useAppStore.setState({ contextMenuTarget: null, ...origActions });
    cleanup();
    vi.restoreAllMocks();
  });

  it('pastes into type="number" inputs without throwing on setSelectionRange', async () => {
    const readTextMock = vi.fn(async () => '42');
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { readText: readTextMock, writeText: vi.fn(async () => {}) },
    });

    const onInput = vi.fn();
    render(
      <div>
        <input type="number" aria-label="Numeric field" defaultValue="10" onInput={onInput} />
        <AppContextMenu />
      </div>,
    );

    const numInput = screen.getByLabelText('Numeric field') as HTMLInputElement;
    // Simulate browsers where selectionStart/setSelectionRange throw on type="number"
    Object.defineProperty(numInput, 'selectionStart', { configurable: true, get: () => 0 });
    Object.defineProperty(numInput, 'selectionEnd', { configurable: true, get: () => 2 });
    numInput.setSelectionRange = () => {
      throw new DOMException('Failed to execute setSelectionRange on HTMLInputElement', 'InvalidStateError');
    };

    fireEvent.contextMenu(numInput, { clientX: 50, clientY: 60 });
    expect(screen.getByRole('menu', { name: 'Bragi context menu' })).toBeTruthy();

    fireEvent.click(screen.getByRole('menuitem', { name: /paste/i }));

    await waitFor(() => {
      expect(numInput.value).toBe('42');
    });
    expect(onInput).toHaveBeenCalled();
  });

  it('supports track and collection context targets and playback actions', () => {
    const playNextSpy = vi.fn(async () => {});
    const addToQueueSpy = vi.fn(async () => {});
    const removeSpy = vi.fn(async () => {});
    const copyShareSpy = vi.fn(async () => {});
    const togglePlaySpy = vi.fn(async () => {});

    useAppStore.setState({
      playNextInQueue: playNextSpy,
      addToQueue: addToQueueSpy,
      removeFromQueue: removeSpy,
      copyShareLink: copyShareSpy,
      togglePlayPause: togglePlaySpy,
      contextMenuTarget: { track: TRACK_B, queueIndex: 1 },
    });

    render(<AppContextMenu />);

    fireEvent.contextMenu(document.body, { clientX: 100, clientY: 100 });
    expect(screen.getByRole('menuitem', { name: 'Play Next' })).toBeTruthy();
    expect(screen.getByRole('menuitem', { name: 'Add to Queue' })).toBeTruthy();
    expect(screen.getByRole('menuitem', { name: 'Remove from Queue' })).toBeTruthy();

    fireEvent.click(screen.getByRole('menuitem', { name: 'Remove from Queue' }));
    expect(removeSpy).toHaveBeenCalledWith(1);
    expect(screen.queryByRole('menu')).toBeNull();

    // Collection context target
    useAppStore.setState({
      contextMenuTarget: {
        collection: { id: 'PL_999', kind: 'playlist', title: 'Focus' },
      },
    });
    fireEvent.contextMenu(document.body, { clientX: 80, clientY: 80 });
    fireEvent.click(screen.getByRole('menuitem', { name: 'Copy link' }));
    expect(copyShareSpy).toHaveBeenCalledWith('https://bragi.teamtom.club/listen?list=PL_999');

    // Playback action from general menu
    fireEvent.contextMenu(document.body, { clientX: 80, clientY: 80 });
    fireEvent.click(screen.getByRole('menuitem', { name: /pause/i }));
    expect(togglePlaySpy).toHaveBeenCalledTimes(1);
  });

  it('stays open when scrolling inside [data-lyrics-scroll="true"] and closes on outside scroll or Escape', () => {
    render(
      <div>
        <div data-lyrics-scroll="true" data-testid="lyrics-scroller" />
        <div data-testid="page-scroller" />
        <AppContextMenu />
      </div>,
    );

    fireEvent.contextMenu(document.body, { clientX: 40, clientY: 40 });
    expect(screen.getByRole('menu')).toBeTruthy();

    // Scroll inside lyrics container is ignored
    fireEvent.scroll(screen.getByTestId('lyrics-scroller'));
    expect(screen.getByRole('menu')).toBeTruthy();

    // Scroll outside closes menu
    fireEvent.scroll(screen.getByTestId('page-scroller'));
    expect(screen.queryByRole('menu')).toBeNull();

    // Escape closes menu
    fireEvent.contextMenu(document.body, { clientX: 40, clientY: 40 });
    expect(screen.getByRole('menu')).toBeTruthy();
    fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.queryByRole('menu')).toBeNull();
  });
});
