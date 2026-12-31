import type { ShareCollectionKind } from '@/lib/share';
import type { LibraryData } from '@/lib/tauri';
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
  PlayerStateSnapshot,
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

export interface NavigationSlice {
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
}

export interface PlayerSlice {
  player: PlayerStateSnapshot;
  seekPreviewSecs: number | null;
  sponsorToast: SponsorSkipEvent | null;

  setSeekPreviewSecs: (secs: number | null) => void;
  playTrack: (track: TrackItem, queue?: TrackItem[], queueIndex?: number) => Promise<void>;
  loadMoreRadio: () => Promise<void>;
  playNextInQueue: (track: TrackItem) => Promise<void>;
  addToQueue: (track: TrackItem) => Promise<void>;
  removeFromQueue: (index: number) => Promise<void>;
  reorderQueue: (fromIndex: number, toIndex: number) => Promise<void>;
  clearUpcomingQueue: () => Promise<void>;
  playNext: () => Promise<void>;
  playPrev: () => Promise<void>;
  togglePlayPause: () => Promise<void>;
  seekTo: (secs: number) => Promise<void>;
  setVolume: (percent: number, muted?: boolean) => Promise<void>;
  stepVolume: (increase: boolean) => Promise<void>;
  switchQuality: (pref: QualityPreference) => Promise<void>;
  toggleShuffle: () => Promise<void>;
  cycleRepeat: () => Promise<void>;
  undoSponsorSkip: () => Promise<void>;
  dismissSponsorToast: () => void;
}

export interface BrowseSlice {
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

  shareToast: string | null;
  contextMenuTarget: ContextMenuTarget | null;

  setContextMenuTarget: (target: ContextMenuTarget | null) => void;
  copyShareLink: (url: string, label?: string) => Promise<void>;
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
  toggleLikeTrack: (track: TrackItem) => Promise<void>;
  handleDeepLink: (target: DeepLinkTarget) => Promise<void>;
}

export interface LyricsSlice {
  lyrics: LyricsResult | null;
  lyricsLoading: boolean;
  loadLyrics: (forcedProvider?: LyricsProviderId | null) => Promise<void>;
}

export interface ConfigSlice {
  config: AppConfig | null;
  builtinPresets: EqPreset[];
  auth: AuthState;

  updateConfig: (next: AppConfig) => Promise<void>;
  updateEqualizer: (eq: EqualizerConfig) => Promise<boolean>;
}

export interface UpdaterSlice {
  updateStatus: AppUpdateStatus;
  availableUpdate: UpdateCheckResult | null;
  updateProgress: UpdateProgressEvent | null;
  updateError: string | null;
  dismissedUpdateVersion: string | null;

  checkForAppUpdate: (opts?: { silent?: boolean }) => Promise<void>;
  installAppUpdate: () => Promise<void>;
  dismissUpdateToast: () => void;
}

export type AppStore = NavigationSlice &
  PlayerSlice &
  BrowseSlice &
  LyricsSlice &
  ConfigSlice &
  UpdaterSlice & {
    initialized: boolean;
    init: () => Promise<void>;
  };
