import React from 'react';
import { clsx } from 'clsx';
import { ChevronDown, Pause, Play, Search, X } from 'lucide-react';
import { Kbd, Text } from './typography';

export interface BadgeProps extends React.HTMLAttributes<HTMLSpanElement> {
  variant?: 'neutral' | 'accent' | 'moss' | 'ember';
  mono?: boolean;
}

export function Badge({
  variant = 'neutral',
  mono = false,
  className,
  children,
  ...rest
}: BadgeProps) {
  const styles = {
    neutral: 'bg-bg-hover text-ink-secondary',
    accent: 'bg-accent-soft text-accent',
    moss: 'bg-moss-soft text-moss',
    ember: 'bg-ember-soft text-ember',
  };
  return (
    <span
      className={clsx(
        'inline-flex items-center gap-1.5 h-[22px] rounded-sm px-2 text-[11px] leading-[14px] font-medium whitespace-nowrap',
        styles[variant],
        mono && 'font-mono tabular-nums',
        className,
      )}
      {...rest}
    >
      {children}
    </span>
  );
}
Badge.displayName = 'Badge';

export interface ChipProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  selected?: boolean;
  count?: number;
}

export function Chip({
  selected = false,
  count,
  className,
  children,
  ...rest
}: ChipProps) {
  return (
    <button
      type="button"
      aria-pressed={selected}
      className={clsx(
        'bragi-pressable inline-flex items-center justify-center gap-1.5 h-8 px-3.5 rounded-full text-[13px] leading-[18px] font-medium cursor-pointer whitespace-nowrap',
        'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
        'disabled:opacity-45 disabled:pointer-events-none',
        selected
          ? 'bg-ink-primary text-bg-canvas'
          : 'bg-bg-raised text-ink-secondary hover:bg-bg-hover hover:text-ink-primary',
        className,
      )}
      {...rest}
    >
      <span>{children}</span>
      {typeof count === 'number' && (
        <span
          className={clsx(
            'font-mono tabular-nums text-[11px] leading-[14px]',
            selected ? 'text-bg-canvas/75' : 'text-ink-muted',
          )}
        >
          {count}
        </span>
      )}
    </button>
  );
}
Chip.displayName = 'Chip';

export interface SegmentedControlOption<T extends string> {
  value: T;
  label: string;
  icon?: React.ReactNode;
}

export interface SegmentedControlProps<T extends string> {
  value: T | null | undefined;
  options: readonly SegmentedControlOption<T>[];
  onChange: (value: T) => void;
  ariaLabel?: string;
  className?: string;
}

/**
 * Symmetric concentric segmented switcher (DESIGN.md §3 & §7):
 * - Outer track: 36px height (`h-9`), 4px uniform inset (`p-1`), 10px radius (`rounded-md`).
 * - Inner item: 28px height (`h-7`), 6px radius (`rounded-sm`) -> exact concentric `10 - 4 = 6px`
 *   and symmetric `4 + 28 + 4 = 36px` on all 4 sides.
 * - Neutral active fill (`bg-bg-hover`), never crimson.
 */
export function SegmentedControl<T extends string>({
  value,
  options,
  onChange,
  ariaLabel,
  className,
}: SegmentedControlProps<T>) {
  return (
    <div
      role="group"
      aria-label={ariaLabel}
      className={clsx(
        'inline-flex items-center h-9 p-1 gap-1 rounded-md bg-bg-card bragi-surface shrink-0',
        className,
      )}
    >
      {options.map((opt) => {
        const active = value === opt.value;
        return (
          <button
            key={opt.value}
            type="button"
            aria-pressed={active}
            onClick={() => onChange(opt.value)}
            className={clsx(
              'bragi-pressable inline-flex items-center justify-center gap-1.5 h-7 px-3 rounded-sm text-[12px] leading-none font-medium whitespace-nowrap cursor-pointer',
              'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
              active
                ? 'bg-bg-hover text-ink-primary'
                : 'text-ink-secondary hover:text-ink-primary',
            )}
          >
            {opt.icon}
            <span>{opt.label}</span>
          </button>
        );
      })}
    </div>
  );
}
SegmentedControl.displayName = 'SegmentedControl';

export interface ButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: 'primary' | 'secondary' | 'ghost' | 'danger';
  size?: 'sm' | 'md';
  loading?: boolean;
}

