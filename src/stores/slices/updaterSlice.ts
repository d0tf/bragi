import type { StateCreator } from 'zustand';
import { bragiApi } from '@/lib/tauri';
import type { AppStore, UpdaterSlice } from './types';
import { extractErrorMessage, storeCoord } from './utils';

export const createUpdaterSlice: StateCreator<AppStore, [], [], UpdaterSlice> = (set, get) => ({
  updateStatus: 'idle',
  availableUpdate: null,
  updateProgress: null,
  updateError: null,
  dismissedUpdateVersion: null,

  checkForAppUpdate: async (opts) => {
    const silent = opts?.silent === true;
    const currentStatus = get().updateStatus;
    if (currentStatus === 'checking' || currentStatus === 'downloading') return;
    if (typeof bragiApi.checkForUpdate !== 'function') return;

    const seq = ++storeCoord.updateCheckSeq;
    if (!silent) {
      set({ updateStatus: 'checking', updateError: null, dismissedUpdateVersion: null });
    }
    try {
      const result = await bragiApi.checkForUpdate();
      if (seq !== storeCoord.updateCheckSeq || get().updateStatus === 'downloading') return;
      if (result.available && result.version) {
        const prevDismissed = get().dismissedUpdateVersion;
        set({
          updateStatus: 'available',
          availableUpdate: result,
          updateError: null,
          dismissedUpdateVersion:
            !silent || prevDismissed !== result.version ? null : prevDismissed,
        });
      } else if (!silent) {
        set({
          updateStatus: 'up-to-date',
          availableUpdate: null,
          updateError: null,
          dismissedUpdateVersion: null,
        });
      }
    } catch (err) {
      if (silent || seq !== storeCoord.updateCheckSeq || get().updateStatus === 'downloading') {
        return;
      }
      set({
        updateStatus: 'error',
        updateError: extractErrorMessage(err, 'Could not check for updates.'),
      });
    }
  },

  installAppUpdate: async () => {
    if (get().updateStatus === 'downloading') return;
    if (typeof bragiApi.installUpdate !== 'function') return;
    storeCoord.updateCheckSeq += 1;
    set({
      updateStatus: 'downloading',
      updateProgress: { downloaded: 0, total: null },
      updateError: null,
      dismissedUpdateVersion: null,
    });
    try {
      await bragiApi.installUpdate();
    } catch (err) {
      set({
        updateStatus: 'error',
        updateProgress: null,
        updateError: extractErrorMessage(err, 'Update installation failed.'),
      });
    }
  },

  dismissUpdateToast: () => {
    set((s) => ({
      dismissedUpdateVersion: s.availableUpdate?.version ?? s.dismissedUpdateVersion,
    }));
  },
});
