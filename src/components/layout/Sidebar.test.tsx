// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Sidebar } from '@/components/layout/Sidebar';
import { useAppStore } from '@/stores/appStore';

describe('Sidebar', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useAppStore.setState({
      activeTab: 'home',
      activeCollection: null,
      sidebarCollapsed: false,
      libraryFilter: 'all',
      auth: {
        is_logged_in: false,
        account_name: null,
        account_handle: null,
        avatar_url: null,
      },
      libraryData: null,
      updateStatus: 'idle',
      availableUpdate: null,
    });
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('omits Ctrl , badge on Settings, removes Audio engine card, and hides Quick Playlists when signed out', () => {
    render(<Sidebar />);

    expect(screen.getByText('Settings')).toBeTruthy();
    expect(screen.queryByText('Ctrl ,')).toBeNull();
    expect(screen.queryByText('Audio engine')).toBeNull();
    expect(screen.queryByText('Playlists')).toBeNull();
  });

  it('renders Quick Playlists when signed in and navigates to Liked songs and saved playlists', () => {
    const openCollection = vi.fn(async () => {});
    useAppStore.setState({
      auth: {
        is_logged_in: true,
        account_name: 'Naufal',
        account_handle: '@d0tf',
        avatar_url: null,
      },
      libraryData: {
        liked_tracks: [
          {
            video_id: 'dQw4w9WgXcQ',
            title: 'Run',
            artist: 'Joji',
            artist_id: null,
            album: null,
            album_id: null,
            duration_secs: 195,
            thumbnail_url: '',
          },
        ],
        playlists: [
          {
            id: 'PL123456',
            title: 'Late Night Coding',
            subtitle: '24 tracks',
            thumbnail_url: '',
            kind: 'playlist',
            video_id: null,
            duration_secs: null,
            artist_id: null,
          },
        ],
        history: [],
        local_recent: [],
        sync_notice: null,
      },
      openCollection,
    });

    render(<Sidebar />);

    expect(screen.getByText('Playlists')).toBeTruthy();
    expect(screen.getByText('Liked songs')).toBeTruthy();
    expect(screen.getByText('1')).toBeTruthy();
    expect(screen.getByText('Late Night Coding')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: /Liked songs/i }));
    expect(useAppStore.getState().activeTab).toBe('library');
    expect(useAppStore.getState().libraryFilter).toBe('liked');

    fireEvent.click(screen.getByRole('button', { name: /Late Night Coding/i }));
    expect(openCollection).toHaveBeenCalledWith('PL123456', 'playlist');
  });

  it('shows a neutral version badge on Settings when an app update is available', () => {
    useAppStore.setState({
      updateStatus: 'available',
      availableUpdate: {
        available: true,
        current_version: '0.1.2',
        version: '0.1.3',
        notes: null,
        pub_date: null,
      },
    });

    render(<Sidebar />);
    expect(screen.getByText('v0.1.3')).toBeTruthy();
  });
});