export function Button({
  variant = 'secondary',
  size = 'md',
  loading = false,
  disabled,
  className,
  children,
  ...rest
}: ButtonProps) {
  const variantStyles = {
    primary: 'bg-accent-fill text-on-accent hover:bg-accent-fill-hover',
    secondary: 'bg-bg-raised text-ink-primary bragi-inset-strong hover:bg-bg-hover',
    ghost:
      'bg-transparent text-ink-secondary hover:bg-bg-raised hover:text-ink-primary active:bg-bg-hover',
    danger: 'bg-ember-soft text-ember hover:bg-ember hover:text-on-accent',
  };
  const sizeStyles = {
    sm: 'h-[30px] px-3 rounded-md text-[13px] leading-[18px] font-medium gap-1.5',
    md: 'h-9 px-4 rounded-md text-[14px] leading-[20px] font-medium gap-2',
  };

  return (
    <button
      type="button"
      disabled={disabled || loading}
      className={clsx(
        'bragi-pressable inline-flex items-center justify-center whitespace-nowrap cursor-pointer',
        'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
        'disabled:opacity-45 disabled:pointer-events-none',
        variantStyles[variant],
        sizeStyles[size],
        className,
      )}
      {...rest}
    >
      {loading && (
        <span
          aria-hidden="true"
          className="h-3.5 w-3.5 rounded-full border-2 border-current border-t-transparent animate-spin"
        />
      )}
      {children}
    </button>
  );
}
Button.displayName = 'Button';

export interface IconButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: 'ghost' | 'raised' | 'accent' | 'danger';
  size?: 'sm' | 'md' | 'lg';
  pressed?: boolean;
  /** Legacy alias for `pressed` */
  active?: boolean;
  label: string;
}

export function IconButton({
  variant = 'ghost',
  size = 'md',
  pressed,
  active,
  label,
  className,
  children,
  ...rest
}: IconButtonProps) {
  const isPressed = pressed ?? active;
  const variantStyles = {
    ghost: isPressed
      ? 'bg-accent-soft text-accent hover:bg-accent-soft'
      : 'bg-transparent text-ink-secondary hover:bg-bg-raised hover:text-ink-primary active:bg-bg-hover',
    raised: isPressed
      ? 'bg-accent-soft text-accent'
      : 'bg-bg-raised text-ink-secondary bragi-inset-strong hover:bg-bg-hover hover:text-ink-primary',
    accent: 'bg-accent-fill text-on-accent hover:bg-accent-fill-hover',
    danger: 'bg-transparent text-ink-secondary hover:bg-ember hover:text-on-accent active:bg-ember',
  };
  const sizeStyles = {
    sm: 'h-[30px] w-[30px] rounded-md',
    md: 'h-9 w-9 rounded-md',
    lg: 'h-11 w-11 rounded-full',
  };

  return (
    <button
      type="button"
      aria-label={label}
      aria-pressed={typeof isPressed === 'boolean' ? isPressed : undefined}
      title={label}
      className={clsx(
        'bragi-pressable inline-flex items-center justify-center cursor-pointer shrink-0',
        'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
        'disabled:opacity-40 disabled:pointer-events-none',
        variantStyles[variant],
        sizeStyles[size],
        className,
      )}
      {...rest}
    >
      {children}
    </button>
  );
}
IconButton.displayName = 'IconButton';

export interface PlayButtonProps
  extends Omit<React.ButtonHTMLAttributes<HTMLButtonElement>, 'children'> {
  size?: 'md' | 'sm';
  playing?: boolean;
  loading?: boolean;
  label?: string;
  /** Render as a decorative span inside a parent button (e.g. MediaCard) to avoid nested interactive elements. */
  decorative?: boolean;
}

export function PlayButton({
  size = 'md',
  playing = false,
  loading = false,
  label,
  decorative = false,
  className,
  ...rest
}: PlayButtonProps) {
  const iconSize = size === 'sm' ? 15 : 18;
  const dims = size === 'sm' ? 'h-9 w-9' : 'h-11 w-11';
  const content = loading ? (
    <span className="h-4 w-4 rounded-full border-2 border-on-accent border-t-transparent animate-spin" />
  ) : playing ? (
    <Pause size={iconSize} fill="currentColor" strokeWidth={0} />
  ) : (
    <Play size={iconSize} fill="currentColor" strokeWidth={0} className="translate-x-[1px]" />
  );

  if (decorative) {
    return (
      <span
        aria-hidden="true"
        className={clsx(
          'inline-flex items-center justify-center rounded-full bg-accent-fill text-on-accent bragi-floating shrink-0',
          dims,
          className,
        )}
      >
        {content}
      </span>
    );
  }

  return (
    <button
      type="button"
      aria-label={label ?? (playing ? 'Pause' : 'Play')}
      title={label ?? (playing ? 'Pause' : 'Play')}
      className={clsx(
        'bragi-pressable inline-flex items-center justify-center rounded-full bg-accent-fill hover:bg-accent-fill-hover text-on-accent cursor-pointer shrink-0',
        'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
        'disabled:opacity-40 disabled:pointer-events-none',
        dims,
        className,
      )}
      {...rest}
    >
      {content}
    </button>
  );
}
PlayButton.displayName = 'PlayButton';

