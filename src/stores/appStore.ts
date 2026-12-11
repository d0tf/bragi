import { create } from 'zustand';
import { listen } from '@tauri-apps/api/event';
import {
  bragiApi,
  cleanArtistName,
  primaryArtistName,
  trackThumbnailFallbackUrl,
  type LibraryData,
} from '@/lib/tauri';
import type { ShareCollectionKind } from '@/lib/share';
import type {
  AppConfig,
  AuthState,
  CollectionDetail,
  DeepLinkTarget,
  EqPreset,
  EqualizerConfig,
  HomeShelf,
  LyricsProviderId,
  LyricsResult,
  PlayerControlsPatch,
  PlayerStateSnapshot,
  PrivacyStats,
  QualityPreference,
  ShelfItem,
  SponsorSkipEvent,
  TrackItem,
  UpdateCheckResult,
  UpdateProgressEvent,
} from '@/types/bragi';

export type AppUpdateStatus =
  | 'idle'
  | 'checking'
  | 'available'
  | 'up-to-date'
  | 'downloading'
  | 'error';

export type NavTab = 'home' | 'search' | 'library' | 'equalizer' | 'settings';
export type StageMode = 'cover' | 'lyrics';
export type LibraryFilter = 'all' | 'playlists' | 'liked' | 'history';
export type LibrarySection = 'liked' | 'history' | 'recent';

export interface NavEntry {
  activeTab: NavTab;
  activeCollection: CollectionDetail | null;
}

export type ContextMenuTarget =
  | { track: TrackItem; queueIndex?: number }
  | { collection: { id: string; kind: ShareCollectionKind; title: string } };

interface AppStore {
  initialized: boolean;
  activeTab: NavTab;
  navHistory: NavEntry[];
  navIndex: number;
  lyricsOpen: boolean;
  stageMode: StageMode;
  queueOpen: boolean;
  authModalOpen: boolean;
  sidebarCollapsed: boolean;
  uiZoom: number;
  zoomHudValue: number | null;

  config: AppConfig | null;
  builtinPresets: EqPreset[];
  auth: AuthState;
  player: PlayerStateSnapshot;
  privacyStats: PrivacyStats;

  homeShelves: HomeShelf[];
  homeLoading: boolean;
  homeSyncError: string | null;
  activeCollection: CollectionDetail | null;
  collectionLoading: boolean;

  libraryData: LibraryData | null;
  libraryHydrated: boolean;
  libraryLoading: boolean;
  libraryFilter: LibraryFilter;
  librarySearchQuery: string;
  libraryVisibleCounts: Record<LibrarySection, number>;

  searchQuery: string;
  recentSearches: string[];
  searchCache: Record<string, { tracks: TrackItem[]; collections: ShelfItem[] }>;

  lyrics: LyricsResult | null;
  lyricsLoading: boolean;

  shareToast: string | null;
  sponsorToast: SponsorSkipEvent | null;
  seekPreviewSecs: number | null;
  contextMenuTarget: ContextMenuTarget | null;

  updateStatus: AppUpdateStatus;
  availableUpdate: UpdateCheckResult | null;
  updateProgress: UpdateProgressEvent | null;
  updateError: string | null;

  init: () => Promise<void>;
  checkForAppUpdate: (opts?: { silent?: boolean }) => Promise<void>;
  installAppUpdate: () => Promise<void>;
  setSeekPreviewSecs: (secs: number | null) => void;
  setContextMenuTarget: (target: ContextMenuTarget | null) => void;
  copyShareLink: (url: string, label?: string) => Promise<void>;
  setActiveTab: (tab: NavTab) => void;
  navigateBack: () => void;
  navigateForward: () => void;
  setLyricsOpen: (open: boolean) => void;
  openStage: (mode: StageMode) => void;
  setQueueOpen: (open: boolean) => void;
  setAuthModalOpen: (open: boolean) => void;
  toggleSidebar: () => void;
  setUiZoom: (zoom: number, showHud?: boolean) => void;
  stepUiZoom: (delta: number) => void;
  resetUiZoom: () => void;
  setSearchQuery: (query: string) => void;
  cacheSearchResults: (query: string, tracks: TrackItem[], collections: ShelfItem[]) => void;
  addRecentSearch: (query: string) => void;
  removeRecentSearch: (query: string) => void;
  clearRecentSearches: () => void;
  dismissHomeSyncError: () => void;

  setLibraryFilter: (filter: LibraryFilter) => void;
  setLibrarySearchQuery: (query: string) => void;
  expandLibrarySection: (section: LibrarySection, step?: number) => void;
  refreshCurrentView: () => Promise<void>;

  loadHome: (force?: boolean) => Promise<void>;
  loadLibrary: (force?: boolean) => Promise<void>;
  openCollection: (id: string, kind: string, force?: boolean) => Promise<void>;
  openArtist: (artistName: string, artistId?: string | null) => Promise<void>;
  closeCollection: () => void;
  handleDeepLink: (target: DeepLinkTarget) => Promise<void>;

