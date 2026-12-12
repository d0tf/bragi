import type { StateCreator } from 'zustand';
import { bragiApi } from '@/lib/tauri';
import type { AppStore, ConfigSlice } from './types';
import { extractErrorMessage, storeCoord } from './utils';

export const createConfigSlice: StateCreator<AppStore, [], [], ConfigSlice> = (set, get) => ({
  config: null,
  builtinPresets: [],
  auth: {
    is_logged_in: false,
    account_name: null,
    account_handle: null,
    avatar_url: null,
  },

  updateConfig: async (next) => {
    const seq = ++storeCoord.configUpdateSeq;
    const prev = get().config;
    document.documentElement.dataset.theme = next.appearance.theme;
    set({ config: next });
    try {
      const saved = await bragiApi.updateConfig(next);
      if (seq === storeCoord.configUpdateSeq) {
        document.documentElement.dataset.theme = saved.appearance.theme;
        set({ config: saved });
      }
    } catch (err) {
      if (seq === storeCoord.configUpdateSeq) {
        if (prev) {
          document.documentElement.dataset.theme = prev.appearance.theme;
        }
        set({
          config: prev,
          homeSyncError: extractErrorMessage(err, 'Could not save settings.'),
        });
      }
    }
  },

  updateEqualizer: async (eq) => {
    const seq = ++storeCoord.eqUpdateSeq;
    const prevEq = get().config?.equalizer;
    set((s) => (s.config ? { config: { ...s.config, equalizer: eq } } : {}));
    try {
      const saved = await bragiApi.updateEqualizer(eq);
      if (seq === storeCoord.eqUpdateSeq) {
        set((s) => (s.config ? { config: { ...s.config, equalizer: saved ?? eq } } : {}));
      }
      return true;
    } catch (err) {
      if (seq === storeCoord.eqUpdateSeq) {
        set((s) => ({
          ...(s.config && prevEq ? { config: { ...s.config, equalizer: prevEq } } : {}),
          homeSyncError: extractErrorMessage(err, 'Could not save equalizer settings.'),
        }));
      }
      return false;
    }
  },
});