export interface InputProps extends React.InputHTMLAttributes<HTMLInputElement> {
  mono?: boolean;
  compact?: boolean;
  tone?: 'primary' | 'secondary';
}

export const Input = React.forwardRef<HTMLInputElement, InputProps>(function Input(
  { mono = false, compact = false, tone = 'primary', className, ...rest },
  ref,
) {
  return (
    <input
      ref={ref}
      className={clsx(
        'w-full bg-bg-raised bragi-inset-strong placeholder:text-ink-muted',
        compact
          ? 'h-6 rounded-sm px-1 text-[11px] leading-[14px]'
          : 'h-9 rounded-md px-3 text-[13px] leading-[18px]',
        tone === 'secondary' ? 'text-ink-secondary' : 'text-ink-primary',
        'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
        'disabled:opacity-50 transition-[background-color,box-shadow] duration-150',
        mono && 'font-mono tabular-nums',
        className,
      )}
      {...rest}
    />
  );
});
Input.displayName = 'Input';

export interface SelectProps extends React.SelectHTMLAttributes<HTMLSelectElement> {
  containerClassName?: string;
  compact?: boolean;
  hideChevron?: boolean;
}

export function Select({
  containerClassName,
  compact = false,
  hideChevron = false,
  className,
  children,
  ...rest
}: SelectProps) {
  return (
    <div className={clsx('relative inline-flex items-center', containerClassName)}>
      <select
        className={clsx(
          'appearance-none bg-bg-raised bragi-inset-strong cursor-pointer',
          compact
            ? clsx('h-6 rounded-sm text-[10px] leading-[14px] text-ink-secondary', hideChevron ? 'px-1' : 'pl-2 pr-7')
            : clsx('h-9 rounded-md text-[13px] leading-[18px] text-ink-primary', hideChevron ? 'px-3' : 'pl-3 pr-9'),
          'hover:bg-bg-hover',
          'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
          'disabled:opacity-50 transition-[background-color] duration-150',
          className,
        )}
        {...rest}
      >
        {children}
      </select>
      {!hideChevron && (
        <ChevronDown
          size={compact ? 12 : 15}
          strokeWidth={1.75}
          aria-hidden="true"
          className={clsx(
            'pointer-events-none absolute text-ink-secondary',
            compact ? 'right-1.5' : 'right-2.5',
          )}
        />
      )}
    </div>
  );
}
Select.displayName = 'Select';

export interface SearchFieldProps
  extends Omit<React.InputHTMLAttributes<HTMLInputElement>, 'size'> {
  compact?: boolean;
  shortcut?: string;
  onClear?: () => void;
  containerClassName?: string;
}

export const SearchField = React.forwardRef<HTMLInputElement, SearchFieldProps>(
  function SearchField(
    { compact = false, shortcut, value, onClear, containerClassName, className, ...rest },
    ref,
  ) {
    const hasValue = typeof value === 'string' ? value.length > 0 : Boolean(value);
    return (
      <div
        className={clsx(
          'bragi-search-field relative flex items-center gap-2 rounded-md bragi-inset-strong transition-[background-color,box-shadow] duration-150',
          compact ? 'h-8 bg-bg-card px-2.5' : 'h-10 bg-bg-raised px-3',
          containerClassName,
        )}
      >
        <Search size={compact ? 14 : 16} strokeWidth={1.75} className="text-ink-muted shrink-0" />
        <input
          ref={ref}
          type="text"
          autoComplete="off"
          autoCorrect="off"
          autoCapitalize="off"
          spellCheck={false}
          value={value}
          className={clsx(
            'min-w-0 flex-1 bg-transparent text-ink-primary placeholder:text-ink-muted outline-none',
            compact ? 'text-[13px] leading-[18px]' : 'text-[14px] leading-[20px]',
            className,
          )}
          {...rest}
        />
        {hasValue && onClear ? (
          <button
            type="button"
            aria-label="Clear search"
            onClick={onClear}
            className="h-5 w-5 rounded-sm flex items-center justify-center text-ink-muted hover:text-ink-primary hover:bg-bg-hover cursor-pointer shrink-0"
          >
            <X size={12} strokeWidth={1.75} />
          </button>
        ) : shortcut ? (
          <Kbd>{shortcut}</Kbd>
        ) : null}
      </div>
    );
  },
);
SearchField.displayName = 'SearchField';

