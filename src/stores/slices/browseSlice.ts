import type { StateCreator } from 'zustand';
import {
  bragiApi,
  cleanArtistName,
  primaryArtistName,
  trackThumbnailFallbackUrl,
} from '@/lib/tauri';
import type { TrackItem } from '@/types/bragi';
import type { AppStore, BrowseSlice } from './types';
import {
  MAX_RECENT_SEARCHES,
  extractErrorMessage,
  pushNavEntry,
  readStoredRecentSearches,
  storeCoord,
  writeStoredRecentSearches,
} from './utils';

export const createBrowseSlice: StateCreator<AppStore, [], [], BrowseSlice> = (set, get) => ({
  homeShelves: [],
  homeLoading: false,
  homeSyncError: null,
  activeCollection: null,
  collectionLoading: false,

  libraryData: null,
  libraryHydrated: false,
  libraryLoading: false,
  libraryFilter: 'all',
  librarySearchQuery: '',
  libraryVisibleCounts: { liked: 60, history: 60, recent: 60 },

  searchQuery: '',
  recentSearches: readStoredRecentSearches(),
  searchCache: {},

  shareToast: null,
  contextMenuTarget: null,

  setContextMenuTarget: (target) => set({ contextMenuTarget: target }),

  copyShareLink: async (url, label = 'Link copied') => {
    try {
      await navigator.clipboard?.writeText(url);
      set({ shareToast: label });
      if (storeCoord.shareToastTimer) clearTimeout(storeCoord.shareToastTimer);
      storeCoord.shareToastTimer = setTimeout(() => set({ shareToast: null }), 2200);
    } catch {
      // Clipboard API unavailable or denied
    }
  },

  setSearchQuery: (query) => set({ searchQuery: query }),

  cacheSearchResults: (query, tracks, collections) => {
    const key = query.trim().toLowerCase();
    if (!key) return;
    set((s) => {
      const entries = Object.entries(s.searchCache);
      const trimmed =
        entries.length >= 24 ? Object.fromEntries(entries.slice(-23)) : { ...s.searchCache };
      trimmed[key] = { tracks, collections };
      return { searchCache: trimmed };
    });
  },

  addRecentSearch: (query) => {
    const trimmed = query.trim();
    if (!trimmed) return;
    const lower = trimmed.toLowerCase();
    const next = [
      trimmed,
      ...get().recentSearches.filter((q) => q.toLowerCase() !== lower),
    ].slice(0, MAX_RECENT_SEARCHES);
    set({ recentSearches: next });
    writeStoredRecentSearches(next);
  },

  removeRecentSearch: (query) => {
    const lower = query.trim().toLowerCase();
    const next = get().recentSearches.filter((q) => q.toLowerCase() !== lower);
    set({ recentSearches: next });
    writeStoredRecentSearches(next);
  },

  clearRecentSearches: () => {
    set({ recentSearches: [] });
    writeStoredRecentSearches([]);
  },

  dismissHomeSyncError: () => set({ homeSyncError: null }),

  setLibraryFilter: (libraryFilter) => set({ libraryFilter }),
  setLibrarySearchQuery: (librarySearchQuery) => set({ librarySearchQuery }),
  expandLibrarySection: (section, step = 100) =>
    set((s) => ({
      libraryVisibleCounts: {
        ...s.libraryVisibleCounts,
        [section]: s.libraryVisibleCounts[section] + step,
      },
    })),

  refreshCurrentView: async () => {
    const state = get();
    if (state.lyricsOpen && state.player.current_track) {
      await state.loadLyrics(state.lyrics?.provider ?? null);
      return;
    }
    if (state.activeCollection) {
      await state.openCollection(state.activeCollection.id, state.activeCollection.kind, true);
      return;
    }
    switch (state.activeTab) {
      case 'home':
        await state.loadHome(true);
        return;
      case 'library':
        await state.loadLibrary(true);
        return;
      case 'search': {
        const q = state.searchQuery.trim();
        if (q) {
          try {
            const [tracks, collections] = await bragiApi.searchMusic(q, true);
            state.cacheSearchResults(q, tracks, collections);
          } catch {
            set({ homeSyncError: 'Could not refresh search results.' });
          }
        }
        return;
      }
      default: {
        try {
          const [config, player] = await Promise.all([
            bragiApi.getConfig(),
            bragiApi.getPlayerState(),
          ]);
          set({ config, player });
        } catch {
          // ignore transient sync failures
        }
      }
    }
  },

  loadHome: async (force = false) => {
    if (!force && get().homeShelves.length > 0) return;
    const seq = ++storeCoord.homeRequestSeq;
    set({ homeLoading: true, homeSyncError: null });
    try {
      const shelves = await bragiApi.getHomeFeed(force);
      if (seq !== storeCoord.homeRequestSeq) return;
      set({ homeShelves: shelves });
    } catch {
      if (seq !== storeCoord.homeRequestSeq) return;
      set({ homeSyncError: 'Could not refresh home recommendations.' });
    } finally {
      if (seq === storeCoord.homeRequestSeq) {
        set({ homeLoading: false });
      }
    }
  },

  loadLibrary: async (force = false) => {
    if (!force && get().libraryHydrated && get().libraryData !== null) return;
    if (typeof bragiApi.getLibraryData !== 'function') return;
    const seq = ++storeCoord.libraryRequestSeq;
    set({ libraryLoading: true });
    try {
      const data = await bragiApi.getLibraryData(force);
      if (seq !== storeCoord.libraryRequestSeq) return;
      set({ libraryData: data, libraryHydrated: true });
    } catch {
      // keep existing library data on transient failure
    } finally {
      if (seq === storeCoord.libraryRequestSeq) {
        set({ libraryLoading: false });
      }
    }
  },

  openCollection: async (id, kind, force = false) => {
    const seq = ++storeCoord.collectionRequestSeq;
    set({ lyricsOpen: false, collectionLoading: true });
    try {
      const detail = force
        ? await bragiApi.getCollectionDetail(id, kind, true)
        : await bragiApi.getCollectionDetail(id, kind);
      if (seq !== storeCoord.collectionRequestSeq) return;
      const { activeTab, navHistory, navIndex } = get();
      const next = pushNavEntry(navHistory, navIndex, {
        activeTab,
        activeCollection: detail,
      });
      set({ activeCollection: detail, collectionLoading: false, ...next });
    } catch {
      if (seq !== storeCoord.collectionRequestSeq) return;
      set({ collectionLoading: false, homeSyncError: `Could not load ${kind}.` });
    }
  },

  openArtist: async (artistName, artistId) => {
    const directId = artistId?.trim();
    if (directId && directId.startsWith('UC')) {
      await get().openCollection(directId, 'artist');
      return;
    }

    const cleaned = cleanArtistName(artistName);
    const primary = primaryArtistName(cleaned);
    if (
      !primary ||
      primary.toLowerCase() === 'unknown artist' ||
      primary.toLowerCase() === 'youtube music'
    ) {
      return;
    }

    const seq = ++storeCoord.collectionRequestSeq;
    set({ lyricsOpen: false, collectionLoading: true });
    try {
      const [foundTracks, foundCollections] = await bragiApi.searchMusic(primary);
      if (seq !== storeCoord.collectionRequestSeq) return;
      const lower = primary.toLowerCase();
      const artists = foundCollections.filter((c) => c.kind === 'artist');
      const matchedArtist =
        artists.find((a) => a.title.trim().toLowerCase() === lower) ??
        artists.find((a) => a.title.trim().toLowerCase().includes(lower)) ??
        artists[0];

      const resolvedId =
        matchedArtist?.id ??
        foundTracks.find(
          (t) => t.artist_id && cleanArtistName(t.artist).toLowerCase().includes(lower),
        )?.artist_id ??
        foundTracks.find((t) => Boolean(t.artist_id))?.artist_id ??
        null;

      if (resolvedId) {
        const detail = await bragiApi.getCollectionDetail(resolvedId, 'artist');
        if (seq !== storeCoord.collectionRequestSeq) return;
        const { activeTab, navHistory, navIndex } = get();
        const next = pushNavEntry(navHistory, navIndex, {
          activeTab,
          activeCollection: detail,
        });
        set({ activeCollection: detail, collectionLoading: false, ...next });
        return;
      }

      // Graceful fallback: open search results for the artist if no channel exists
      set({ searchQuery: primary, collectionLoading: false });
      get().setActiveTab('search');
    } catch {
      if (seq !== storeCoord.collectionRequestSeq) return;
      set({ searchQuery: primary, collectionLoading: false });
      get().setActiveTab('search');
    }
  },

  closeCollection: () => {
    storeCoord.collectionRequestSeq += 1;
    const { activeTab, navHistory, navIndex } = get();
    const next = pushNavEntry(navHistory, navIndex, {
      activeTab,
      activeCollection: null,
    });
    set({ activeCollection: null, collectionLoading: false, ...next });
  },

  toggleLikeTrack: async (track) => {
    const { auth, libraryData } = get();
    if (!auth.is_logged_in) {
      set({ authModalOpen: true });
      return;
    }

    const prevLiked = libraryData?.liked_tracks ?? [];
    const prevIndex = prevLiked.findIndex((t) => t.video_id === track.video_id);
    const currentlyLiked = prevIndex >= 0;
    const nextLiked = !currentlyLiked;

    set((s) => {
      const base = s.libraryData;
      const baseLiked = base?.liked_tracks ?? [];
      const nextLikedTracks = nextLiked
        ? [track, ...baseLiked.filter((t) => t.video_id !== track.video_id)]
        : baseLiked.filter((t) => t.video_id !== track.video_id);
      return {
        libraryData: base
          ? { ...base, liked_tracks: nextLikedTracks }
          : {
              liked_tracks: nextLikedTracks,
              playlists: [],
              history: [],
              local_recent: [],
              sync_notice: null,
            },
      };
    });

    try {
      await bragiApi.setTrackLike(track.video_id, nextLiked);
    } catch (err) {
      const errorMsg = extractErrorMessage(err, 'Could not update liked song on YouTube Music.');
      // Roll back only this track's optimistic mutation without clobbering concurrent updates
      set((s) => {
        if (!s.libraryData) {
          return { homeSyncError: errorMsg };
        }
        const curLiked = s.libraryData.liked_tracks;
        let revertedLiked: TrackItem[];
        if (nextLiked) {
          revertedLiked = curLiked.filter((t) => t.video_id !== track.video_id);
        } else if (curLiked.some((t) => t.video_id === track.video_id)) {
          revertedLiked = curLiked;
        } else {
          revertedLiked = curLiked.slice();
          const insertAt = prevIndex >= 0 ? Math.min(prevIndex, revertedLiked.length) : 0;
          revertedLiked.splice(insertAt, 0, track);
        }
        return {
          libraryData: { ...s.libraryData, liked_tracks: revertedLiked },
          homeSyncError: errorMsg,
        };
      });
    }
  },

  handleDeepLink: async (target) => {
    const seq = ++storeCoord.deepLinkRequestSeq;
    const id = target.id.trim();
    if (!id) return;

    if (target.kind === 'track') {
      let track: TrackItem;
      try {
        track = await bragiApi.resolveTrackMetadata(id);
      } catch {
        track = {
          video_id: id,
          title: 'YouTube Music Track',
          artist: 'YouTube Music',
          artist_id: null,
          album: null,
          album_id: null,
          duration_secs: 0,
          thumbnail_url: trackThumbnailFallbackUrl(id),
        };
      }
      if (storeCoord.deepLinkRequestSeq !== seq) return;
      await get().playTrack(track, [track], 0);
      return;
    }

    set({ lyricsOpen: false });
    await get().openCollection(id, target.kind);
  },
});
