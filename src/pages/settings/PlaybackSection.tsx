import { Card, Heading, Mono, SettingRow, Toggle } from '@/components/ui';
import type { AppConfig } from '@/types/bragi';
import { BufferedNumberInput } from './BufferedNumberInput';
import type { SettingsPatchFn } from './types';

export interface PlaybackSectionProps {
  config: AppConfig;
  patch: SettingsPatchFn;
}

export function PlaybackSection({ config, patch }: PlaybackSectionProps) {
  return (
    <section id="settings-playback" className="space-y-3 scroll-mt-6">
      <Heading level={3}>Playback</Heading>
      <Card padding="none">
        <SettingRow
          title="Resume last session"
          description="Restore your last track, timestamp, and queue ready to play when Bragi opens."
          control={
            <Toggle
              label="Resume last session"
              checked={config.general.resume_last_session}
              onChange={(v) =>
                patch((d) => {
                  d.general.resume_last_session = v;
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="Volume normalization"
          description="Balance loudness across tracks using YouTube's loudness metadata."
          control={
            <Toggle
              label="Volume normalization"
              checked={Boolean(config.general.loudness_normalization)}
              onChange={(v) =>
                patch((d) => {
                  d.general.loudness_normalization = v;
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="Precise volume"
          description="Adjust volume with the scroll wheel over the player bar."
          control={
            <Toggle
              label="Enable precise volume"
              checked={config.precise_volume.enabled}
              onChange={(v) =>
                patch((d) => {
                  d.precise_volume.enabled = v;
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="Volume step"
          description="Percent change applied per scroll tick or shortcut press."
          control={
            <div className="flex items-center gap-2">
              <BufferedNumberInput
                aria-label="Volume step"
                mono
                min={0.5}
                max={15}
                step={0.5}
                value={config.precise_volume.step_percent}
                onCommit={(nextStep) =>
                  patch((d) => {
                    d.precise_volume.step_percent = nextStep;
                    return d;
                  })
                }
                className="w-20 text-right"
              />
              <Mono tone="muted">%</Mono>
            </div>
          }
        />

        <SettingRow
          title="Perceptual volume curve"
          description="Gives finer steps at low volume for quiet listening."
          control={
            <Toggle
              label="Perceptual volume curve"
              checked={config.precise_volume.exponential_curve}
              onChange={(v) =>
                patch((d) => {
                  d.precise_volume.exponential_curve = v;
                  return d;
                })
              }
            />
          }
        />
      </Card>
    </section>
  );
}