  playTrack: (track: TrackItem, queue?: TrackItem[], queueIndex?: number) => Promise<void>;
  loadMoreRadio: () => Promise<void>;
  playNextInQueue: (track: TrackItem) => Promise<void>;
  addToQueue: (track: TrackItem) => Promise<void>;
  removeFromQueue: (index: number) => Promise<void>;
  reorderQueue: (fromIndex: number, toIndex: number) => Promise<void>;
  clearUpcomingQueue: () => Promise<void>;
  toggleLikeTrack: (track: TrackItem) => Promise<void>;
  playNext: () => Promise<void>;
  playPrev: () => Promise<void>;
  togglePlayPause: () => Promise<void>;
  seekTo: (secs: number) => Promise<void>;
  setVolume: (percent: number, muted?: boolean) => Promise<void>;
  stepVolume: (increase: boolean) => Promise<void>;
  switchQuality: (pref: QualityPreference) => Promise<void>;
  toggleShuffle: () => Promise<void>;
  cycleRepeat: () => Promise<void>;

  updateConfig: (next: AppConfig) => Promise<void>;
  updateEqualizer: (eq: EqualizerConfig) => Promise<boolean>;
  loadLyrics: (forcedProvider?: LyricsProviderId | null) => Promise<void>;
  undoSponsorSkip: () => Promise<void>;
  dismissSponsorToast: () => void;
  refreshPrivacyStats: () => Promise<void>;
}

const DEFAULT_PLAYER: PlayerStateSnapshot = {
  current_track: null,
  is_playing: false,
  is_buffering: false,
  position_secs: 0,
  duration_secs: 0,
  volume_percent: 65,
  is_muted: false,
  repeat_mode: 'off',
  shuffle: false,
  active_stream: null,
  available_streams: [],
  queue: [],
  queue_index: 0,
  sponsor_segments: [],
  error_message: null,
};

const MIN_UI_ZOOM = 0.8;
const MAX_UI_ZOOM = 1.5;

function clampZoom(z: number): number {
  const clamped = Math.min(MAX_UI_ZOOM, Math.max(MIN_UI_ZOOM, z));
  return Math.round(clamped * 100) / 100;
}

function getSafeStorage(): Storage | null {
  try {
    if (typeof window === 'undefined') return null;
    return window.localStorage ?? null;
  } catch {
    return null;
  }
}

const VALID_NAV_TABS: readonly NavTab[] = ['home', 'search', 'library', 'equalizer', 'settings'];

function readStoredActiveTab(): NavTab {
  try {
    const raw = getSafeStorage()?.getItem('bragi-active-tab');
    if (raw && (VALID_NAV_TABS as readonly string[]).includes(raw)) {
      return raw as NavTab;
    }
    return 'home';
  } catch {
    return 'home';
  }
}

function writeStoredActiveTab(tab: NavTab) {
  try {
    getSafeStorage()?.setItem('bragi-active-tab', tab);
  } catch {
    // ignore storage errors
  }
}

function readStoredQueueOpen(): boolean {
  try {
    return getSafeStorage()?.getItem('bragi-queue-open') === '1';
  } catch {
    return false;
  }
}

function writeStoredQueueOpen(open: boolean) {
  try {
    getSafeStorage()?.setItem('bragi-queue-open', open ? '1' : '0');
  } catch {
    // ignore storage errors
  }
}

function readStoredSidebarCollapsed(): boolean {
  try {
    return getSafeStorage()?.getItem('bragi-sidebar-collapsed') === '1';
  } catch {
    return false;
  }
}

function readStoredUiZoom(): number {
  try {
    const raw = Number(getSafeStorage()?.getItem('bragi-ui-zoom'));
    return Number.isFinite(raw) && raw > 0 ? clampZoom(raw) : 1;
  } catch {
    return 1;
  }
}

const MAX_RECENT_SEARCHES = 8;

function readStoredRecentSearches(): string[] {
  try {
    const raw = getSafeStorage()?.getItem('bragi-recent-searches');
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter((x): x is string => typeof x === 'string' && x.trim().length > 0)
      .slice(0, MAX_RECENT_SEARCHES);
  } catch {
    return [];
  }
}

function writeStoredRecentSearches(items: string[]) {
  try {
    getSafeStorage()?.setItem('bragi-recent-searches', JSON.stringify(items));
  } catch {
    // ignore storage errors
  }
}

