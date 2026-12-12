import { Card, Chip, Heading, Mono, Select, SettingRow, Toggle } from '@/components/ui';
import type { AppConfig, DiscordStatusDisplay, LyricsProviderId } from '@/types/bragi';
import { BufferedNumberInput } from './BufferedNumberInput';
import { SPONSOR_CATEGORIES, type SettingsPatchFn } from './types';

export interface PluginsSectionProps {
  config: AppConfig;
  patch: SettingsPatchFn;
}

export function PluginsSection({ config, patch }: PluginsSectionProps) {
  const toggleSponsorCategory = (cat: string) => {
    patch((d) => {
      const exists = d.sponsorblock.categories.includes(cat);
      d.sponsorblock.categories = exists
        ? d.sponsorblock.categories.filter((c) => c !== cat)
        : [...d.sponsorblock.categories, cat];
      return d;
    });
  };

  return (
    <section id="settings-plugins" className="space-y-4 scroll-mt-6">
      <Heading level={3}>Plugins</Heading>

      {/* Lyrics */}
      <Card padding="none">
        <SettingRow
          title="Synced lyrics"
          description="Show synchronized lyrics in the full-stage lyrics view."
          control={
            <Toggle
              label="Enable synced lyrics"
              checked={config.synced_lyrics.enabled}
              onChange={(v) =>
                patch((d) => {
                  d.synced_lyrics.enabled = v;
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="Primary lyrics source"
          description="Falls back to the second source automatically when a track is missing."
          control={
            <Select
              aria-label="Primary lyrics source"
              value={config.synced_lyrics.preferred_provider}
              onChange={(e) =>
                patch((d) => {
                  d.synced_lyrics.preferred_provider = e.target.value as LyricsProviderId;
                  return d;
                })
              }
            >
              <option value="lrclib">LRCLIB</option>
              <option value="ytmusic">YouTube Music</option>
            </Select>
          }
        />

        <SettingRow
          title="Show line timestamps"
          description="Display timestamps next to each synchronized lyric line."
          control={
            <Toggle
              label="Show line timestamps"
              checked={config.synced_lyrics.show_time_codes}
              onChange={(v) =>
                patch((d) => {
                  d.synced_lyrics.show_time_codes = v;
                  return d;
                })
              }
            />
          }
        />
      </Card>

      {/* SponsorBlock */}
      <Card padding="none">
        <SettingRow
          title="SponsorBlock"
          description="Skip non-music intros, outros, and sponsor segments automatically."
          control={
            <Toggle
              label="Enable SponsorBlock"
              checked={config.sponsorblock.enabled}
              onChange={(v) =>
                patch((d) => {
                  d.sponsorblock.enabled = v;
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="Skip categories"
          description="Choose which segments SponsorBlock jumps past."
          control={
            <div className="flex flex-wrap justify-end gap-2 max-w-md">
              {SPONSOR_CATEGORIES.map((c) => (
                <Chip
                  key={c.id}
                  selected={config.sponsorblock.categories.includes(c.id)}
                  onClick={() => toggleSponsorCategory(c.id)}
                >
                  {c.label}
                </Chip>
              ))}
            </div>
          }
        />

        <SettingRow
          title="Show undo toast"
          description="Offer a brief undo button after skipping a segment."
          control={
            <Toggle
              label="Show undo toast"
              checked={config.sponsorblock.show_skip_toast}
              onChange={(v) =>
                patch((d) => {
                  d.sponsorblock.show_skip_toast = v;
                  return d;
                })
              }
            />
          }
        />
      </Card>

      {/* Discord Rich Presence */}
      <Card padding="none">
        <SettingRow
          title="Discord Rich Presence"
          description="Show what you are listening to on your Discord profile."
          control={
            <Toggle
              label="Enable Discord Rich Presence"
              checked={config.discord.enabled}
              onChange={(v) =>
                patch((d) => {
                  d.discord.enabled = v;
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="Status display text"
          description="Choose what appears in your Discord member list status."
          control={
            <Select
              aria-label="Status display text"
              value={config.discord.status_display_type}
              onChange={(e) =>
                patch((d) => {
                  d.discord.status_display_type = e.target.value as DiscordStatusDisplay;
                  return d;
                })
              }
            >
              <option value="title">Song title</option>
              <option value="artist">Artist</option>
              <option value="app">Bragi</option>
            </Select>
          }
        />

        <SettingRow
          title="Hide time remaining"
          description="Remove the elapsed and remaining timer from Discord."
          control={
            <Toggle
              label="Hide time remaining"
              checked={config.discord.hide_duration_left}
              onChange={(v) =>
                patch((d) => {
                  d.discord.hide_duration_left = v;
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="Show listen button"
          description="Include a Listen on Bragi link button on your activity (visible to others viewing your profile)."
          control={
            <Toggle
              label="Show listen button"
              checked={config.discord.show_listen_button}
              onChange={(v) =>
                patch((d) => {
                  d.discord.show_listen_button = v;
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="Clear when paused"
          description="Remove your Discord activity after music stays paused."
          control={
            <div className="flex items-center gap-3">
              <div className="flex items-center gap-1.5">
                <BufferedNumberInput
                  aria-label="Pause timeout minutes"
                  mono
                  min={1}
                  max={120}
                  step={1}
                  integer
                  disabled={!config.discord.activity_timeout_enabled}
                  value={Math.max(
                    1,
                    Math.round(config.discord.clear_on_pause_timeout_secs / 60),
                  )}
                  onCommit={(mins) =>
                    patch((d) => {
                      d.discord.clear_on_pause_timeout_secs = mins * 60;
                      return d;
                    })
                  }
                  className="w-16 text-right"
                />
                <Mono tone="muted">min</Mono>
              </div>
              <Toggle
                label="Clear when paused"
                checked={config.discord.activity_timeout_enabled}
                onChange={(v) =>
                  patch((d) => {
                    d.discord.activity_timeout_enabled = v;
                    return d;
                  })
                }
              />
            </div>
          }
        />
      </Card>
    </section>
  );
}
