import { create } from 'zustand';
import { listen } from '@tauri-apps/api/event';
import { bragiApi } from '@/lib/tauri';
import type {
  AppConfig,
  AuthState,
  CollectionDetail,
  EqPreset,
  EqualizerConfig,
  HomeShelf,
  LyricsProviderId,
  LyricsResult,
  PlayerStateSnapshot,
  PrivacyStats,
  QualityPreference,
  SponsorSkipEvent,
  TrackItem,
} from '@/types/bragi';

export type NavTab = 'home' | 'search' | 'library' | 'equalizer' | 'settings';

interface AppStore {
  initialized: boolean;
  activeTab: NavTab;
  lyricsOpen: boolean;
  queueOpen: boolean;
  authModalOpen: boolean;

  config: AppConfig | null;
  builtinPresets: EqPreset[];
  auth: AuthState;
  player: PlayerStateSnapshot;
  privacyStats: PrivacyStats;

  homeShelves: HomeShelf[];
  homeLoading: boolean;
  activeCollection: CollectionDetail | null;
  collectionLoading: boolean;

  lyrics: LyricsResult | null;
  lyricsLoading: boolean;

  volumeHudValue: number | null;
  sponsorToast: SponsorSkipEvent | null;

  init: () => Promise<void>;
  setActiveTab: (tab: NavTab) => void;
  setLyricsOpen: (open: boolean) => void;
  setQueueOpen: (open: boolean) => void;
  setAuthModalOpen: (open: boolean) => void;

  loadHome: (force?: boolean) => Promise<void>;
  openCollection: (id: string, kind: string) => Promise<void>;
  closeCollection: () => void;

