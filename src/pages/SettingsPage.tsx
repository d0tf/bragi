import { ShieldCheck } from 'lucide-react';
import {
  Badge,
  Card,
  Heading,
  Input,
  SettingRow,
  Switch,
  Text,
} from '@/components/ui';
import { useAppStore } from '@/stores/appStore';
import type {
  AppConfig,
  CodecPreference,
  DiscordStatusDisplay,
  LyricsProviderId,
  QualityPreference,
  ThemeMode,
} from '@/types/bragi';

const SPONSOR_CATEGORIES = [
  { id: 'music_offtopic', label: 'Non-Music Sections' },
  { id: 'sponsor', label: 'Sponsor' },
  { id: 'intro', label: 'Intro / Intermission' },
  { id: 'outro', label: 'Outro / Credits' },
  { id: 'interaction', label: 'Interaction Reminder' },
  { id: 'selfpromo', label: 'Self-Promotion' },
];

export function SettingsPage() {
  const config = useAppStore((s) => s.config);
  const privacyStats = useAppStore((s) => s.privacyStats);
  const updateConfig = useAppStore((s) => s.updateConfig);

  if (!config) return null;

  const patch = (updater: (draft: AppConfig) => AppConfig) => {
    void updateConfig(updater(structuredClone(config)));
  };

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
    <div className="p-6 max-w-[920px] mx-auto space-y-6 pb-14">
      <div className="space-y-1">
        <Heading level={1}>Settings & Plugins</Heading>
        <Text size="sm" tone="secondary">
          Configure Bragi’s theme, Windows integration, and all 7 curated plugins.
        </Text>
      </div>

      {/* 1. Appearance */}
      <Card padding="md" className="space-y-1">
        <div className="pb-2">
          <Heading level={3}>Appearance</Heading>
        </div>

        <SettingRow
          title="Color Theme"
          description="Obsidian Dark (pure black surfaces + crisp white ink + Skaldic Crimson accent) or Pure Light."
          control={
            <select
              aria-label="Color Theme"
              value={config.appearance.theme}
              onChange={(e) =>
                patch((d) => {
                  d.appearance.theme = e.target.value as ThemeMode;
                  return d;
                })
              }
              className="h-9 rounded-lg bg-bg-raised border border-border-hairline px-3 text-[13px] text-ink-primary"
            >
              <option value="skald-dark">Obsidian Dark (Default)</option>
              <option value="vellum-light">Pure Light</option>
            </select>
          }
        />
      </Card>

      {/* 2. Windows System Integration */}
      <Card padding="md" className="space-y-1">
        <div className="pb-2">
          <Heading level={3}>Windows & Startup</Heading>
        </div>

        <SettingRow
          title="Close to System Tray"
          description="Keep audio playing silently in the Windows System Tray when closing the window."
          control={
            <Switch
              label="Close to System Tray"
              checked={config.general.close_to_tray}
              onChange={(v) =>
                patch((d) => {
                  d.general.close_to_tray = v;
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="Minimize to System Tray"
          description="Hide the taskbar entry when minimizing Bragi."
          control={
            <Switch
              label="Minimize to System Tray"
              checked={config.general.minimize_to_tray}
              onChange={(v) =>
                patch((d) => {
                  d.general.minimize_to_tray = v;
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="Start at Windows Login"
          description="Automatically launch Bragi when you sign in to Windows."
          control={
            <Switch
              label="Start at Windows Login"
              checked={config.general.start_at_login}
              onChange={(v) =>
                patch((d) => {
                  d.general.start_at_login = v;
                  return d;
                })
              }
            />
          }
        />
      </Card>

      {/* 3. Plugin: Precise Volume */}
      <Card padding="md" className="space-y-1">
        <div className="pb-2 flex items-center justify-between">
          <Heading level={3}>Precise Volume</Heading>
          <Switch
            label="Enable Precise Volume"
            checked={config.precise_volume.enabled}
            onChange={(v) =>
              patch((d) => {
                d.precise_volume.enabled = v;
                return d;
              })
            }
          />
        </div>

        <SettingRow
          title="Volume Step (%)"
          description="Increment applied per mouse-wheel tick, arrow key, or global hotkey."
          control={
            <Input
              type="number"
              mono
              min={0.5}
              max={15}
              step={0.5}
              value={config.precise_volume.step_percent}
              onChange={(e) =>
                patch((d) => {
                  d.precise_volume.step_percent = Math.max(
                    0.5,
                    Math.min(15, Number(e.target.value) || 1),
                  );
                  return d;
                })
              }
              className="w-24 text-right"
            />
          }
        />

        <SettingRow
          title="Perceptual Exponential Curve"
          description="Gives smoother, finer volume steps in the quiet 1%–25% range for late-night listening."
          control={
            <Switch
              label="Perceptual Exponential Curve"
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

        <SettingRow
          title="Local Arrow Keys (Up / Down)"
          description="Adjust volume with ArrowUp and ArrowDown whenever the window is focused."
          control={
            <Switch
              label="Local Arrow Keys"
              checked={config.precise_volume.arrows_shortcut}
              onChange={(v) =>
                patch((d) => {
                  d.precise_volume.arrows_shortcut = v;
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="Global Volume Shortcuts"
          description="Optional Windows global shortcuts (e.g. Ctrl+Alt+Up and Ctrl+Alt+Down)."
          control={
            <div className="flex items-center gap-2">
              <Input
                mono
                placeholder="Ctrl+Alt+Up"
                value={config.precise_volume.global_volume_up}
                onChange={(e) =>
                  patch((d) => {
                    d.precise_volume.global_volume_up = e.target.value;
                    return d;
                  })
                }
                className="w-36"
              />
              <Input
                mono
                placeholder="Ctrl+Alt+Down"
                value={config.precise_volume.global_volume_down}
                onChange={(e) =>
                  patch((d) => {
                    d.precise_volume.global_volume_down = e.target.value;
                    return d;
                  })
                }
                className="w-36"
              />
            </div>
          }
        />
      </Card>

      {/* 4. Plugin: Quality Changer & Resilience */}
      <Card padding="md" className="space-y-1">
        <div className="pb-2">
          <Heading level={3}>Quality Changer & Stream Engine</Heading>
        </div>

        <SettingRow
          title="Preferred Stream Quality"
          description="Select target adaptive audio bitrate (also switchable live from the Player Bar)."
          control={
            <select
              aria-label="Preferred Stream Quality"
              value={config.quality_changer.preference}
              onChange={(e) =>
                patch((d) => {
                  d.quality_changer.preference = e.target.value as QualityPreference;
                  return d;
                })
              }
              className="h-9 rounded-lg bg-bg-raised border border-border-hairline px-3 text-[13px] text-ink-primary"
            >
              <option value="auto">Auto (Best)</option>
              <option value="best">Best Available</option>
              <option value="high">High (~160 kbps)</option>
              <option value="medium">Medium (~128 kbps)</option>
              <option value="low">Low (Data Saver)</option>
            </select>
          }
        />

        <SettingRow
          title="Preferred Audio Codec"
          description="Opus (48 kHz WebM) or AAC-LC (44.1 kHz MP4), both decoded natively in pure Rust."
          control={
            <select
              aria-label="Preferred Audio Codec"
              value={config.quality_changer.codec_preference}
              onChange={(e) =>
                patch((d) => {
                  d.quality_changer.codec_preference = e.target.value as CodecPreference;
                  return d;
                })
              }
              className="h-9 rounded-lg bg-bg-raised border border-border-hairline px-3 text-[13px] text-ink-primary"
            >
              <option value="auto">Auto</option>
              <option value="opus">Opus (WebM)</option>
              <option value="aac">AAC (M4A)</option>
            </select>
          }
        />

        <SettingRow
          title="Optional yt-dlp Fallback"
          description="Only invoked automatically if YouTube changes stream ciphering and direct RustyPipe extraction fails."
          control={
            <Switch
              label="Optional yt-dlp Fallback"
              checked={config.quality_changer.yt_dlp_fallback}
              onChange={(v) =>
                patch((d) => {
                  d.quality_changer.yt_dlp_fallback = v;
                  return d;
                })
              }
            />
          }
        />
      </Card>

      {/* 5. Plugin: Synced Lyrics (Strictly 2 Providers: LRClib & YouTube Music) */}
      <Card padding="md" className="space-y-1">
        <div className="pb-2 flex items-center justify-between">
          <Heading level={3}>Synced Lyrics (Apple Music Karaoke Stage)</Heading>
          <Switch
            label="Enable Synced Lyrics"
            checked={config.synced_lyrics.enabled}
            onChange={(v) =>
              patch((d) => {
                d.synced_lyrics.enabled = v;
                return d;
              })
            }
          />
        </div>

        <SettingRow
          title="Primary Lyrics Provider"
          description="Strictly 2 providers (LRClib & YouTube Music). Automatically falls back to the second provider if not found."
          control={
            <select
              aria-label="Primary Lyrics Provider"
              value={config.synced_lyrics.preferred_provider}
              onChange={(e) =>
                patch((d) => {
                  d.synced_lyrics.preferred_provider = e.target.value as LyricsProviderId;
                  return d;
                })
              }
              className="h-9 rounded-lg bg-bg-raised border border-border-hairline px-3 text-[13px] text-ink-primary"
            >
              <option value="lrclib">LRClib (Default)</option>
              <option value="ytmusic">YouTube Music</option>
            </select>
          }
        />

        <SettingRow
          title="Ambient Album Art Backdrop"
          description="Soft cover color wash behind the full-stage Karaoke Lyrics view."
          control={
            <Switch
              label="Ambient Album Art Backdrop"
              checked={config.synced_lyrics.ambient_backdrop}
              onChange={(v) =>
                patch((d) => {
                  d.synced_lyrics.ambient_backdrop = v;
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="Show Line Timecodes"
          description="Display [mm:ss] timestamps alongside synchronized lines."
          control={
            <Switch
              label="Show Line Timecodes"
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

      {/* 6. Plugin: SponsorBlock */}
      <Card padding="md" className="space-y-1">
        <div className="pb-2 flex items-center justify-between">
          <Heading level={3}>SponsorBlock</Heading>
          <Switch
            label="Enable SponsorBlock"
            checked={config.sponsorblock.enabled}
            onChange={(v) =>
              patch((d) => {
                d.sponsorblock.enabled = v;
                return d;
              })
            }
          />
        </div>

        <SettingRow
          title="Skip Categories"
          description="Automatically jump over non-music intros, outros, and sponsor segments."
          control={
            <div className="flex flex-wrap justify-end gap-1.5 max-w-md">
              {SPONSOR_CATEGORIES.map((c) => {
                const active = config.sponsorblock.categories.includes(c.id);
                return (
                  <button
                    key={c.id}
                    type="button"
                    onClick={() => toggleSponsorCategory(c.id)}
                    className={`bragi-pressable h-7 px-2.5 rounded-md text-[11px] font-medium border cursor-pointer ${
                      active
                        ? 'bg-accent-subtle text-accent border-accent/40'
                        : 'bg-bg-raised text-ink-muted border-border-hairline hover:text-ink-primary'
                    }`}
                  >
                    {c.label}
                  </button>
                );
              })}
            </div>
          }
        />

        <SettingRow
          title="Show Undo Skip Toast"
          description="Display a brief Undo button whenever SponsorBlock skips a segment."
          control={
            <Switch
              label="Show Undo Skip Toast"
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

      {/* 7. Plugin: Discord Rich Presence */}
      <Card padding="md" className="space-y-1">
        <div className="pb-2 flex items-center justify-between">
          <Heading level={3}>Discord Rich Presence</Heading>
          <Switch
            label="Enable Discord Rich Presence"
            checked={config.discord.enabled}
            onChange={(v) =>
              patch((d) => {
                d.discord.enabled = v;
                return d;
              })
            }
          />
        </div>

        <SettingRow
          title="Auto-Reconnect to Discord"
          description="Automatically retry connecting to the local Discord client every 5 seconds when disconnected."
          control={
            <Switch
              label="Auto-Reconnect to Discord"
              checked={config.discord.auto_reconnect}
              onChange={(v) =>
                patch((d) => {
                  d.discord.auto_reconnect = v;
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="Status Display Text"
          description="Choose what Discord shows in your member list status."
          control={
            <select
              aria-label="Status Display Text"
              value={config.discord.status_display_type}
              onChange={(e) =>
                patch((d) => {
                  d.discord.status_display_type = e.target.value as DiscordStatusDisplay;
                  return d;
                })
              }
              className="h-9 rounded-lg bg-bg-raised border border-border-hairline px-3 text-[13px] text-ink-primary"
            >
              <option value="title">Listening to Song Title</option>
              <option value="artist">Listening to Artist</option>
              <option value="app">Listening to Bragi</option>
            </select>
          }
        />

        <SettingRow
          title="Hide Duration Left"
          description="Hide elapsed/remaining progress bar on Discord."
          control={
            <Switch
              label="Hide Duration Left"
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
          title="Show Listen Button"
          description="Attach a 'Listen on YouTube Music' link button to your Discord activity."
          control={
            <Switch
              label="Show Listen Button"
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
          title="Clear Presence When Paused"
          description="Automatically clear your Discord activity after music stays paused for the configured timeout."
          control={
            <div className="flex items-center gap-3">
              <div className="flex items-center gap-1.5">
                <Input
                  type="number"
                  mono
                  min={1}
                  max={120}
                  step={1}
                  disabled={!config.discord.activity_timeout_enabled}
                  value={Math.max(1, Math.round(config.discord.clear_on_pause_timeout_secs / 60))}
                  onChange={(e) =>
                    patch((d) => {
                      const mins = Math.max(1, Math.min(120, Number(e.target.value) || 10));
                      d.discord.clear_on_pause_timeout_secs = mins * 60;
                      return d;
                    })
                  }
                  className="w-20 text-right"
                />
                <Text as="span" size="xs" tone="muted">
                  min
                </Text>
              </div>
              <Switch
                label="Clear Presence When Paused"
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

      {/* 8. Plugin: Do Not Track (Privacy) */}
      <Card padding="md" className="space-y-1">
        <div className="pb-2 flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Heading level={3}>Do Not Track</Heading>
            <Badge variant="moss" mono>
              <ShieldCheck size={11} strokeWidth={1.75} />
              {privacyStats.telemetry_blocked + privacyStats.ads_pruned + privacyStats.params_stripped} Blocked
            </Badge>
          </div>
          <Switch
            label="Enable Do Not Track"
            checked={config.do_not_track.enabled}
            onChange={(v) =>
              patch((d) => {
                d.do_not_track.enabled = v;
                return d;
              })
            }
          />
        </div>

        <SettingRow
          title="Send DNT & Sec-GPC Headers"
          description="Attach Do-Not-Track and Global Privacy Control headers on outbound API requests."
          control={
            <Switch
              label="Send DNT Headers"
              checked={config.do_not_track.send_dnt_headers}
              onChange={(v) =>
                patch((d) => {
                  d.do_not_track.send_dnt_headers = v;
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="SponsorBlock Hash-Prefix Privacy"
          description="Query SponsorBlock using a 4-char SHA-256 prefix so full video IDs are never sent in plaintext."
          control={
            <Switch
              label="SponsorBlock Hash-Prefix Privacy"
              checked={config.do_not_track.use_sponsorblock_hash_prefix}
              onChange={(v) =>
                patch((d) => {
                  d.do_not_track.use_sponsorblock_hash_prefix = v;
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="Strip Tracking Parameters"
          description="Automatically remove si, pp, feature, and utm_* tracking parameters from copied/shared URLs."
          control={
            <Switch
              label="Strip Tracking Parameters"
              checked={config.do_not_track.strip_tracking_params}
              onChange={(v) =>
                patch((d) => {
                  d.do_not_track.strip_tracking_params = v;
                  return d;
                })
              }
            />
          }
        />
      </Card>
    </div>
  );
}
