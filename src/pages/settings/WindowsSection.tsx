import { Card, Heading, SettingRow, Toggle } from '@/components/ui';
import type { AppConfig } from '@/types/bragi';
import type { SettingsPatchFn } from './types';

export interface WindowsSectionProps {
  config: AppConfig;
  patch: SettingsPatchFn;
}

export function WindowsSection({ config, patch }: WindowsSectionProps) {
  return (
    <section id="settings-windows" className="space-y-3 scroll-mt-6">
      <Heading level={3}>Windows</Heading>
      <Card padding="none">
        <SettingRow
          title="Close to system tray"
          description="Keep music playing when you close the window."
          control={
            <Toggle
              label="Close to system tray"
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
          title="Minimize to system tray"
          description="Hide the taskbar button when you minimize Bragi."
          control={
            <Toggle
              label="Minimize to system tray"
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
          title="Ultra-low-RAM tray mode"
          description="Unload the UI process when sent to the tray to minimize memory usage while music keeps playing. Re-opening takes a brief moment."
          control={
            <Toggle
              label="Ultra-low-RAM tray mode"
              checked={Boolean(config.general.unload_webview_in_tray)}
              onChange={(v) =>
                patch((d) => {
                  d.general.unload_webview_in_tray = v;
                  return d;
                })
              }
            />
          }
        />

        <SettingRow
          title="Start at Windows login"
          description="Launch Bragi automatically when you sign in to Windows."
          control={
            <Toggle
              label="Start at Windows login"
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
    </section>
  );
}