  playTrack: (track: TrackItem, queue?: TrackItem[], queueIndex?: number) => Promise<void>;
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
  updateEqualizer: (eq: EqualizerConfig) => Promise<void>;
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

let hudTimer: ReturnType<typeof setTimeout> | null = null;
let sponsorTimer: ReturnType<typeof setTimeout> | null = null;

export const useAppStore = create<AppStore>((set, get) => ({
  initialized: false,
  activeTab: 'home',
  lyricsOpen: false,
  queueOpen: false,
  authModalOpen: false,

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
  activeCollection: null,
  collectionLoading: false,

  lyrics: null,
  lyricsLoading: false,

  volumeHudValue: null,
  sponsorToast: null,

  init: async () => {
    if (get().initialized) return;
    set({ initialized: true });

    try {
      const [config, builtinPresets, auth, player, privacyStats] = await Promise.all([
        bragiApi.getConfig(),
        bragiApi.getBuiltinEqPresets(),
        bragiApi.getAuthState(),
        bragiApi.getPlayerState(),
        bragiApi.getPrivacyStats(),
      ]);
      document.documentElement.dataset.theme = config.appearance.theme;
      set({ config, builtinPresets, auth, player, privacyStats });
    } catch (e) {
      console.error('Failed to bootstrap Bragi state:', e);
    }

    // Subscribe to Rust backend events
    await listen<{
      position_secs: number;
      duration_secs: number;
      is_playing: boolean;
      is_buffering: boolean;
    }>('player:tick', (ev) => {
      set((s) => ({
        player: {
          ...s.player,
          position_secs: ev.payload.position_secs,
          duration_secs: ev.payload.duration_secs || s.player.duration_secs,
          is_playing: ev.payload.is_playing,
          is_buffering: ev.payload.is_buffering,
        },
      }));
    });

    await listen<PlayerStateSnapshot>('player:state', (ev) => {
      set({ player: ev.payload });
    });

    await listen<AppConfig>('config:updated', (ev) => {
      document.documentElement.dataset.theme = ev.payload.appearance.theme;
      set({ config: ev.payload });
    });

    await listen<AuthState>('auth:state-changed', (ev) => {
      set({ auth: ev.payload });
      void get().loadHome(true);
    });

    await listen<number>('volume:hud', (ev) => {
      set({ volumeHudValue: ev.payload });
      if (hudTimer) clearTimeout(hudTimer);
      hudTimer = setTimeout(() => set({ volumeHudValue: null }), 1400);
    });

    await listen<SponsorSkipEvent>('sponsorblock:skipped', (ev) => {
      const show = get().config?.sponsorblock.show_skip_toast ?? true;
      if (!show) return;
      set({ sponsorToast: ev.payload });
      if (sponsorTimer) clearTimeout(sponsorTimer);
      sponsorTimer = setTimeout(() => set({ sponsorToast: null }), 5500);
    });

    await listen<void>('player:ended', () => {
      const { player } = get();
      if (player.repeat_mode === 'one' && player.current_track) {
        const { current_track, queue, queue_index } = player;
        void get()
          .seekTo(0)
          .then(async () => {
            if (!get().player.is_playing) {
              await get().togglePlayPause();
            }
          })
          .catch(() => get().playTrack(current_track, queue, queue_index));
      } else {
        void get().playNext();
      }
    });

    await listen<string>('player:media-key', (ev) => {
      if (ev.payload === 'next') void get().playNext();
      else if (ev.payload === 'previous') void get().playPrev();
    });

    void get().loadHome();
  },

  setActiveTab: (tab) => set({ activeTab: tab, activeCollection: null }),
  setLyricsOpen: (open) => {
    set({ lyricsOpen: open });
    if (open && !get().lyrics && get().player.current_track) {
      void get().loadLyrics();
    }
  },
  setQueueOpen: (open) => set({ queueOpen: open }),
  setAuthModalOpen: (open) => set({ authModalOpen: open }),

  loadHome: async (force = false) => {
    if (!force && get().homeShelves.length > 0) return;
    set({ homeLoading: true });
    try {
      const shelves = await bragiApi.getHomeFeed();
      set({ homeShelves: shelves });
    } finally {
      set({ homeLoading: false });
    }
  },

  openCollection: async (id, kind) => {
    set({ collectionLoading: true });
    try {
      const detail = await bragiApi.getCollectionDetail(id, kind);
      set({ activeCollection: detail });
    } finally {
      set({ collectionLoading: false });
    }
  },
  closeCollection: () => set({ activeCollection: null }),

  playTrack: async (track, queue, queueIndex) => {
    set({ lyrics: null });
    try {
      const snap = await bragiApi.playTrack(track, queue, queueIndex);
      set({ player: snap });
      void get().loadLyrics();
      void get().refreshPrivacyStats();
    } catch (err) {
      console.error('Playback error:', err);
    }
  },

  playNext: async () => {
    const { player } = get();
    if (player.queue.length === 0) return;
    let nextIdx = player.queue_index + 1;
    if (player.shuffle && player.queue.length > 1) {
      nextIdx = Math.floor(Math.random() * player.queue.length);
      if (nextIdx === player.queue_index) {
        nextIdx = (nextIdx + 1) % player.queue.length;
      }
    } else if (nextIdx >= player.queue.length) {
      if (player.repeat_mode === 'all') nextIdx = 0;
      else return;
    }
    const target = player.queue[nextIdx];
    if (target) {
      await get().playTrack(target, player.queue, nextIdx);
    }
  },

  playPrev: async () => {
    const { player } = get();
    if (player.position_secs > 3.5) {
      await get().seekTo(0);
      return;
    }
    if (player.queue.length === 0) return;
    const prevIdx =
      player.queue_index > 0
        ? player.queue_index - 1
        : player.repeat_mode === 'all'
          ? player.queue.length - 1
          : 0;
    const target = player.queue[prevIdx];
    if (target) {
      await get().playTrack(target, player.queue, prevIdx);
    }
  },

  togglePlayPause: async () => {
    const snap = await bragiApi.togglePlayPause();
    set({ player: snap });
  },

  seekTo: async (secs) => {
    const snap = await bragiApi.seekTo(secs);
    set({ player: snap });
  },

  setVolume: async (percent, muted) => {
    const snap = await bragiApi.setVolume(percent, muted);
    set({ player: snap });
  },

  stepVolume: async (increase) => {
    const next = await bragiApi.stepPreciseVolume(increase);
    set({ volumeHudValue: next });
    if (hudTimer) clearTimeout(hudTimer);
    hudTimer = setTimeout(() => set({ volumeHudValue: null }), 1400);
  },

  switchQuality: async (pref) => {
    const snap = await bragiApi.switchAudioQuality(pref);
    set({ player: snap });
  },

  toggleShuffle: async () => {
    const snap = await bragiApi.setRepeatShuffle(undefined, !get().player.shuffle);
    set({ player: snap });
  },

  cycleRepeat: async () => {
    const cur = get().player.repeat_mode;
    const next = cur === 'off' ? 'all' : cur === 'all' ? 'one' : 'off';
    const snap = await bragiApi.setRepeatShuffle(next, undefined);
    set({ player: snap });
  },

  updateConfig: async (next) => {
    document.documentElement.dataset.theme = next.appearance.theme;
    set({ config: next });
    const saved = await bragiApi.updateConfig(next);
    set({ config: saved });
  },

  updateEqualizer: async (eq) => {
    const cur = get().config;
    if (cur) {
      set({ config: { ...cur, equalizer: eq } });
    }
    await bragiApi.updateEqualizer(eq);
  },

  loadLyrics: async (forcedProvider = null) => {
    const track = get().player.current_track;
    if (!track) return;
    set({ lyricsLoading: true });
    try {
      const res = await bragiApi.getSyncedLyrics({
        videoId: track.video_id,
        title: track.title,
        artist: track.artist,
        album: track.album,
        durationSecs: track.duration_secs,
        forcedProvider,
      });
      // Guard against stale track responses
      if (get().player.current_track?.video_id === track.video_id) {
        set({ lyrics: res });
      }
    } finally {
      set({ lyricsLoading: false });
    }
  },

  undoSponsorSkip: async () => {
    const toast = get().sponsorToast;
    if (!toast) return;
    set({ sponsorToast: null });
    await bragiApi.undoSponsorSkip(toast.uuid, toast.from_secs);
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
