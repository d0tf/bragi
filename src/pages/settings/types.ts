import type { PlaybackShortcutAction } from '@/lib/shortcuts';
import type { AppConfig, AudioCacheConfig } from '@/types/bragi';

export const APP_VERSION = typeof __APP_VERSION__ !== 'undefined' ? __APP_VERSION__ : 'dev';

export type SettingsSectionId =
  | 'appearance'
  | 'playback'
  | 'shortcuts'
  | 'quality'
  | 'windows'
  | 'plugins'
  | 'about';

export const SECTIONS: { id: SettingsSectionId; label: string }[] = [
  { id: 'appearance', label: 'Appearance' },
  { id: 'playback', label: 'Playback' },
  { id: 'shortcuts', label: 'Shortcuts' },
  { id: 'quality', label: 'Audio quality' },
  { id: 'windows', label: 'Windows' },
  { id: 'plugins', label: 'Plugins' },
  { id: 'about', label: 'About' },
];

export const SPONSOR_CATEGORIES = [
  { id: 'music_offtopic', label: 'Non-music' },
  { id: 'sponsor', label: 'Sponsor' },
  { id: 'intro', label: 'Intro' },
  { id: 'outro', label: 'Outro' },
  { id: 'interaction', label: 'Reminders' },
  { id: 'selfpromo', label: 'Self-promo' },
];

export const BRAGI_GITHUB_URL = 'https://github.com/d0tf/bragi';
export const BRAGI_WEBSITE_URL = 'https://bragi.teamtom.club';

export type GlobalVolumeShortcutAction = 'global_volume_up' | 'global_volume_down';
export type ShortcutRecorderTarget = PlaybackShortcutAction | GlobalVolumeShortcutAction;

export const GLOBAL_VOLUME_SHORTCUT_META: {
  action: GlobalVolumeShortcutAction;
  label: string;
  description: string;
}[] = [
  {
    action: 'global_volume_up',
    label: 'Global volume up',
    description: 'Increase volume from any app (requires Ctrl, Alt, Shift, or F1–F24).',
  },
  {
    action: 'global_volume_down',
    label: 'Global volume down',
    description: 'Decrease volume from any app (requires Ctrl, Alt, Shift, or F1–F24).',
  },
];

export function isGlobalVolumeTarget(
  target: ShortcutRecorderTarget,
): target is GlobalVolumeShortcutAction {
  return target === 'global_volume_up' || target === 'global_volume_down';
}

export const DEFAULT_AUDIO_CACHE: AudioCacheConfig = {
  enabled: true,
  max_size_mb: 512,
};

export interface ShortcutNotice {
  tone: 'ember' | 'secondary';
  text: string;
}

export type SettingsPatchFn = (updater: (draft: AppConfig) => AppConfig) => void;
