import { openUrl } from '@tauri-apps/plugin-opener';
import { Download, Globe, RefreshCw, Star } from 'lucide-react';
import { Button, Card, Heading, Kbd, Mono, SettingRow } from '@/components/ui';
import type { AppUpdateStatus } from '@/stores/appStore';
import type { UpdateCheckResult, UpdateProgressEvent } from '@/types/bragi';
import { APP_VERSION, BRAGI_GITHUB_URL, BRAGI_WEBSITE_URL } from './types';

export interface AboutSectionProps {
  updateStatus: AppUpdateStatus;
  availableUpdate: UpdateCheckResult | null;
  updateProgress: UpdateProgressEvent | null;
  updateError: string | null;
  checkForAppUpdate: (opts?: { silent?: boolean }) => Promise<void>;
  installAppUpdate: () => Promise<void>;
}

export function AboutSection({
  updateStatus,
  availableUpdate,
  updateProgress,
  updateError,
  checkForAppUpdate,
  installAppUpdate,
}: AboutSectionProps) {
  return (
    <section id="settings-about" className="space-y-3 scroll-mt-6">
      <Heading level={3}>About</Heading>
      <Card padding="none">
        <SettingRow
          title="Bragi"
          description="Desktop YouTube Music client with built-in privacy protection."
          control={<Mono tone="secondary">v{APP_VERSION}</Mono>}
        />
        <SettingRow
          title="Updates"
          description={
            updateStatus === 'checking'
              ? 'Checking GitHub Releases for updates...'
              : updateStatus === 'available' && availableUpdate?.version
                ? `Version v${availableUpdate.version} is available and verified.`
                : updateStatus === 'downloading'
                  ? updateProgress?.total && updateProgress.total > 0
                    ? `Downloading update (${Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))}%)...`
                    : 'Downloading and installing update...'
                  : updateStatus === 'up-to-date'
                    ? 'Bragi is up to date.'
                    : updateStatus === 'error' && updateError
                      ? updateError
                      : 'Signed automatic updates via GitHub Releases.'
          }
          control={
            <div className="flex items-center gap-2">
              {updateStatus === 'available' && availableUpdate?.version ? (
                <>
                  <Button
                    variant="primary"
                    size="sm"
                    onClick={() => void installAppUpdate()}
                  >
                    <Download size={14} strokeWidth={1.75} />
                    Install v{availableUpdate.version}
                  </Button>
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => void checkForAppUpdate()}
                  >
                    Recheck
                  </Button>
                </>
              ) : (
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={updateStatus === 'checking' || updateStatus === 'downloading'}
                  onClick={() => void checkForAppUpdate()}
                >
                  <RefreshCw
                    size={14}
                    strokeWidth={1.75}
                    className={
                      updateStatus === 'checking' || updateStatus === 'downloading'
                        ? 'animate-spin'
                        : ''
                    }
                  />
                  {updateStatus === 'checking'
                    ? 'Checking...'
                    : updateStatus === 'downloading'
                      ? 'Installing...'
                      : 'Check for updates'}
                </Button>
              )}
            </div>
          }
        />
        <SettingRow
          title="Support Bragi"
          description="Open source on GitHub — star the repository to support development."
          control={
            <div className="flex items-center gap-2">
              <Button
                variant="secondary"
                size="sm"
                onClick={() => void openUrl(BRAGI_WEBSITE_URL).catch(() => {})}
              >
                <Globe size={14} strokeWidth={1.75} />
                Website
              </Button>
              <Button
                variant="secondary"
                size="sm"
                onClick={() => void openUrl(BRAGI_GITHUB_URL).catch(() => {})}
              >
                <Star size={14} strokeWidth={1.75} />
                Star on GitHub
              </Button>
            </div>
          }
        />
        <SettingRow
          title="Keyboard shortcuts"
          description="Reserved app shortcuts for search, settings, sidebar, and zoom."
          control={
            <div className="flex flex-wrap justify-end gap-2">
              <Kbd>Ctrl K</Kbd>
              <Kbd>Ctrl ,</Kbd>
              <Kbd>Ctrl B</Kbd>
              <Kbd>Ctrl =</Kbd>
              <Kbd>Ctrl -</Kbd>
              <Kbd>Ctrl 0</Kbd>
            </div>
          }
        />
      </Card>
    </section>
  );
}