let shareToastTimer: ReturnType<typeof setTimeout> | null = null;
let zoomHudTimer: ReturnType<typeof setTimeout> | null = null;
let sponsorTimer: ReturnType<typeof setTimeout> | null = null;
let collectionRequestSeq = 0;
let deepLinkRequestSeq = 0;
let lyricsRequestSeq = 0;
let eqUpdateSeq = 0;
let homeRequestSeq = 0;
let libraryRequestSeq = 0;
let configUpdateSeq = 0;
let updateCheckSeq = 0;
let playbackRequestSeq = 0;
let lastAutoLyricsVideoId: string | null = null;
let seekFlightCount = 0;
let seekGraceUntilMs = 0;

const MAX_NAV_HISTORY = 50;

function applyControlsPatch(
  s: AppStore,
  patch: PlayerControlsPatch,
): Partial<AppStore> {
  const nextConfig =
    s.config && s.config.precise_volume.saved_volume !== patch.volume_percent
      ? {
          ...s.config,
          precise_volume: {
            ...s.config.precise_volume,
            saved_volume: patch.volume_percent,
          },
        }
      : undefined;
  return {
    player: {
      ...s.player,
      is_playing: patch.is_playing,
      is_buffering: patch.is_buffering,
      position_secs: patch.position_secs,
      duration_secs: patch.duration_secs,
      volume_percent: patch.volume_percent,
      is_muted: patch.is_muted,
      repeat_mode: patch.repeat_mode,
      shuffle: patch.shuffle,
      error_message: patch.error_message,
    },
    ...(nextConfig ? { config: nextConfig } : {}),
  };
}

function pushNavEntry(
  history: NavEntry[],
  index: number,
  entry: NavEntry,
): { navHistory: NavEntry[]; navIndex: number } {
  const current = history[index];
  if (
    current &&
    current.activeTab === entry.activeTab &&
    current.activeCollection?.id === entry.activeCollection?.id
  ) {
    if (current.activeCollection === entry.activeCollection) {
      return { navHistory: history, navIndex: index };
    }
    const updated = history.slice();
    updated[index] = entry;
    return { navHistory: updated, navIndex: index };
  }
  const truncated = history.slice(0, index + 1);
  truncated.push(entry);
  if (truncated.length > MAX_NAV_HISTORY) {
    truncated.shift();
  }
  return { navHistory: truncated, navIndex: truncated.length - 1 };
}

const INITIAL_ACTIVE_TAB: NavTab = readStoredActiveTab();

