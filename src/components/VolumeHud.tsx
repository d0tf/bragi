import { Volume2, VolumeX } from 'lucide-react';
import { Text } from '@/components/ui';
import { useAppStore } from '@/stores/appStore';

export function VolumeHud() {
  const volumeHudValue = useAppStore((s) => s.volumeHudValue);
  if (volumeHudValue === null) return null;

  return (
    <div
      role="status"
      aria-live="polite"
      className="bragi-toast-enter bragi-floating fixed bottom-24 right-6 z-50 rounded-xl bg-bg-card/95 px-4 py-2.5 flex items-center gap-3 backdrop-blur-md pointer-events-none"
    >
      {volumeHudValue <= 0 ? (
        <VolumeX size={16} strokeWidth={1.75} className="text-ink-muted" />
      ) : (
        <Volume2 size={16} strokeWidth={1.75} className="text-accent" />
      )}
      <div className="w-28 h-1.5 rounded-full bg-bg-raised overflow-hidden">
        <div
          style={{ width: `${Math.min(100, Math.max(0, volumeHudValue))}%` }}
          className="h-full bg-accent rounded-full transition-[width] duration-75"
        />
      </div>
      <Text as="span" size="sm" weight="semibold" tone="primary" align="right" mono className="w-11">
        {volumeHudValue.toFixed(volumeHudValue % 1 === 0 ? 0 : 1)}%
      </Text>
    </div>
  );
}