export interface NavItemProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  active?: boolean;
  icon: React.ReactNode;
  badge?: string;
}

export function NavItem({
  active = false,
  icon,
  badge,
  className,
  children,
  ...rest
}: NavItemProps) {
  return (
    <button
      type="button"
      aria-current={active ? 'page' : undefined}
      className={clsx(
        'bragi-pressable w-full h-[38px] px-3 rounded-md flex items-center gap-3 text-[14px] leading-[20px] font-medium cursor-pointer',
        'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
        active
          ? 'bg-bg-raised text-ink-primary'
          : 'text-ink-secondary hover:bg-bg-card hover:text-ink-primary',
        className,
      )}
      {...rest}
    >
      <span
        className={clsx(
          'shrink-0 transition-colors duration-150',
          active ? 'text-accent' : 'text-ink-secondary',
        )}
      >
        {icon}
      </span>
      <span className="truncate flex-1 text-left">{children}</span>
      {badge && (
        <span className="font-mono tabular-nums text-[11px] leading-[14px] text-ink-muted bg-bg-deep px-1.5 py-0.5 rounded-sm bragi-inset-strong shrink-0">
          {badge}
        </span>
      )}
    </button>
  );
}
NavItem.displayName = 'NavItem';

export interface ToggleProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  label: string;
}

export function Toggle({ checked, onChange, disabled, label }: ToggleProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={clsx(
        'relative inline-flex h-5 w-9 shrink-0 items-center rounded-full transition-[background-color,box-shadow] duration-150 cursor-pointer',
        'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
        'disabled:opacity-45 disabled:pointer-events-none',
        checked ? 'bg-accent-fill' : 'bg-bg-hover bragi-inset-strong',
      )}
    >
      <span
        className={clsx(
          'pointer-events-none inline-block h-3.5 w-3.5 rounded-full transition-transform duration-150 ease-[var(--ease-out)]',
          checked
            ? 'translate-x-[19px] bg-on-accent'
            : 'translate-x-[3px] bg-ink-secondary',
        )}
      />
    </button>
  );
}
Toggle.displayName = 'Toggle';

export interface CardProps extends React.HTMLAttributes<HTMLDivElement> {
  padding?: 'none' | 'sm' | 'md' | 'lg';
}

export function Card({ padding = 'md', className, children, ...rest }: CardProps) {
  const padStyles = {
    none: '',
    sm: 'p-2',
    md: 'p-4',
    lg: 'p-6',
  };
  return (
    <div
      className={clsx(
        'rounded-lg bg-bg-card bragi-surface',
        padStyles[padding],
        className,
      )}
      {...rest}
    >
      {children}
    </div>
  );
}
Card.displayName = 'Card';

export interface SettingRowProps {
  title: string;
  description?: string;
  control: React.ReactNode;
}

export function SettingRow({ title, description, control }: SettingRowProps) {
  return (
    <div className="flex items-center justify-between gap-6 py-4 px-5 border-b border-hairline last:border-b-0">
      <div className="min-w-0 flex-1 space-y-0.5">
        <Text as="div" size="md" weight="medium" tone="primary">
          {title}
        </Text>
        {description && (
          <Text as="div" size="sm" tone="secondary" className="max-w-[60ch]">
            {description}
          </Text>
        )}
      </div>
      <div className="shrink-0">{control}</div>
    </div>
  );
}
SettingRow.displayName = 'SettingRow';

export function NowPlayingBars({
  paused = false,
  className,
}: {
  paused?: boolean;
  className?: string;
}) {
  return (
    <span
      aria-label="Playing"
      className={clsx('inline-flex items-end gap-[2px] h-3.5 shrink-0', className)}
    >
      {[
        { delay: '0ms', height: '100%' },
        { delay: '260ms', height: '78%' },
        { delay: '520ms', height: '92%' },
      ].map((bar, idx) => (
        <span
          key={idx}
          style={{
            height: bar.height,
            animationDelay: bar.delay,
            animationPlayState: paused ? 'paused' : 'running',
          }}
          className="bragi-now-playing-bar w-[2.5px] rounded-full bg-accent"
        />
      ))}
    </span>
  );
}
NowPlayingBars.displayName = 'NowPlayingBars';
