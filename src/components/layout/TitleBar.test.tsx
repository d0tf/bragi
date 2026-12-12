// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const mockIsMaximized = vi.fn(async () => false);
const mockOnResized = vi.fn(async () => () => {});
const mockMinimize = vi.fn(async () => {});
const mockToggleMaximize = vi.fn(async () => {});
const mockClose = vi.fn(async () => {});

vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    isMaximized: mockIsMaximized,
    onResized: mockOnResized,
    minimize: mockMinimize,
    toggleMaximize: mockToggleMaximize,
    close: mockClose,
  }),
}));

const { useAppStore } = await import('@/stores/appStore');
const { TitleBar } = await import('@/components/layout/TitleBar');

describe('TitleBar', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockIsMaximized.mockResolvedValue(false);
    mockOnResized.mockResolvedValue(() => {});

    useAppStore.setState({
      activeTab: 'home',
      navHistory: [{ activeTab: 'home', activeCollection: null }],
      navIndex: 0,
      activeCollection: null,
      collectionLoading: false,
      lyricsOpen: false,
      searchQuery: '',
      recentSearches: ['Joji', 'Nujabes'],
      sidebarCollapsed: false,
      authModalOpen: false,
      auth: {
        is_logged_in: false,
        account_name: null,
        account_handle: null,
        avatar_url: null,
      },
    });
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('focuses search on unmodified Ctrl+K while ignoring Ctrl+Shift+K and Ctrl+Alt+K', () => {
    render(<TitleBar />);
    const input = screen.getByRole('textbox', { name: 'Search YouTube Music' }) as HTMLInputElement;

    // Ctrl+Shift+K and Ctrl+Alt+K must NOT hijack focus or open popover
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true, shiftKey: true });
    expect(document.activeElement).not.toBe(input);
    expect(screen.queryByRole('listbox', { name: 'Recent searches' })).toBeNull();

    fireEvent.keyDown(window, { key: 'k', ctrlKey: true, altKey: true });
    expect(document.activeElement).not.toBe(input);

    // Unmodified Ctrl+K focuses search input and opens recent searches popover
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    expect(document.activeElement).toBe(input);
    expect(screen.getByRole('listbox', { name: 'Recent searches' })).toBeTruthy();

    // If searchQuery already has text, Ctrl+K navigates to search tab and closes lyrics
    act(() => {
      useAppStore.setState({ searchQuery: 'DUNE', lyricsOpen: true, activeTab: 'home' });
    });
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    expect(useAppStore.getState().activeTab).toBe('search');
    expect(useAppStore.getState().lyricsOpen).toBe(false);
  });

  it('navigates out of an active CollectionPage to search when typing or focusing with query', () => {
    useAppStore.setState({
      activeTab: 'library',
      activeCollection: {
        id: 'MPREb_1',
        title: 'Some Album',
        subtitle: 'Artist',
        thumbnail_url: '',
        kind: 'album',
        tracks: [],
      },
      navHistory: [
        { activeTab: 'library', activeCollection: null },
        {
          activeTab: 'library',
          activeCollection: {
            id: 'MPREb_1',
            title: 'Some Album',
            subtitle: 'Artist',
            thumbnail_url: '',
            kind: 'album',
            tracks: [],
          },
        },
      ],
      navIndex: 1,
    });

    render(<TitleBar />);
    const input = screen.getByRole('textbox', { name: 'Search YouTube Music' });

    fireEvent.change(input, { target: { value: 'radiohead' } });
    expect(useAppStore.getState().activeTab).toBe('search');
    expect(useAppStore.getState().activeCollection).toBeNull();
    expect(useAppStore.getState().searchQuery).toBe('radiohead');

    // Clearing query navigates back to previous view
    fireEvent.click(screen.getByRole('button', { name: 'Clear search' }));
    expect(useAppStore.getState().searchQuery).toBe('');
    expect(useAppStore.getState().activeTab).toBe('library');
  });

  it('supports keyboard navigation, selection, removal, clearing, and outside click in recent searches', () => {
    render(<TitleBar />);
    const input = screen.getByRole('textbox', { name: 'Search YouTube Music' });

    fireEvent.focus(input);
    expect(screen.getByRole('listbox', { name: 'Recent searches' })).toBeTruthy();

    // ArrowDown highlights first option, ArrowUp wraps to last
    fireEvent.keyDown(input, { key: 'ArrowDown' });
    const options = screen.getAllByRole('option');
    expect(options[0].getAttribute('aria-selected')).toBe('true');

    fireEvent.keyDown(input, { key: 'ArrowUp' });
    expect(options[1].getAttribute('aria-selected')).toBe('true');

    // Enter selects highlighted recent search
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(useAppStore.getState().searchQuery).toBe('Nujabes');
    expect(useAppStore.getState().activeTab).toBe('search');
    expect(screen.queryByRole('listbox', { name: 'Recent searches' })).toBeNull();

    // Reopen, remove one item, then Escape / outside mousedown closes popover
    fireEvent.change(input, { target: { value: '' } });
    fireEvent.focus(input);
    fireEvent.click(screen.getByRole('button', { name: 'Remove Joji from recent searches' }));
    expect(useAppStore.getState().recentSearches).toEqual(['Nujabes']);

    fireEvent.mouseDown(document.body);
    expect(screen.queryByRole('listbox', { name: 'Recent searches' })).toBeNull();

    fireEvent.focus(input);
    fireEvent.click(screen.getByRole('button', { name: 'Clear' }));
    expect(useAppStore.getState().recentSearches).toEqual([]);
  });

  it('handles sidebar toggle, home navigation, auth modal button, and window controls', async () => {
    useAppStore.setState({
      auth: {
        is_logged_in: true,
        account_name: 'Skald',
        account_handle: '@skald',
        avatar_url: null,
      },
      activeTab: 'settings',
      lyricsOpen: false,
    });

    render(<TitleBar />);

    fireEvent.click(screen.getByRole('button', { name: 'Hide sidebar (Ctrl+B)' }));
    expect(useAppStore.getState().sidebarCollapsed).toBe(true);

    fireEvent.click(screen.getByRole('button', { name: 'Go to Home' }));
    expect(useAppStore.getState().activeTab).toBe('home');

    fireEvent.click(screen.getByRole('button', { name: 'Skald' }));
    expect(useAppStore.getState().authModalOpen).toBe(true);

    fireEvent.click(screen.getByRole('button', { name: 'Minimize' }));
    expect(mockMinimize).toHaveBeenCalledTimes(1);

    mockIsMaximized.mockResolvedValueOnce(true);
    fireEvent.click(screen.getByRole('button', { name: 'Maximize' }));
    expect(mockToggleMaximize).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(mockClose).toHaveBeenCalledTimes(1);
  });

  it('renders signed-in Google avatar via MediaCover and falls back on disallowed avatar URLs without altering button name', () => {
    useAppStore.setState({
      auth: {
        is_logged_in: true,
        account_name: 'Skald',
        account_handle: '@skald',
        avatar_url: 'https://lh3.googleusercontent.com/a/avatar123=s64-c',
      },
    });

    const { rerender } = render(<TitleBar />);
    const accountBtn = screen.getByRole('button', { name: 'Skald' });
    const img = accountBtn.querySelector('img') as HTMLImageElement;
    expect(img).toBeTruthy();
    expect(img.src).toBe('https://lh3.googleusercontent.com/a/avatar123=s64-c');
    expect(img.getAttribute('referrerpolicy')).toBe('no-referrer');

    act(() => {
      useAppStore.setState({
        auth: {
          is_logged_in: true,
          account_name: 'Skald',
          account_handle: '@skald',
          avatar_url: 'https://evil.example.com/avatar.png',
        },
      });
    });
    rerender(<TitleBar />);

    const fallbackBtn = screen.getByRole('button', { name: 'Skald' });
    expect(fallbackBtn.querySelector('img')).toBeNull();
  });
});
