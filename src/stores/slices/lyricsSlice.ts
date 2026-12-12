import type { StateCreator } from 'zustand';
import { bragiApi } from '@/lib/tauri';
import type { AppStore, LyricsSlice } from './types';
import { storeCoord } from './utils';

export const createLyricsSlice: StateCreator<AppStore, [], [], LyricsSlice> = (set, get) => ({
  lyrics: null,
  lyricsLoading: false,

  loadLyrics: async (forcedProvider = null) => {
    const { player } = get();
    const track = player.current_track;
    if (!track) return;
    if (forcedProvider === null) {
      storeCoord.lastAutoLyricsVideoId = track.video_id;
    }
    const durationSecs = Math.round(
      Math.max(player.duration_secs || 0, track.duration_secs || 0),
    );
    const reqId = ++storeCoord.lyricsRequestSeq;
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
        reqId === storeCoord.lyricsRequestSeq &&
        get().player.current_track?.video_id === track.video_id
      ) {
        set({ lyrics: res, lyricsLoading: false });
      }
    } catch (err) {
      console.error('Failed to load lyrics:', err);
    } finally {
      if (reqId === storeCoord.lyricsRequestSeq && get().lyricsLoading) {
        set({ lyricsLoading: false });
      }
    }
  },
});
