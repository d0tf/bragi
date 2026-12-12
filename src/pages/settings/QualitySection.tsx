import { Button, Card, Heading, Mono, Select, SettingRow, Toggle } from '@/components/ui';
import type {
  AppConfig,
  AudioCacheConfig,
  AudioCacheStats,
  AudioOutputDevice,
  CodecPreference,
  QualityPreference,
} from '@/types/bragi';
import { DEFAULT_AUDIO_CACHE, type SettingsPatchFn } from './types';

function formatMb(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 MB';
  const mb = bytes / (1024 * 1024);
  return mb >= 100 ? `${Math.round(mb)} MB` : `${mb.toFixed(1)} MB`;
}

export interface QualitySectionProps {
  config: AppConfig;
  audioCache: AudioCacheConfig;
  cacheStats: AudioCacheStats | null;
  clearingCache: boolean;
  audioDevices: AudioOutputDevice[];
  refreshingDevices: boolean;
  onRefreshAudioDevices: () => Promise<void>;
  onCacheLimitChange: (nextMb: number) => Promise<void>;
  onClearCache: () => Promise<void>;
  patch: SettingsPatchFn;
}

export function QualitySection({
  config,
  audioCache,
  cacheStats,
  clearingCache,
  audioDevices,
  refreshingDevices,
  onRefreshAudioDevices,
  onCacheLimitChange,
  onClearCache,
  patch,
}: QualitySectionProps) {
  const savedOutputDevice = config.general.audio_output_device?.trim() ?? '';
  const matchedOutputDevice =
    savedOutputDevice.length > 0
      ? (audioDevices.find((d) => d.name.trim() === savedOutputDevice) ??
        audioDevices.find(
          (d) => d.name.trim().toLowerCase() === savedOutputDevice.toLowerCase(),
        ))
      : undefined;
  const selectOutputValue = matchedOutputDevice ? matchedOutputDevice.name : savedOutputDevice;

  return (
    <section id="settings-quality" className="space-y-4 scroll-mt-6">
      <Heading level={3}>Audio quality</Heading>
      <Card padding="none">
        <SettingRow
          title="Output device"
          description="Choose a specific speaker, headset, or DAC, or follow Windows default."
          control={
            <div className="flex items-center gap-2">
              <Select
                aria-label="Output device"
                className="max-w-[260px] truncate"
                value={selectOutputValue}
                onChange={(e) =>
                  patch((d) => {
                    const nextVal = e.target.value.trim();
                    d.general.audio_output_device = nextVal.length > 0 ? nextVal : null;
                    return d;
                  })
                }
              >
                <option value="">System default</option>
                {audioDevices.map((device) => (
                  <option key={device.name} value={device.name}>
                    {device.is_default ? `${device.name} (Default)` : device.name}
                  </option>
                ))}
                {savedOutputDevice.length > 0 && !matchedOutputDevice && (
                  <option value={savedOutputDevice}>
                    {savedOutputDevice} (Disconnected)
                  </option>
                )}
              </Select>
              <Button
                variant="secondary"
                size="sm"
                loading={refreshingDevices}
                onClick={() => void onRefreshAudioDevices()}
              >
                Refresh
              </Button>
            </div>
          }
        />

        <SettingRow
          title="Preferred stream quality"
          description="Target audio bitrate; also switchable live from the player bar."
          control={
            <Select
              aria-label="Preferred stream quality"
              value={config.quality_changer.preference}
              onChange={(e) =>
                patch((d) => {
                  d.quality_changer.preference = e.target.value as QualityPreference;
                  return d;
                })
              }
            >
              <option value="auto">Auto (best)</option>
              <option value="best">Best available</option>
              <option value="high">High (160 kbps)</option>
              <option value="medium">Medium (128 kbps)</option>
              <option value="low">Data saver</option>
            </Select>
          }
        />

        <SettingRow
          title="Preferred codec"
          description="Choose Opus (48 kHz) or AAC (44.1 kHz)."
          control={
            <Select
              aria-label="Preferred codec"
              value={config.quality_changer.codec_preference}
              onChange={(e) =>
                patch((d) => {
                  d.quality_changer.codec_preference = e.target.value as CodecPreference;
                  return d;
                })
              }
            >
              <option value="auto">Auto</option>
              <option value="opus">Opus</option>
              <option value="aac">AAC</option>
            </Select>
          }
        />
      </Card>

      {/* Offline audio cache */}
      <Card padding="none">
        <SettingRow
          title="Offline audio cache"
          description="Cache played songs locally for instant replay and offline playback."
          control={
            <Toggle
              label="Offline audio cache"
              checked={audioCache.enabled}
              onChange={(v) =>
                patch((d) => {
                  d.audio_cache = {
                    ...(d.audio_cache ?? DEFAULT_AUDIO_CACHE),
                    enabled: v,
                  };
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="Cache size limit"
          description="Maximum disk space used for cached tracks; oldest songs are evicted automatically."
          control={
            <Select
              aria-label="Cache size limit"
              disabled={!audioCache.enabled}
              value={String(audioCache.max_size_mb)}
              onChange={(e) => void onCacheLimitChange(Number(e.target.value))}
            >
              <option value="128">128 MB</option>
              <option value="256">256 MB</option>
              <option value="512">512 MB</option>
              <option value="1024">1 GB</option>
              <option value="2048">2 GB</option>
              <option value="4096">4 GB</option>
            </Select>
          }
        />

        <SettingRow
          title="Cached storage"
          description="Locally cached audio stored on this device."
          control={
            <div className="flex items-center gap-3">
              <Mono tone="secondary">
                {cacheStats
                  ? `${formatMb(cacheStats.total_bytes)} / ${Math.round(cacheStats.max_bytes / 1048576)} MB · ${cacheStats.entry_count} ${cacheStats.entry_count === 1 ? 'track' : 'tracks'}`
                  : `0 MB / ${audioCache.max_size_mb} MB · 0 tracks`}
              </Mono>
              <Button
                variant="secondary"
                size="sm"
                disabled={clearingCache || !cacheStats || cacheStats.entry_count === 0}
                onClick={() => void onClearCache()}
              >
                Clear cache
              </Button>
            </div>
          }
        />
      </Card>
    </section>
  );
}
