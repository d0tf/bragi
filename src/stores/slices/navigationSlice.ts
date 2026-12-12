import type { StateCreator } from 'zustand';
import type { AppStore, NavigationSlice, NavTab, StageMode } from './types';
import {
  clampZoom,
  getSafeStorage,
  pushNavEntry,
  readStoredActiveTab,
  readStoredQueueOpen,
  readStoredSidebarCollapsed,
  readStoredUiZoom,
  storeCoord,
  writeStoredActiveTab,
  writeStoredQueueOpen,
} from './utils';

const INITIAL_ACTIVE_TAB: NavTab = readStoredActiveTab();

export const createNavigationSlice: StateCreator<AppStore, [], [], NavigationSlice> = (
  set,
  get,
) => ({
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

  setActiveTab: (tab) => {
    storeCoord.collectionRequestSeq += 1;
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
      storeCoord.collectionRequestSeq += 1;
      set({ collectionLoading: false });
      return;
    }
    if (navIndex > 0) {
      storeCoord.collectionRequestSeq += 1;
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
      storeCoord.collectionRequestSeq += 1;
      set({ activeCollection: null, collectionLoading: false });
      return;
    }
    if (activeTab !== 'home') {
      storeCoord.collectionRequestSeq += 1;
      writeStoredActiveTab('home');
      set({ activeTab: 'home', activeCollection: null, collectionLoading: false });
    }
  },

  navigateForward: () => {
    const { navHistory, navIndex } = get();
    if (navIndex < navHistory.length - 1) {
      storeCoord.collectionRequestSeq += 1;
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
      if (storeCoord.zoomHudTimer) clearTimeout(storeCoord.zoomHudTimer);
      storeCoord.zoomHudTimer = setTimeout(() => set({ zoomHudValue: null }), 1200);
    }
  },

  stepUiZoom: (delta) => {
    get().setUiZoom(get().uiZoom + delta, true);
  },

  resetUiZoom: () => {
    get().setUiZoom(1, true);
  },
});
