import { AlertCircle, Download, RefreshCw, X } from 'lucide-react';
import { Button, IconButton, Mono, Text } from '@/components/ui';
import { useAppStore } from '@/stores/appStore';

export function UpdateToast() {
  const updateStatus = useAppStore((s) => s.updateStatus);
  const availableUpdate = useAppStore((s) => s.availableUpdate);
  const updateProgress = useAppStore((s) => s.updateProgress);
  const updateError = useAppStore((s) => s.updateError);
  const dismissedUpdateVersion = useAppStore((s) => s.dismissedUpdateVersion);
  const installAppUpdate = useAppStore((s) => s.installAppUpdate);
  const dismissUpdateToast = useAppStore((s) => s.dismissUpdateToast);
  const queueOpen = useAppStore((s) => s.queueOpen);
  const activeTab = useAppStore((s) => s.activeTab);
  const activeCollection = useAppStore((s) => s.activeCollection);

  const version = availableUpdate?.version ?? null;
  if (!version) return null;

  // Settings → About already surfaces the dedicated update row with Install / progress controls.
  const onSettingsPage = activeTab === 'settings' && !activeCollection;
  if (onSettingsPage) return null;

  const isDownloading = updateStatus === 'downloading';
  const isAvailable = updateStatus === 'available';
  const isError = updateStatus === 'error';

  if (!isDownloading && !isAvailable && !isError) return null;
  if (!isDownloading && dismissedUpdateVersion === version) return null;

  const progressPct =
    updateProgress?.total && updateProgress.total > 0
      ? Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))
      : null;

  const positionClass = queueOpen ? 'right-[380px]' : 'right-5';

  return (
    <div
      role="status"
      aria-live="polite"
      className={`bragi-toast-enter bragi-floating fixed bottom-24 ${positionClass} z-50 rounded-lg bg-bg-card px-4 py-2.5 flex items-center gap-3 max-w-[360px]`}
    >
      {isDownloading ? (
        <>
          <RefreshCw
            size={15}
            strokeWidth={1.75}
            className="text-ink-secondary shrink-0 animate-spin"
          />
          <div className="min-w-0">
            <Text as="div" size="sm" weight="medium" tone="primary">
              Installing update
            </Text>
            <Mono as="div" tone="muted">
              {progressPct !== null ? `v${version} · ${progressPct}%` : `v${version}...`}
            </Mono>
          </div>
        </>
      ) : isError ? (
        <>
          <AlertCircle size={15} strokeWidth={1.75} className="text-ember shrink-0" />
          <div className="min-w-0 flex-1">
            <Text as="div" size="sm" weight="medium" tone="primary">
              Update failed
            </Text>
            <Text as="div" size="xs" tone="secondary" className="truncate">
              {updateError || `Could not install v${version}.`}
            </Text>
          </div>
          <Button variant="secondary" size="sm" onClick={() => void installAppUpdate()}>
            Retry
          </Button>
          <IconButton
            label="Dismiss update notification"
            size="sm"
            onClick={dismissUpdateToast}
          >
            <X size={14} strokeWidth={1.75} />
          </IconButton>
        </>
      ) : (
        <>
          <Download size={15} strokeWidth={1.75} className="text-ink-primary shrink-0" />
          <div className="min-w-0">
            <Text as="div" size="sm" weight="medium" tone="primary">
              Update available
            </Text>
            <Mono as="div" tone="muted">
              v{version}
            </Mono>
          </div>
          <Button variant="primary" size="sm" onClick={() => void installAppUpdate()}>
            Install
          </Button>
          <IconButton
            label="Dismiss update notification"
            size="sm"
            onClick={dismissUpdateToast}
          >
            <X size={14} strokeWidth={1.75} />
          </IconButton>
        </>
      )}
    </div>
  );
}