export const useAppStore = create<AppStore>((set, get) => ({
  initialized: false,
  activeTab: INITIAL_ACTIVE_TAB,
  navHistory: [{ activeTab: INITIAL_ACTIVE_TAB, activeCollection: null }],
  navIndex: 0,
  lyricsOpen: false,
  stageMode: 'lyrics',
  queueOpen: readStoredQueueOpen(),
  authModalOpen: false,
  sidebarCollapsed: readStoredSidebarCollapsed(),
  uiZoom: readStoredUiZoom(),
  zoomHudValue: null,

  config: null,
  builtinPresets: [],
  auth: {
    is_logged_in: false,
    account_name: null,
    account_handle: null,
    avatar_url: null,
  },
  player: DEFAULT_PLAYER,
  privacyStats: { telemetry_blocked: 0, params_stripped: 0, ads_pruned: 0 },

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

  lyrics: null,
  lyricsLoading: false,

  shareToast: null,
  sponsorToast: null,
  seekPreviewSecs: null,
  contextMenuTarget: null,

  updateStatus: 'idle',
  availableUpdate: null,
  updateProgress: null,
  updateError: null,

  setSeekPreviewSecs: (secs) => set({ seekPreviewSecs: secs }),
  setContextMenuTarget: (target) => set({ contextMenuTarget: target }),
  copyShareLink: async (url, label = 'Link copied') => {
    try {
      await navigator.clipboard?.writeText(url);
      set({ shareToast: label });
      if (shareToastTimer) clearTimeout(shareToastTimer);
      shareToastTimer = setTimeout(() => set({ shareToast: null }), 2200);
    } catch {
      // Clipboard API unavailable or denied
    }
  },

  init: async () => {
    if (get().initialized) return;
    if (seekFlightCount === 0) seekGraceUntilMs = 0;
    lastAutoLyricsVideoId = null;
    set({ initialized: true });

    let configUpdatedByEvent = false;
    let authUpdatedByEvent = false;
    let authReloadTriggeredByEvent = false;
    let playerUpdatedByEvent = false;

    const drainPendingDeepLink = async () => {
      if (typeof bragiApi.takePendingDeepLink !== 'function') return;
      try {
        const target = await bragiApi.takePendingDeepLink();
        if (target) {
          await get().handleDeepLink(target);
        }
      } catch {
        // ignore deep-link drain failures
      }
    };

    // Subscribe to Rust backend events before fetching initial state so startup events aren't missed
    const listenerResults = await Promise.allSettled([
      listen<{
        position_secs: number;
        duration_secs: number;
        is_playing: boolean;
        is_buffering: boolean;
      }>('player:tick', (ev) => {
        const ignoreStalePos = seekFlightCount > 0 || Date.now() < seekGraceUntilMs;
        set((s) => ({
          player: {
            ...s.player,
            position_secs: ignoreStalePos ? s.player.position_secs : ev.payload.position_secs,
            duration_secs: ev.payload.duration_secs || s.player.duration_secs,
            is_playing: ev.payload.is_playing,
            is_buffering: ev.payload.is_buffering,
          },
        }));
      }),

      listen<PlayerControlsPatch>('player:controls', (ev) => {
        set((s) => applyControlsPatch(s, ev.payload));
      }),

      listen<PlayerStateSnapshot>('player:state', (ev) => {
        playerUpdatedByEvent = true;
        const state = get();
        const prevId = state.player.current_track?.video_id;
        const nextId = ev.payload.current_track?.video_id;
        const nextConfig =
          state.config && state.config.precise_volume.saved_volume !== ev.payload.volume_percent
            ? {
                ...state.config,
                precise_volume: {
                  ...state.config.precise_volume,
                  saved_volume: ev.payload.volume_percent,
                },
              }
            : undefined;
        if (prevId !== nextId) {
          lyricsRequestSeq += 1;
          lastAutoLyricsVideoId = null;
          seekGraceUntilMs = 0;
          if (sponsorTimer) {
            clearTimeout(sponsorTimer);
            sponsorTimer = null;
          }
          set({
            player: ev.payload,
            lyrics: null,
            lyricsLoading: false,
            sponsorToast: null,
            seekPreviewSecs: null,
            ...(nextConfig ? { config: nextConfig } : {}),
          });
          if (nextId && state.lyricsOpen) {
            void get().loadLyrics();
          }
        } else {
          set({
            player: ev.payload,
            ...(nextConfig ? { config: nextConfig } : {}),
          });
        }
      }),

      listen<AppConfig>('config:updated', (ev) => {
        configUpdatedByEvent = true;
        document.documentElement.dataset.theme = ev.payload.appearance.theme;
        set({ config: ev.payload });
      }),

      listen<AuthState>('auth:state-changed', (ev) => {
        authUpdatedByEvent = true;
        const prevAuth = get().auth;
        const identityChanged =
          prevAuth.is_logged_in !== ev.payload.is_logged_in ||
          (prevAuth.account_handle ?? null) !== (ev.payload.account_handle ?? null);
        if (identityChanged) {
          authReloadTriggeredByEvent = true;
          set({ auth: ev.payload, libraryHydrated: false });
          void get().loadHome(true);
          void get().loadLibrary(true);
        } else {
          set({ auth: ev.payload });
        }
      }),

      listen<SponsorSkipEvent>('sponsorblock:skipped', (ev) => {
        const show = get().config?.sponsorblock.show_skip_toast ?? true;
        if (!show) return;
        set({ sponsorToast: ev.payload });
        if (sponsorTimer) clearTimeout(sponsorTimer);
        sponsorTimer = setTimeout(() => set({ sponsorToast: null }), 5500);
      }),

      listen('bragi:deep-link', () => {
        void drainPendingDeepLink();
      }),

      listen<UpdateProgressEvent>('updater:progress', (ev) => {
        set({ updateProgress: ev.payload });
      }),
    ]);

    for (const res of listenerResults) {
      if (res.status === 'rejected') {
        console.error('Failed to subscribe to Tauri event:', res.reason);
      }
    }

    try {
      const [config, builtinPresets, auth, player, privacyStats] = await Promise.all([
        bragiApi.getConfig(),
        bragiApi.getBuiltinEqPresets(),
        bragiApi.getAuthState(),
        bragiApi.getPlayerState(),
        bragiApi.getPrivacyStats(),
      ]);
      if (!configUpdatedByEvent) {
        document.documentElement.dataset.theme = config.appearance.theme;
      }
      set({
        builtinPresets,
        privacyStats,
        ...(configUpdatedByEvent ? {} : { config }),
        ...(authUpdatedByEvent ? {} : { auth }),
        ...(playerUpdatedByEvent ? {} : { player }),
      });
    } catch (e) {
      console.error('Failed to bootstrap Bragi state:', e);
    }

    if (!authReloadTriggeredByEvent) {
      void get().loadHome();
      void get().loadLibrary();
    }
    void drainPendingDeepLink();

    // Non-blocking silent check for signed GitHub Releases updates after startup settles
    setTimeout(() => {
      void get().checkForAppUpdate({ silent: true });
    }, 4000);
  },

  checkForAppUpdate: async (opts) => {
    const silent = opts?.silent === true;
    const currentStatus = get().updateStatus;
    if (currentStatus === 'checking' || currentStatus === 'downloading') return;
    if (typeof bragiApi.checkForUpdate !== 'function') return;

    const seq = ++updateCheckSeq;
    if (!silent) {
      set({ updateStatus: 'checking', updateError: null });
    }
    try {
      const result = await bragiApi.checkForUpdate();
      if (seq !== updateCheckSeq || get().updateStatus === 'downloading') return;
      if (result.available && result.version) {
        set({
          updateStatus: 'available',
          availableUpdate: result,
          updateError: null,
        });
      } else if (!silent) {
        set({
          updateStatus: 'up-to-date',
          availableUpdate: null,
          updateError: null,
        });
      }
    } catch (err) {
      if (silent || seq !== updateCheckSeq || get().updateStatus === 'downloading') return;
      const msg =
        err instanceof Error
          ? err.message
          : typeof err === 'string'
            ? err
            : 'Could not check for updates.';
      set({
        updateStatus: 'error',
        updateError: msg,
      });
    }
  },

  installAppUpdate: async () => {
    if (get().updateStatus === 'downloading') return;
    if (typeof bragiApi.installUpdate !== 'function') return;
    updateCheckSeq += 1;
    set({
      updateStatus: 'downloading',
      updateProgress: { downloaded: 0, total: null },
      updateError: null,
    });
    try {
      await bragiApi.installUpdate();
    } catch (err) {
      const msg =
        err instanceof Error
          ? err.message
          : typeof err === 'string'
            ? err
            : 'Update installation failed.';
      set({
        updateStatus: 'error',
        updateProgress: null,
        updateError: msg,
      });
    }
  },

  handleDeepLink: async (target) => {
    const seq = ++deepLinkRequestSeq;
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
      if (deepLinkRequestSeq !== seq) return;
      await get().playTrack(track, [track], 0);
      return;
    }

    set({ lyricsOpen: false });
    await get().openCollection(id, target.kind);
  },

  setActiveTab: (tab) => {
    collectionRequestSeq += 1;
    const { navHistory, navIndex } = get();
    const next = pushNavEntry(navHistory, navIndex, { activeTab: tab, activeCollection: null });
    writeStoredActiveTab(tab);
    set({ activeTab: tab, activeCollection: null, collectionLoading: false, ...next });
  },
  navigateBack: () => {
    const {
      authModalOpen,
      lyricsOpen,
      collectionLoading,
      navHistory,
      navIndex,
      activeCollection,
      activeTab,
    } = get();
    if (authModalOpen) {
      set({ authModalOpen: false });
      return;
    }
    if (lyricsOpen) {
      set({ lyricsOpen: false });
      return;
    }
    if (collectionLoading) {
      collectionRequestSeq += 1;
      set({ collectionLoading: false });
      return;
    }
    if (navIndex > 0) {
      collectionRequestSeq += 1;
      const targetIndex = navIndex - 1;
      const target = navHistory[targetIndex];
      writeStoredActiveTab(target.activeTab);
      set({
        activeTab: target.activeTab,
        activeCollection: target.activeCollection,
        collectionLoading: false,
        navIndex: targetIndex,
      });
      return;
    }
    if (activeCollection) {
      collectionRequestSeq += 1;
      set({ activeCollection: null, collectionLoading: false });
      return;
    }
    if (activeTab !== 'home') {
      collectionRequestSeq += 1;
      writeStoredActiveTab('home');
      set({ activeTab: 'home', activeCollection: null, collectionLoading: false });
    }
  },
  navigateForward: () => {
    const { navHistory, navIndex } = get();
    if (navIndex < navHistory.length - 1) {
      collectionRequestSeq += 1;
      const targetIndex = navIndex + 1;
      const target = navHistory[targetIndex];
      writeStoredActiveTab(target.activeTab);
      set({
        authModalOpen: false,
        lyricsOpen: false,
        activeTab: target.activeTab,
        activeCollection: target.activeCollection,
        collectionLoading: false,
        navIndex: targetIndex,
      });
    }
  },
  setLyricsOpen: (open) => {
    set({ lyricsOpen: open, ...(open ? { stageMode: 'lyrics' as StageMode } : {}) });
    if (open && !get().lyrics && get().player.current_track) {
      void get().loadLyrics();
    }
  },
  openStage: (mode) => {
    set({ lyricsOpen: true, stageMode: mode });
    if (mode === 'lyrics' && !get().lyrics && get().player.current_track) {
      void get().loadLyrics();
    }
  },
  setQueueOpen: (open) => {
    writeStoredQueueOpen(open);
    set({ queueOpen: open });
  },
  setAuthModalOpen: (open) => set({ authModalOpen: open }),
  toggleSidebar: () => {
    const next = !get().sidebarCollapsed;
    set({ sidebarCollapsed: next });
    try {
      getSafeStorage()?.setItem('bragi-sidebar-collapsed', next ? '1' : '0');
    } catch {
      // ignore storage errors
    }
  },
  setUiZoom: (zoom, showHud = true) => {
    const next = clampZoom(zoom);
    set({ uiZoom: next, ...(showHud ? { zoomHudValue: Math.round(next * 100) } : {}) });
    try {
      getSafeStorage()?.setItem('bragi-ui-zoom', String(next));
    } catch {
      // ignore storage errors
    }
    if (showHud) {
      if (zoomHudTimer) clearTimeout(zoomHudTimer);
      zoomHudTimer = setTimeout(() => set({ zoomHudValue: null }), 1200);
    }
  },
  stepUiZoom: (delta) => {
    get().setUiZoom(get().uiZoom + delta, true);
  },
  resetUiZoom: () => {
    get().setUiZoom(1, true);
  },
  setSearchQuery: (query) => set({ searchQuery: query }),
  cacheSearchResults: (query, tracks, collections) => {
    const key = query.trim().toLowerCase();
    if (!key) return;
    set((s) => {
      const entries = Object.entries(s.searchCache);
      const trimmed = entries.length >= 24 ? Object.fromEntries(entries.slice(-23)) : { ...s.searchCache };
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
    const seq = ++homeRequestSeq;
    set({ homeLoading: true, homeSyncError: null });
    try {
      const shelves = await bragiApi.getHomeFeed(force);
      if (seq !== homeRequestSeq) return;
      set({ homeShelves: shelves });
    } catch {
      if (seq !== homeRequestSeq) return;
      set({ homeSyncError: 'Could not refresh home recommendations.' });
    } finally {
      if (seq === homeRequestSeq) {
        set({ homeLoading: false });
      }
    }
  },

  loadLibrary: async (force = false) => {
    if (!force && get().libraryHydrated && get().libraryData !== null) return;
    if (typeof bragiApi.getLibraryData !== 'function') return;
    const seq = ++libraryRequestSeq;
    set({ libraryLoading: true });
    try {
      const data = await bragiApi.getLibraryData(force);
      if (seq !== libraryRequestSeq) return;
      set({ libraryData: data, libraryHydrated: true });
    } catch {
      // keep existing library data on transient failure
    } finally {
      if (seq === libraryRequestSeq) {
        set({ libraryLoading: false });
      }
    }
  },

  openCollection: async (id, kind, force = false) => {
    const seq = ++collectionRequestSeq;
    set({ lyricsOpen: false, collectionLoading: true });
    try {
      const detail = force
        ? await bragiApi.getCollectionDetail(id, kind, true)
        : await bragiApi.getCollectionDetail(id, kind);
      if (seq !== collectionRequestSeq) return;
      const { activeTab, navHistory, navIndex } = get();
      const next = pushNavEntry(navHistory, navIndex, {
        activeTab,
        activeCollection: detail,
      });
      set({ activeCollection: detail, collectionLoading: false, ...next });
    } catch {
      if (seq !== collectionRequestSeq) return;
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

    const seq = ++collectionRequestSeq;
    set({ lyricsOpen: false, collectionLoading: true });
    try {
      const [foundTracks, foundCollections] = await bragiApi.searchMusic(primary);
      if (seq !== collectionRequestSeq) return;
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
        if (seq !== collectionRequestSeq) return;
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
      if (seq !== collectionRequestSeq) return;
      set({ searchQuery: primary, collectionLoading: false });
      get().setActiveTab('search');
    }
  },
  closeCollection: () => {
    collectionRequestSeq += 1;
    const { activeTab, navHistory, navIndex } = get();
    const next = pushNavEntry(navHistory, navIndex, {
      activeTab,
      activeCollection: null,
    });
    set({ activeCollection: null, collectionLoading: false, ...next });
  },

  playTrack: async (track, queue, queueIndex) => {
    const seq = ++playbackRequestSeq;
    if (get().player.current_track?.video_id !== track.video_id) {
      lyricsRequestSeq += 1;
      lastAutoLyricsVideoId = null;
    }
    const lyricsSeqBefore = lyricsRequestSeq;
    seekGraceUntilMs = 0;
    set({ lyrics: null, lyricsLoading: false, seekPreviewSecs: null });
    try {
      const snap = await bragiApi.playTrack(track, queue, queueIndex);
      if (seq !== playbackRequestSeq) return;
      set({ player: snap });
      const loadedId = snap.current_track?.video_id;
      const alreadyAutoLoaded =
        Boolean(loadedId) &&
        lastAutoLyricsVideoId === loadedId &&
        lyricsRequestSeq > lyricsSeqBefore;
      if (loadedId && !alreadyAutoLoaded) {
        void get().loadLyrics();
      }
      void get().refreshPrivacyStats();
    } catch (err) {
      if (seq !== playbackRequestSeq) return;
      console.error('Playback error:', err);
    }
  },

  loadMoreRadio: async () => {
    try {
      const snap = await bragiApi.loadMoreRadio();
      set({ player: snap });
    } catch (err) {
      console.error('Failed to discover more radio tracks:', err);
    }
  },

  playNextInQueue: async (track) => {
    if (!get().player.current_track) {
      await get().playTrack(track);
      return;
    }
    try {
      const snap = await bragiApi.enqueueTrack(track, true);
      set({ player: snap });
    } catch (err) {
      console.error('Failed to enqueue track next:', err);
    }
  },

  addToQueue: async (track) => {
    if (!get().player.current_track) {
      await get().playTrack(track);
      return;
    }
    try {
      const snap = await bragiApi.enqueueTrack(track, false);
      set({ player: snap });
    } catch (err) {
      console.error('Failed to add track to queue:', err);
    }
  },

  removeFromQueue: async (index) => {
    try {
      const snap = await bragiApi.removeFromQueue(index);
      set({ player: snap });
    } catch (err) {
      console.error('Failed to remove track from queue:', err);
    }
  },

  reorderQueue: async (fromIndex, toIndex) => {
    if (fromIndex === toIndex) return;
    try {
      const snap = await bragiApi.reorderQueue(fromIndex, toIndex);
      set({ player: snap });
    } catch (err) {
      console.error('Failed to reorder queue:', err);
    }
  },

  clearUpcomingQueue: async () => {
    try {
      const snap = await bragiApi.clearUpcomingQueue();
      set({ player: snap });
    } catch (err) {
      console.error('Failed to clear upcoming queue:', err);
    }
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
      const errorMsg =
        err instanceof Error
          ? err.message
          : typeof err === 'string'
            ? err
            : 'Could not update liked song on YouTube Music.';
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

  playNext: async () => {
    const seq = ++playbackRequestSeq;
    const prevId = get().player.current_track?.video_id;
    const lyricsSeqBefore = lyricsRequestSeq;
    try {
      const snap = await bragiApi.playNextTrack();
      if (seq !== playbackRequestSeq) return;
      const nextId = snap.current_track?.video_id;
      const trackChanged = prevId !== nextId;
      const alreadyAutoLoaded =
        Boolean(nextId) &&
        lastAutoLyricsVideoId === nextId &&
        lyricsRequestSeq > lyricsSeqBefore;
      if (trackChanged && !alreadyAutoLoaded) {
        lyricsRequestSeq += 1;
        lastAutoLyricsVideoId = null;
        seekGraceUntilMs = 0;
      }
      set({
        player: snap,
        ...(trackChanged && !alreadyAutoLoaded
          ? { lyrics: null, lyricsLoading: false, seekPreviewSecs: null }
          : trackChanged
            ? { seekPreviewSecs: null }
            : {}),
      });
      if (trackChanged && nextId && !alreadyAutoLoaded) {
        void get().loadLyrics();
      }
      if (trackChanged && nextId) {
        void get().refreshPrivacyStats();
      }
    } catch (err) {
      if (seq !== playbackRequestSeq) return;
      console.error('Failed to advance to next track:', err);
    }
  },

  playPrev: async () => {
    const seq = ++playbackRequestSeq;
    const prevId = get().player.current_track?.video_id;
    const lyricsSeqBefore = lyricsRequestSeq;
    try {
      const snap = await bragiApi.playPreviousTrack();
      if (seq !== playbackRequestSeq) return;
      const nextId = snap.current_track?.video_id;
      const trackChanged = prevId !== nextId;
      const alreadyAutoLoaded =
        Boolean(nextId) &&
        lastAutoLyricsVideoId === nextId &&
        lyricsRequestSeq > lyricsSeqBefore;
      if (trackChanged && !alreadyAutoLoaded) {
        lyricsRequestSeq += 1;
        lastAutoLyricsVideoId = null;
        seekGraceUntilMs = 0;
      }
      set({
        player: snap,
        ...(trackChanged && !alreadyAutoLoaded
          ? { lyrics: null, lyricsLoading: false, seekPreviewSecs: null }
          : trackChanged
            ? { seekPreviewSecs: null }
            : {}),
      });
      if (trackChanged && nextId && !alreadyAutoLoaded) {
        void get().loadLyrics();
      }
      if (trackChanged && nextId) {
        void get().refreshPrivacyStats();
      }
    } catch (err) {
      if (seq !== playbackRequestSeq) return;
      console.error('Failed to go to previous track:', err);
    }
  },

  togglePlayPause: async () => {
    try {
      const patch = await bragiApi.togglePlayPause();
      set((s) => applyControlsPatch(s, patch));
    } catch (err) {
      console.error('Failed to toggle play/pause:', err);
    }
  },

  seekTo: async (secs) => {
    seekFlightCount += 1;
    seekGraceUntilMs = Date.now() + 350;
    set((s) => ({
      seekPreviewSecs: null,
      player: { ...s.player, position_secs: secs },
    }));
    try {
      const patch = await bragiApi.seekTo(secs);
      set((s) => applyControlsPatch(s, patch));
    } catch (err) {
      console.error('Seek failed:', err);
    } finally {
      seekFlightCount = Math.max(0, seekFlightCount - 1);
      seekGraceUntilMs = Date.now() + 120;
    }
  },

  setVolume: async (percent, muted) => {
    try {
      const patch = await bragiApi.setVolume(percent, muted);
      set((s) => applyControlsPatch(s, patch));
    } catch (err) {
      console.error('Failed to set volume:', err);
    }
  },

  stepVolume: async (increase) => {
    try {
      const patch = await bragiApi.stepPreciseVolume(increase);
      set((s) => applyControlsPatch(s, patch));
    } catch (err) {
      console.error('Failed to step volume:', err);
    }
  },

  switchQuality: async (pref) => {
    try {
      const snap = await bragiApi.switchAudioQuality(pref);
      set({ player: snap });
    } catch (err) {
      set({
        homeSyncError:
          err instanceof Error
            ? err.message
            : typeof err === 'string'
              ? err
              : 'Could not switch audio quality.',
      });
    }
  },

  toggleShuffle: async () => {
    try {
      const snap = await bragiApi.setRepeatShuffle(undefined, !get().player.shuffle);
      set({ player: snap });
    } catch (err) {
      console.error('Failed to toggle shuffle:', err);
    }
  },

  cycleRepeat: async () => {
    const cur = get().player.repeat_mode;
    const next = cur === 'off' ? 'all' : cur === 'all' ? 'one' : 'off';
    try {
      const snap = await bragiApi.setRepeatShuffle(next, undefined);
      set({ player: snap });
    } catch (err) {
      console.error('Failed to cycle repeat mode:', err);
    }
  },

  updateConfig: async (next) => {
    const seq = ++configUpdateSeq;
    const prev = get().config;
    document.documentElement.dataset.theme = next.appearance.theme;
    set({ config: next });
    try {
      const saved = await bragiApi.updateConfig(next);
      if (seq === configUpdateSeq) {
        document.documentElement.dataset.theme = saved.appearance.theme;
        set({ config: saved });
      }
    } catch (err) {
      if (seq === configUpdateSeq) {
        if (prev) {
          document.documentElement.dataset.theme = prev.appearance.theme;
        }
        set({
          config: prev,
          homeSyncError:
            err instanceof Error
              ? err.message
              : typeof err === 'string'
                ? err
                : 'Could not save settings.',
        });
      }
    }
  },

  updateEqualizer: async (eq) => {
    const seq = ++eqUpdateSeq;
    const prevEq = get().config?.equalizer;
    set((s) => (s.config ? { config: { ...s.config, equalizer: eq } } : {}));
    try {
      const saved = await bragiApi.updateEqualizer(eq);
      if (seq === eqUpdateSeq) {
        set((s) => (s.config ? { config: { ...s.config, equalizer: saved ?? eq } } : {}));
      }
      return true;
    } catch (err) {
      if (seq === eqUpdateSeq) {
        set((s) => ({
          ...(s.config && prevEq ? { config: { ...s.config, equalizer: prevEq } } : {}),
          homeSyncError:
            err instanceof Error
              ? err.message
              : typeof err === 'string'
                ? err
                : 'Could not save equalizer settings.',
        }));
      }
      return false;
    }
  },

  loadLyrics: async (forcedProvider = null) => {
    const { player } = get();
    const track = player.current_track;
    if (!track) return;
    if (forcedProvider === null) {
      lastAutoLyricsVideoId = track.video_id;
    }
    const durationSecs = Math.round(
      Math.max(player.duration_secs || 0, track.duration_secs || 0),
    );
    const reqId = ++lyricsRequestSeq;
    set({ lyricsLoading: true });
    try {
      const res = await bragiApi.getSyncedLyrics({
        videoId: track.video_id,
        title: track.title,
        artist: track.artist,
        album: track.album,
        durationSecs,
        forcedProvider,
      });
      // Guard against stale track or superseded provider responses
      if (
        reqId === lyricsRequestSeq &&
        get().player.current_track?.video_id === track.video_id
      ) {
        set({ lyrics: res, lyricsLoading: false });
      }
    } catch (err) {
      console.error('Failed to load lyrics:', err);
    } finally {
      if (reqId === lyricsRequestSeq && get().lyricsLoading) {
        set({ lyricsLoading: false });
      }
    }
  },

  undoSponsorSkip: async () => {
    const toast = get().sponsorToast;
    if (!toast) return;
    set({ sponsorToast: null });
    try {
      await bragiApi.undoSponsorSkip(toast.uuid, toast.from_secs);
    } catch (err) {
      console.error('Failed to undo sponsor skip:', err);
    }
  },

  dismissSponsorToast: () => set({ sponsorToast: null }),

  refreshPrivacyStats: async () => {
    try {
      const stats = await bragiApi.getPrivacyStats();
      set({ privacyStats: stats });
    } catch {
      // ignore
    }
  },
}));
