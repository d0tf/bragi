import type { Dispatch, SetStateAction } from 'react';
import { Button, Card, Heading, Text } from '@/components/ui';
import { PLAYBACK_SHORTCUT_META } from '@/lib/shortcuts';
import type { PlaybackShortcutsConfig, PreciseVolumeConfig } from '@/types/bragi';
import { ShortcutRow } from './ShortcutRow';
import {
  GLOBAL_VOLUME_SHORTCUT_META,
  type ShortcutNotice,
  type ShortcutRecorderTarget,
} from './types';

export interface ShortcutsSectionProps {
  shortcuts: PlaybackShortcutsConfig;
  preciseVolume: PreciseVolumeConfig;
  shortcutsAreDefault: boolean;
  recordingAction: ShortcutRecorderTarget | null;
  shortcutNotice: ShortcutNotice | null;
  setRecordingAction: Dispatch<SetStateAction<ShortcutRecorderTarget | null>>;
  setShortcutNotice: Dispatch<SetStateAction<ShortcutNotice | null>>;
  onClearShortcut: (action: ShortcutRecorderTarget) => void;
  onResetDefaults: () => void;
}

export function ShortcutsSection({
  shortcuts,
  preciseVolume,
  shortcutsAreDefault,
  recordingAction,
  shortcutNotice,
  setRecordingAction,
  setShortcutNotice,
  onClearShortcut,
  onResetDefaults,
}: ShortcutsSectionProps) {
  return (
    <section id="settings-shortcuts" className="space-y-3 scroll-mt-6">
      <div className="flex items-center justify-between gap-4">
        <Heading level={3}>Keyboard shortcuts</Heading>
        <Button
          variant="ghost"
          size="sm"
          disabled={shortcutsAreDefault}
          onClick={onResetDefaults}
        >
          Reset defaults
        </Button>
      </div>
      {shortcutNotice && (
        <Text
          size="xs"
          tone={shortcutNotice.tone}
          role="status"
          aria-live="polite"
          className="px-1"
        >
          {shortcutNotice.text}
        </Text>
      )}
      <Card padding="none">
        {PLAYBACK_SHORTCUT_META.map((meta) => (
          <ShortcutRow
            key={meta.action}
            label={meta.label}
            description={meta.description}
            binding={shortcuts[meta.action]}
            isRecording={recordingAction === meta.action}
            onToggleRecord={() => {
              setShortcutNotice(null);
              setRecordingAction((cur) => (cur === meta.action ? null : meta.action));
            }}
            onBlurRecord={() => {
              setRecordingAction((cur) => (cur === meta.action ? null : cur));
            }}
            onClear={() => onClearShortcut(meta.action)}
          />
        ))}
      </Card>

      <Card padding="none">
        {GLOBAL_VOLUME_SHORTCUT_META.map((meta) => (
          <ShortcutRow
            key={meta.action}
            label={meta.label}
            description={meta.description}
            binding={preciseVolume[meta.action]}
            isRecording={recordingAction === meta.action}
            onToggleRecord={() => {
              setShortcutNotice(null);
              setRecordingAction((cur) => (cur === meta.action ? null : meta.action));
            }}
            onBlurRecord={() => {
              setRecordingAction((cur) => (cur === meta.action ? null : cur));
            }}
            onClear={() => onClearShortcut(meta.action)}
          />
        ))}
      </Card>
    </section>
  );
}
