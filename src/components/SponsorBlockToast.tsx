import { FastForward, RotateCcw, X } from 'lucide-react';
import { Button, IconButton, Text } from '@/components/ui';
import { formatTime } from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';

export function SponsorBlockToast() {
  const toast = useAppStore((s) => s.sponsorToast);
  const undoSponsorSkip = useAppStore((s) => s.undoSponsorSkip);
  const dismiss = useAppStore((s) => s.dismissSponsorToast);

  if (!toast) return null;

  const label = toast.category.replace(/_/g, ' ');

  return (
    <div
      role="status"
      aria-live="polite"
      className="bragi-toast-enter bragi-floating fixed bottom-24 left-1/2 -translate-x-1/2 z-50 rounded-xl bg-bg-card/95 backdrop-blur-md px-4 py-2.5 flex items-center gap-3"
    >
      <FastForward size={15} strokeWidth={1.75} className="text-accent shrink-0" />
      <div>
        <Text as="div" size="xs" weight="medium" tone="primary">
          Skipped {label}
        </Text>
        <Text as="div" size="xs" tone="muted" mono>
          {formatTime(toast.from_secs)} → {formatTime(toast.to_secs)}
        </Text>
      </div>
      <Button variant="secondary" size="sm" onClick={() => void undoSponsorSkip()}>
        <RotateCcw size={12} strokeWidth={1.75} />
        Undo
      </Button>
      <IconButton label="Dismiss" size="sm" onClick={dismiss}>
        <X size={13} strokeWidth={1.75} />
      </IconButton>
    </div>
  );
}
