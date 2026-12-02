import { Film, Languages, RefreshCw, X } from 'lucide-react';
import { IconButton, SegmentedControl } from '@/components/ui';
import type { StageMode } from '@/stores/appStore';
import type { LyricsProviderId } from '@/types/bragi';

export interface LyricsToolbarProps {
  stageMode: StageMode;
  isCover: boolean;
  ambientEnabled: boolean;
  lyricsProvider: LyricsProviderId | null;
  selectedProvider: LyricsProviderId | null;
  hasRomanization: boolean;
  showRomanization: boolean;
  lyricsLoading: boolean;
  onStageModeSwitch: (nextMode: StageMode) => void;
  onToggleAmbient: () => void;
  onSelectProvider: (provider: LyricsProviderId) => void;
  onToggleRomanization: () => void;
  onReloadLyrics: () => void;
  onClose: () => void;
}

export function LyricsToolbar({
  stageMode,
  isCover,
  ambientEnabled,
  lyricsProvider,
  selectedProvider,
  hasRomanization,
  showRomanization,
  lyricsLoading,
  onStageModeSwitch,
  onToggleAmbient,
  onSelectProvider,
  onToggleRomanization,
  onReloadLyrics,
  onClose,
}: LyricsToolbarProps) {
  return (
    <div className="absolute top-4 right-5 z-20 flex items-center gap-2">
      <SegmentedControl
        ariaLabel="Stage view"
        value={stageMode}
        options={[
          { value: 'cover', label: 'Cover' },
          { value: 'lyrics', label: 'Lyrics' },
        ]}
        onChange={onStageModeSwitch}
      />

      <IconButton
        label={ambientEnabled ? 'Disable ambient music video' : 'Enable ambient music video'}
        variant="raised"
        pressed={ambientEnabled}
        onClick={onToggleAmbient}
      >
        <Film size={15} strokeWidth={1.75} />
      </IconButton>

      {!isCover && hasRomanization && (
        <IconButton
          label={showRomanization ? 'Hide romanized lyrics (Romaji)' : 'Show romanized lyrics (Romaji)'}
          variant="raised"
          pressed={showRomanization}
          onClick={onToggleRomanization}
        >
          <Languages size={15} strokeWidth={1.75} />
        </IconButton>
      )}

      {!isCover && (
        <>
          <SegmentedControl
            ariaLabel="Lyrics source"
            value={lyricsProvider ?? selectedProvider}
            options={[
              { value: 'lrclib' as LyricsProviderId, label: 'LRCLIB' },
              { value: 'ytmusic' as LyricsProviderId, label: 'YouTube Music' },
            ]}
            onChange={onSelectProvider}
          />

          <IconButton label="Reload lyrics" variant="raised" onClick={onReloadLyrics}>
            <RefreshCw
              size={15}
              strokeWidth={1.75}
              className={lyricsLoading ? 'animate-spin' : ''}
            />
          </IconButton>
        </>
      )}

      <IconButton
        label={isCover ? 'Close now playing' : 'Close lyrics'}
        variant="raised"
        onClick={onClose}
      >
        <X size={16} strokeWidth={1.75} />
      </IconButton>
    </div>
  );
}
