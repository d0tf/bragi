import type { StateCreator } from 'zustand';
import { bragiApi } from '@/lib/tauri';
import type { AppStore, PlayerSlice } from './types';
import {
  DEFAULT_PLAYER,
  advanceTrack,
  applyControlsPatch,
  extractErrorMessage,
  storeCoord,
} from './utils';

export const createPlayerSlice: StateCreator<AppStore, [], [], PlayerSlice> = (set, get) => ({
  player: DEFAULT_PLAYER,
  seekPreviewSecs: null,
  sponsorToast: null,

  setSeekPreviewSecs: (secs) => set({ seekPreviewSecs: secs }),

  playTrack: async (track, queue, queueIndex) => {
    const seq = ++storeCoord.playbackRequestSeq;
    if (get().player.current_track?.video_id !== track.video_id) {
      storeCoord.lyricsRequestSeq += 1;
      storeCoord.lastAutoLyricsVideoId = null;
    }
    const lyricsSeqBefore = storeCoord.lyricsRequestSeq;
    storeCoord.seekGraceUntilMs = 0;
    set({ lyrics: null, lyricsLoading: false, seekPreviewSecs: null });
    try {
      const snap = await bragiApi.playTrack(track, queue, queueIndex);
      if (seq !== storeCoord.playbackRequestSeq) return;
      set({ player: snap });
      const loadedId = snap.current_track?.video_id;
      const alreadyAutoLoaded =
        Boolean(loadedId) &&
        storeCoord.lastAutoLyricsVideoId === loadedId &&
        storeCoord.lyricsRequestSeq > lyricsSeqBefore;
      if (loadedId && !alreadyAutoLoaded) {
        void get().loadLyrics();
      }
    } catch (err) {
      if (seq !== storeCoord.playbackRequestSeq) return;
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

  playNext: () => advanceTrack(set, get, 'next'),
  playPrev: () => advanceTrack(set, get, 'prev'),

  togglePlayPause: async () => {
    try {
      const patch = await bragiApi.togglePlayPause();
      set((s) => applyControlsPatch(s, patch));
    } catch (err) {
      console.error('Failed to toggle play/pause:', err);
    }
  },

  seekTo: async (secs) => {
    storeCoord.seekFlightCount += 1;
    storeCoord.seekGraceUntilMs = Date.now() + 350;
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
      storeCoord.seekFlightCount = Math.max(0, storeCoord.seekFlightCount - 1);
      storeCoord.seekGraceUntilMs = Date.now() + 120;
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
        homeSyncError: extractErrorMessage(err, 'Could not switch audio quality.'),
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
});
