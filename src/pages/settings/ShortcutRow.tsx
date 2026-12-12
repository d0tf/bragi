import { X } from 'lucide-react';
import { Kbd, SettingRow, Text } from '@/components/ui';
import { formatShortcutLabel } from '@/lib/shortcuts';

export interface ShortcutRowProps {
  label: string;
  description: string;
  binding: string;
  isRecording: boolean;
  onToggleRecord: () => void;
  onBlurRecord: () => void;
  onClear: () => void;
}

export function ShortcutRow({
  label,
  description,
  binding,
  isRecording,
  onToggleRecord,
  onBlurRecord,
  onClear,
}: ShortcutRowProps) {
  const hasBinding = binding.trim().length > 0;

  return (
    <SettingRow
      title={label}
      description={description}
      control={
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            data-shortcut-capture={isRecording ? 'true' : undefined}
            aria-label={
              isRecording
                ? `Recording shortcut for ${label}. Press keys, Backspace to clear, or Escape to cancel.`
                : `Change ${label} shortcut (current: ${formatShortcutLabel(binding)})`
            }
            aria-pressed={isRecording}
            onClick={onToggleRecord}
            onBlur={onBlurRecord}
            className={`bragi-pressable inline-flex items-center justify-center min-w-[104px] h-8 px-2.5 rounded-md cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent ${
              isRecording
                ? 'bg-accent-soft text-accent ring-1 ring-accent'
                : 'bg-bg-raised hover:bg-bg-hover bragi-inset-strong'
            }`}
          >
            {isRecording ? (
              <Text
                as="span"
                size="xs"
                tone="accent"
                weight="medium"
                className="animate-pulse"
              >
                Press keys...
              </Text>
            ) : (
              <Kbd
                className={
                  hasBinding ? 'text-ink-primary' : 'text-ink-muted opacity-70'
                }
              >
                {formatShortcutLabel(binding)}
              </Kbd>
            )}
          </button>
          {hasBinding && (
            <button
              type="button"
              aria-label={`Clear ${label} shortcut`}
              title="Clear shortcut"
              onClick={onClear}
              className="bragi-pressable inline-flex items-center justify-center h-8 w-8 rounded-md text-ink-muted hover:bg-bg-hover hover:text-ink-primary cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
            >
              <X size={14} strokeWidth={1.75} />
            </button>
          )}
        </div>
      }
    />
  );
}
