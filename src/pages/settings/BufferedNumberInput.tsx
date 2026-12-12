import type { ComponentProps } from 'react';
import { Input } from '@/components/ui';

export function BufferedNumberInput({
  value,
  min,
  max,
  integer = false,
  onCommit,
  ...rest
}: Omit<
  ComponentProps<typeof Input>,
  'value' | 'defaultValue' | 'onChange' | 'onFocus' | 'onBlur' | 'onKeyDown' | 'type'
> & {
  value: number;
  min: number;
  max: number;
  integer?: boolean;
  onCommit: (next: number) => void;
}) {
  const commit = (el: HTMLInputElement) => {
    const raw = el.value.trim();
    const parsed = raw === '' ? Number.NaN : Number(raw);
    if (!Number.isFinite(parsed)) {
      el.value = String(value);
      return;
    }
    const normalized = integer ? Math.round(parsed) : parsed;
    const clamped = Math.max(min, Math.min(max, normalized));
    el.value = String(clamped);
    if (clamped !== value) {
      onCommit(clamped);
    }
  };

  return (
    <Input
      key={value}
      type="number"
      min={min}
      max={max}
      defaultValue={String(value)}
      onBlur={(e) => commit(e.currentTarget)}
      onKeyDown={(e) => {
        if (e.key === 'Enter') {
          e.preventDefault();
          commit(e.currentTarget);
        } else if (e.key === 'Escape') {
          e.preventDefault();
          e.currentTarget.value = String(value);
        }
      }}
      {...rest}
    />
  );
}
