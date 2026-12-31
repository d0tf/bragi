import type { StoreApi } from 'zustand';
import { bragiApi } from '@/lib/tauri';
import type {
  AppConfig,
  PlayerControlsPatch,
  PlayerStateSnapshot,
} from '@/types/bragi';
import type { AppStore, NavEntry, NavTab } from './types';

export const DEFAULT_PLAYER: PlayerStateSnapshot = {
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

export const MIN_UI_ZOOM = 0.8;
export const MAX_UI_ZOOM = 1.5;
export const MAX_RECENT_SEARCHES = 8;
export const MAX_NAV_HISTORY = 50;

const VALID_NAV_TABS: readonly NavTab[] = ['home', 'search', 'library', 'equalizer', 'settings'];

export function clampZoom(z: number): number {
  const clamped = Math.min(MAX_UI_ZOOM, Math.max(MIN_UI_ZOOM, z));
  return Math.round(clamped * 100) / 100;
}

export function getSafeStorage(): Storage | null {
  try {
    if (typeof window === 'undefined') return null;
    return window.localStorage ?? null;
  } catch {
    return null;
  }
}

export function readStoredActiveTab(): NavTab {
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

export function writeStoredActiveTab(tab: NavTab) {
  try {
    getSafeStorage()?.setItem('bragi-active-tab', tab);
  } catch {
    // ignore storage errors
  }
}

export function readStoredQueueOpen(): boolean {
  try {
    return getSafeStorage()?.getItem('bragi-queue-open') === '1';
  } catch {
    return false;
  }
}

export function writeStoredQueueOpen(open: boolean) {
  try {
    getSafeStorage()?.setItem('bragi-queue-open', open ? '1' : '0');
  } catch {
    // ignore storage errors
  }
}

export function readStoredSidebarCollapsed(): boolean {
  try {
    return getSafeStorage()?.getItem('bragi-sidebar-collapsed') === '1';
  } catch {
    return false;
  }
}

export function readStoredUiZoom(): number {
  try {
    const raw = Number(getSafeStorage()?.getItem('bragi-ui-zoom'));
    return Number.isFinite(raw) && raw > 0 ? clampZoom(raw) : 1;
  } catch {
    return 1;
  }
}

export function readStoredRecentSearches(): string[] {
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

export function writeStoredRecentSearches(items: string[]) {
  try {
    getSafeStorage()?.setItem('bragi-recent-searches', JSON.stringify(items));
  } catch {
    // ignore storage errors
  }
}

export const storeCoord = {
  shareToastTimer: null as ReturnType<typeof setTimeout> | null,
  zoomHudTimer: null as ReturnType<typeof setTimeout> | null,
  sponsorTimer: null as ReturnType<typeof setTimeout> | null,
  updateCheckTimer: null as ReturnType<typeof setTimeout> | null,
  updateCheckInterval: null as ReturnType<typeof setInterval> | null,
  collectionRequestSeq: 0,
  deepLinkRequestSeq: 0,
  lyricsRequestSeq: 0,
  eqUpdateSeq: 0,
  homeRequestSeq: 0,
  libraryRequestSeq: 0,
  configUpdateSeq: 0,
  updateCheckSeq: 0,
  playbackRequestSeq: 0,
  lastAutoLyricsVideoId: null as string | null,
  seekFlightCount: 0,
  seekGraceUntilMs: 0,
};

export function extractErrorMessage(err: unknown, fallback: string): string {
  if (err instanceof Error) return err.message;
  if (typeof err === 'string') return err;
  return fallback;
}

export function syncSavedVolume(
  config: AppConfig | null,
  volumePercent: number,
): AppConfig | undefined {
  if (!config || config.precise_volume.saved_volume === volumePercent) {
    return undefined;
  }
  return {
    ...config,
    precise_volume: {
      ...config.precise_volume,
      saved_volume: volumePercent,
    },
  };
}

export function applyControlsPatch(
  s: AppStore,
  patch: PlayerControlsPatch,
): Partial<AppStore> {
  const nextConfig = syncSavedVolume(s.config, patch.volume_percent);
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

export function pushNavEntry(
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

export async function advanceTrack(
  set: StoreApi<AppStore>['setState'],
  get: StoreApi<AppStore>['getState'],
  action: 'next' | 'prev',
): Promise<void> {
  const seq = ++storeCoord.playbackRequestSeq;
  const prevId = get().player.current_track?.video_id;
  const lyricsSeqBefore = storeCoord.lyricsRequestSeq;
  try {
    const snap =
      action === 'next'
        ? await bragiApi.playNextTrack()
        : await bragiApi.playPreviousTrack();
    if (seq !== storeCoord.playbackRequestSeq) return;
    const nextId = snap.current_track?.video_id;
    const trackChanged = prevId !== nextId;
    const alreadyAutoLoaded =
      Boolean(nextId) &&
      storeCoord.lastAutoLyricsVideoId === nextId &&
      storeCoord.lyricsRequestSeq > lyricsSeqBefore;
    if (trackChanged && !alreadyAutoLoaded) {
      storeCoord.lyricsRequestSeq += 1;
      storeCoord.lastAutoLyricsVideoId = null;
      storeCoord.seekGraceUntilMs = 0;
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
  } catch (err) {
    if (seq !== storeCoord.playbackRequestSeq) return;
    console.error(
      action === 'next' ? 'Failed to advance to next track:' : 'Failed to go to previous track:',
      err,
    );
  }
}
