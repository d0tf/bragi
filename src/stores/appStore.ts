import { create } from 'zustand';
import { listen } from '@tauri-apps/api/event';
import { bragiApi } from '@/lib/tauri';
import type {
  AppConfig,
  AuthState,
  PlayerControlsPatch,
  PlayerStateSnapshot,
  SponsorSkipEvent,
  UpdateProgressEvent,
} from '@/types/bragi';
import { createBrowseSlice } from './slices/browseSlice';
import { createConfigSlice } from './slices/configSlice';
import { createLyricsSlice } from './slices/lyricsSlice';
import { createNavigationSlice } from './slices/navigationSlice';
import { createPlayerSlice } from './slices/playerSlice';
import type { AppStore } from './slices/types';
import { createUpdaterSlice } from './slices/updaterSlice';
import { applyControlsPatch, storeCoord, syncSavedVolume } from './slices/utils';

export type {
  AppUpdateStatus,
  ContextMenuTarget,
  LibraryFilter,
  LibrarySection,
  NavEntry,
  NavTab,
  StageMode,
} from './slices/types';

export const useAppStore = create<AppStore>((set, get, store) => ({
  initialized: false,
  ...createNavigationSlice(set, get, store),
  ...createConfigSlice(set, get, store),
  ...createPlayerSlice(set, get, store),
  ...createBrowseSlice(set, get, store),
  ...createLyricsSlice(set, get, store),
  ...createUpdaterSlice(set, get, store),

  init: async () => {
    if (get().initialized) return;
    if (storeCoord.seekFlightCount === 0) storeCoord.seekGraceUntilMs = 0;
    storeCoord.lastAutoLyricsVideoId = null;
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
        const ignoreStalePos =
          storeCoord.seekFlightCount > 0 || Date.now() < storeCoord.seekGraceUntilMs;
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
        const nextConfig = syncSavedVolume(state.config, ev.payload.volume_percent);
        if (prevId !== nextId) {
          storeCoord.lyricsRequestSeq += 1;
          storeCoord.lastAutoLyricsVideoId = null;
          storeCoord.seekGraceUntilMs = 0;
          if (storeCoord.sponsorTimer) {
            clearTimeout(storeCoord.sponsorTimer);
            storeCoord.sponsorTimer = null;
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
        if (storeCoord.sponsorTimer) clearTimeout(storeCoord.sponsorTimer);
        storeCoord.sponsorTimer = setTimeout(() => set({ sponsorToast: null }), 5500);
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
      const [config, builtinPresets, auth, player] = await Promise.all([
        bragiApi.getConfig(),
        bragiApi.getBuiltinEqPresets(),
        bragiApi.getAuthState(),
        bragiApi.getPlayerState(),
      ]);
      if (!configUpdatedByEvent) {
        document.documentElement.dataset.theme = config.appearance.theme;
      }
      set({
        builtinPresets,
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

    // Non-blocking silent check for signed GitHub Releases updates after startup settles,
    // plus a lightweight 6-hour periodic check for long-running / tray sessions.
    if (storeCoord.updateCheckTimer) clearTimeout(storeCoord.updateCheckTimer);
    if (storeCoord.updateCheckInterval) clearInterval(storeCoord.updateCheckInterval);
    storeCoord.updateCheckTimer = setTimeout(() => {
      void get().checkForAppUpdate({ silent: true });
    }, 4000);
    storeCoord.updateCheckInterval = setInterval(() => {
      const status = get().updateStatus;
      if (status !== 'available' && status !== 'downloading') {
        void get().checkForAppUpdate({ silent: true });
      }
    }, 6 * 60 * 60 * 1000);
  },
}));
