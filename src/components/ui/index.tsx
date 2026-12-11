import React, { useEffect, useRef, useState } from 'react';
import { clsx } from 'clsx';
import { ChevronDown, GripVertical, Music, Pause, Play, Search, X } from 'lucide-react';
import { formatTime, isAllowedArtworkUrl, isGoogleArtworkHost } from '@/lib/tauri';

/**
 * Bragi Design System v2 UI primitives (DESIGN.md §2 & §7).
 * All typographic styles, tokens, and motion hooks live exclusively here.
 * Zero hardcoded hex values; crimson (`accent` / `accent-fill`) reserved for playback & primary actions.
 */

export function BragiMark({
  size = 18,
  className,
}: {
  size?: number;
  className?: string;
}) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 24 24"
      width={size}
      height={size}
      aria-hidden="true"
      className={clsx('shrink-0 text-accent', className)}
    >
      <path
        d="M8.5 3.5V20.5M8.5 3.5L15.5 7.75L8.5 12L15.5 16.25L8.5 20.5"
        fill="none"
        stroke="currentColor"
        strokeWidth="2.25"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}
BragiMark.displayName = 'BragiMark';

export function Wordmark({
  className,
  children,
  ...rest
}: React.HTMLAttributes<HTMLSpanElement>) {
  return (
    <span
      className={clsx(
        'font-display text-[16px] leading-[20px] font-semibold tracking-[0.01em] text-ink-primary select-none',
        className,
      )}
      {...rest}
    >
      {children}
    </span>
  );
}
Wordmark.displayName = 'Wordmark';

export interface DisplayProps extends React.HTMLAttributes<HTMLHeadingElement> {
  tone?: 'primary' | 'secondary';
}

export function Display({ tone = 'primary', className, children, ...rest }: DisplayProps) {
  return (
    <h1
      className={clsx(
        'font-display text-[44px] leading-[48px] font-semibold tracking-[-0.01em]',
        tone === 'primary' ? 'text-ink-primary' : 'text-ink-secondary',
        className,
      )}
      {...rest}
    >
      {children}
    </h1>
  );
}
Display.displayName = 'Display';

export interface HeadingProps extends React.HTMLAttributes<HTMLHeadingElement> {
  level?: 1 | 2 | 3 | 4;
  tone?: 'primary' | 'secondary' | 'accent';
}

export function Heading({
  level = 2,
  tone = 'primary',
  className,
  children,
  ...rest
}: HeadingProps) {
  const Tag = `h${level}` as 'h1' | 'h2' | 'h3' | 'h4';
  const sizeStyles: Record<1 | 2 | 3 | 4, string> = {
    1: 'font-display text-[28px] leading-[1.15] font-semibold tracking-[-0.005em]',
    2: 'font-sans text-[18px] leading-[1.25] font-bold tracking-[-0.01em]',
    3: 'font-sans text-[15px] leading-[1.3] font-bold tracking-[-0.005em]',
    4: 'font-sans text-[14px] leading-[1.35] font-medium',
  };
  const toneStyles = {
    primary: 'text-ink-primary',
    secondary: 'text-ink-secondary',
    accent: 'text-accent',
  };

  return (
    <Tag className={clsx(sizeStyles[level], toneStyles[tone], className)} {...rest}>
      {children}
    </Tag>
  );
}
Heading.displayName = 'Heading';

export interface TextProps extends React.HTMLAttributes<HTMLParagraphElement> {
  as?: 'p' | 'span' | 'div';
  size?: 'xs' | 'sm' | 'md' | 'lg';
  tone?: 'primary' | 'secondary' | 'muted' | 'accent' | 'moss' | 'ember';
  weight?: 'normal' | 'medium' | 'semibold';
  align?: 'left' | 'center' | 'right';
  mono?: boolean;
  truncate?: boolean;
}

export function Text({
  as = 'p',
  size = 'sm',
  tone = 'primary',
  weight = 'normal',
  align,
  mono = false,
  truncate = false,
  className,
  children,
  ...rest
}: TextProps) {
  const Tag = as;
  const sizeStyles = {
    xs: 'text-[11px] leading-[14px]',
    sm: 'text-[13px] leading-[18px]',
    md: 'text-[14px] leading-[20px]',
    lg: 'text-[16px] leading-[24px]',
  };
  const toneStyles = {
    primary: 'text-ink-primary',
    secondary: 'text-ink-secondary',
    muted: 'text-ink-muted',
    accent: 'text-accent',
    moss: 'text-moss',
    ember: 'text-ember',
  };
  const weightStyles = {
    normal: 'font-normal',
    medium: 'font-medium',
    semibold: 'font-semibold',
  };
  const alignStyles = {
    left: 'text-left',
    center: 'text-center',
    right: 'text-right',
  };

  return (
    <Tag
      className={clsx(
        sizeStyles[size],
        toneStyles[tone],
        weightStyles[weight],
        align && alignStyles[align],
        mono && 'font-mono tabular-nums',
        truncate && 'truncate',
        className,
      )}
      {...rest}
    >
      {children}
    </Tag>
  );
}
Text.displayName = 'Text';

export interface LabelProps extends React.HTMLAttributes<HTMLElement> {
  as?: 'label' | 'span' | 'div';
  htmlFor?: string;
  tone?: 'muted' | 'secondary' | 'primary';
}

export function Label({
  as = 'span',
  tone = 'muted',
  className,
  children,
  ...rest
}: LabelProps) {
  const Tag = as;
  const toneStyles = {
    muted: 'text-ink-muted',
    secondary: 'text-ink-secondary',
    primary: 'text-ink-primary',
  };
  return (
    <Tag
      className={clsx(
        'text-[11px] leading-[14px] font-medium tracking-[0.08em] uppercase block',
        toneStyles[tone],
        className,
      )}
      {...rest}
    >
      {children}
    </Tag>
  );
}
Label.displayName = 'Label';

export interface MonoProps extends React.HTMLAttributes<HTMLSpanElement> {
  as?: 'span' | 'div';
  tone?: 'primary' | 'secondary' | 'muted' | 'accent';
  align?: 'left' | 'center' | 'right';
}

export function Mono({
  as = 'span',
  tone = 'muted',
  align,
  className,
  children,
  ...rest
}: MonoProps) {
  const Tag = as;
  const toneStyles = {
    primary: 'text-ink-primary',
    secondary: 'text-ink-secondary',
    muted: 'text-ink-muted',
    accent: 'text-accent',
  };
  const alignStyles = {
    left: 'text-left',
    center: 'text-center',
    right: 'text-right',
  };
  return (
    <Tag
      className={clsx(
        'font-mono tabular-nums text-[12px] leading-[16px]',
        toneStyles[tone],
        align && alignStyles[align],
        className,
      )}
      {...rest}
    >
      {children}
    </Tag>
  );
}
Mono.displayName = 'Mono';

export interface LyricProps extends React.HTMLAttributes<HTMLSpanElement> {
  tone?: 'primary' | 'secondary' | 'muted';
}

export function Lyric({ tone = 'secondary', className, children, ...rest }: LyricProps) {
  const toneStyles = {
    primary: 'text-ink-primary',
    secondary: 'text-ink-secondary',
    muted: 'text-ink-muted',
  };
  return (
    <span
      className={clsx(
        'font-display text-[28px] leading-[38px] font-medium tracking-[-0.005em]',
        toneStyles[tone],
        className,
      )}
      {...rest}
    >
      {children}
    </span>
  );
}
Lyric.displayName = 'Lyric';

export function LyricActive({
  className,
  children,
  ...rest
}: React.HTMLAttributes<HTMLSpanElement>) {
  return (
    <span
      className={clsx(
        'font-display text-[34px] leading-[42px] font-semibold tracking-[-0.01em] text-ink-primary',
        className,
      )}
      {...rest}
    >
      {children}
    </span>
  );
}
LyricActive.displayName = 'LyricActive';

export function Kbd({
  className,
  children,
  ...rest
}: React.HTMLAttributes<HTMLElement>) {
  return (
    <kbd
      className={clsx(
        'inline-flex items-center justify-center h-5 px-1.5 rounded-sm bg-bg-deep bragi-inset-strong',
        'font-mono text-[11px] leading-[14px] font-medium text-ink-muted shrink-0',
        className,
      )}
      {...rest}
    >
      {children}
    </kbd>
  );
}
Kbd.displayName = 'Kbd';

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
}

export function Input({ mono = false, className, ...rest }: InputProps) {
  return (
    <input
      className={clsx(
        'h-9 w-full rounded-md bg-bg-raised bragi-inset-strong px-3',
        'text-[13px] leading-[18px] text-ink-primary placeholder:text-ink-muted',
        'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
        'disabled:opacity-50 transition-[background-color,box-shadow] duration-150',
        mono && 'font-mono tabular-nums',
        className,
      )}
      {...rest}
    />
  );
}
Input.displayName = 'Input';

export interface SelectProps extends React.SelectHTMLAttributes<HTMLSelectElement> {
  containerClassName?: string;
}

export function Select({ containerClassName, className, children, ...rest }: SelectProps) {
  return (
    <div className={clsx('relative inline-flex items-center', containerClassName)}>
      <select
        className={clsx(
          'appearance-none h-9 rounded-md bg-bg-raised bragi-inset-strong pl-3 pr-9',
          'text-[13px] leading-[18px] text-ink-primary hover:bg-bg-hover cursor-pointer',
          'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
          'disabled:opacity-50 transition-[background-color] duration-150',
          className,
        )}
        {...rest}
      >
        {children}
      </select>
      <ChevronDown
        size={15}
        strokeWidth={1.75}
        aria-hidden="true"
        className="pointer-events-none absolute right-2.5 text-ink-secondary"
      />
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

/** Backwards-compatible alias for Toggle */
export const Switch = Toggle;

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

export interface MediaCoverProps {
  src?: string | null;
  fallbackSrc?: string | readonly (string | null | undefined)[] | null;
  alt: string;
  className?: string;
  imgClassName?: string;
  iconSize?: number;
  loading?: 'lazy' | 'eager';
}

function extractHostname(url: string): string {
  try {
    return new URL(url).hostname.toLowerCase().replace(/\.$/, '');
  } catch {
    return '';
  }
}

function buildMediaCandidates(
  src?: string | null,
  fallbackSrc?: string | readonly (string | null | undefined)[] | null,
): string[] {
  const rawList: (string | null | undefined)[] = [src];
  if (Array.isArray(fallbackSrc)) {
    rawList.push(...fallbackSrc);
  } else if (typeof fallbackSrc === 'string') {
    rawList.push(fallbackSrc);
  }

  const out: string[] = [];
  for (const item of rawList) {
    const clean = item?.trim() ?? '';
    if (clean && isAllowedArtworkUrl(clean) && !out.includes(clean)) {
      out.push(clean);
    }
  }
  return out;
}

export const MediaCover = React.memo(function MediaCover({
  src,
  fallbackSrc,
  alt,
  className,
  imgClassName,
  iconSize = 18,
  loading = 'lazy',
}: MediaCoverProps) {
  const candidates = buildMediaCandidates(src, fallbackSrc);
  const candidatesKey = candidates.join('\n');

  const [prevCandidatesKey, setPrevCandidatesKey] = useState(candidatesKey);
  const [candidateIdx, setCandidateIdx] = useState(0);
  const [retryAttempt, setRetryAttempt] = useState(0);
  const [waitingRetry, setWaitingRetry] = useState(false);
  const [failed, setFailed] = useState(false);
  const retryTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  if (prevCandidatesKey !== candidatesKey) {
    setPrevCandidatesKey(candidatesKey);
    setCandidateIdx(0);
    setRetryAttempt(0);
    setWaitingRetry(false);
    setFailed(false);
  }

  useEffect(() => {
    if (retryTimerRef.current !== null) {
      clearTimeout(retryTimerRef.current);
      retryTimerRef.current = null;
    }

    return () => {
      if (retryTimerRef.current !== null) {
        clearTimeout(retryTimerRef.current);
        retryTimerRef.current = null;
      }
    };
  }, [candidatesKey]);

  const activeSrc = candidates[candidateIdx] ?? '';

  if (!activeSrc || failed) {
    return (
      <div
        aria-label={alt}
        className={clsx(
          'flex items-center justify-center bg-bg-raised text-ink-muted',
          className,
        )}
      >
        <Music size={iconSize} strokeWidth={1.65} />
      </div>
    );
  }

  if (waitingRetry) {
    return (
      <div
        aria-label={alt}
        className={clsx('bg-bg-raised', className)}
      />
    );
  }

  const handleError = () => {
    const activeHost = extractHostname(activeSrc);
    const isGoogleCdn = isGoogleArtworkHost(activeHost);
    const hasCrossHostFallback = candidates
      .slice(candidateIdx + 1)
      .some((u) => extractHostname(u) !== activeHost);

    // Google's artwork CDN occasionally returns transient HTTP 429 on bursts.
    // Retry with jittered backoff before falling back (1 fast retry when a cross-CDN
    // fallback like i.ytimg.com exists, 2 retries for albums/artists/playlists).
    const maxRetries = isGoogleCdn ? (hasCrossHostFallback ? 1 : 2) : 0;

    if (retryAttempt < maxRetries) {
      const baseMs = retryAttempt === 0 ? 450 : 1400;
      const jitterMs = Math.floor(Math.random() * 350);
      setWaitingRetry(true);
      if (retryTimerRef.current !== null) {
        clearTimeout(retryTimerRef.current);
      }
      retryTimerRef.current = setTimeout(() => {
        retryTimerRef.current = null;
        setRetryAttempt((n) => n + 1);
        setWaitingRetry(false);
      }, baseMs + jitterMs);
      return;
    }

    if (candidateIdx + 1 < candidates.length) {
      setCandidateIdx((idx) => idx + 1);
      setRetryAttempt(0);
    } else {
      setFailed(true);
    }
  };

  return (
    <img
      key={`${candidateIdx}-${retryAttempt}`}
      src={activeSrc}
      alt={alt}
      loading={loading}
      decoding="async"
      referrerPolicy="no-referrer"
      onError={handleError}
      className={clsx('object-cover bg-bg-raised', className, imgClassName)}
    />
  );
});
MediaCover.displayName = 'MediaCover';

export interface MediaCardProps {
  title: string;
  subtitle?: string;
  thumbnailUrl?: string | null;
  fallbackThumbnailUrl?: string | null;
  playing?: boolean;
  paused?: boolean;
  rounded?: 'square' | 'circle';
  onClick: () => void;
  onSubtitleClick?: () => void;
  onContextMenu?: (e: React.MouseEvent) => void;
}

export function MediaCard({
  title,
  subtitle,
  thumbnailUrl,
  fallbackThumbnailUrl,
  playing = false,
  paused = false,
  rounded = 'square',
  onClick,
  onSubtitleClick,
  onContextMenu,
}: MediaCardProps) {
  const coverAndTitle = (
    <>
      <div
        className={clsx(
          'relative aspect-square w-full overflow-hidden bg-bg-raised bragi-surface mb-2.5',
          rounded === 'circle' ? 'rounded-full' : 'rounded-lg',
        )}
      >
        <MediaCover
          src={thumbnailUrl}
          fallbackSrc={fallbackThumbnailUrl}
          alt={title}
          iconSize={28}
          className="h-full w-full"
          imgClassName="bragi-media-card-img"
        />
        <span className="bragi-media-card-play absolute bottom-2.5 right-2.5">
          <PlayButton size="sm" playing={playing && !paused} decorative />
        </span>
      </div>
      <div className="flex items-center gap-1.5 min-w-0">
        {playing && <NowPlayingBars paused={paused} />}
        <Text
          as="div"
          size="md"
          weight="medium"
          tone={playing ? 'accent' : 'primary'}
          truncate
          className="flex-1 min-w-0"
        >
          {title}
        </Text>
      </div>
    </>
  );

  if (onSubtitleClick && subtitle) {
    return (
      <div className="group w-full text-left" onContextMenu={onContextMenu}>
        <button
          type="button"
          onClick={onClick}
          className="bragi-pressable block w-full text-left cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent rounded-lg"
        >
          {coverAndTitle}
        </button>
        <button
          type="button"
          onClick={onSubtitleClick}
          className="mt-0.5 block max-w-full text-left text-[13px] leading-[18px] text-ink-secondary hover:text-ink-primary hover:underline truncate cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent rounded-sm"
        >
          {subtitle}
        </button>
      </div>
    );
  }

  return (
    <button
      type="button"
      onClick={onClick}
      onContextMenu={onContextMenu}
      className={clsx(
        'group bragi-pressable w-full text-left cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent rounded-lg',
      )}
    >
      {coverAndTitle}
      {subtitle && (
        <Text as="div" size="sm" tone="secondary" truncate className="mt-0.5">
          {subtitle}
        </Text>
      )}
    </button>
  );
}
MediaCard.displayName = 'MediaCard';

export function TrackListHeader({
  showAlbum = true,
  showDuration = true,
}: {
  showAlbum?: boolean;
  showDuration?: boolean;
}) {
  const gridCols = showAlbum
    ? showDuration
      ? 'grid-cols-[28px_40px_minmax(0,1fr)_52px] @[540px]:grid-cols-[28px_40px_minmax(0,1.4fr)_minmax(0,1fr)_52px]'
      : 'grid-cols-[28px_40px_minmax(0,1fr)] @[540px]:grid-cols-[28px_40px_minmax(0,1.4fr)_minmax(0,1fr)]'
    : showDuration
      ? 'grid-cols-[28px_40px_minmax(0,1fr)_52px]'
      : 'grid-cols-[28px_40px_minmax(0,1fr)]';

  return (
    <div className={clsx('grid items-center gap-3 px-3 pb-2 border-b border-hairline', gridCols)}>
      <Label className="text-right">#</Label>
      <span aria-hidden="true" />
      <Label>Title</Label>
      {showAlbum && <Label className="hidden @[540px]:block">Album</Label>}
      {showDuration && <Label className="text-right">Time</Label>}
    </div>
  );
}
TrackListHeader.displayName = 'TrackListHeader';

export interface TrackRowProps {
  index?: number;
  title: string;
  artist: string;
  album?: string | null;
  durationSecs?: number;
  thumbnailUrl?: string | null;
  fallbackThumbnailUrl?: string | null;
  playing?: boolean;
  paused?: boolean;
  compact?: boolean;
  showAlbum?: boolean;
  showDuration?: boolean;
  onClick: () => void;
  onArtistClick?: () => void;
  onContextMenu?: (e: React.MouseEvent) => void;
  style?: React.CSSProperties;
}

export const TrackRow = React.memo(function TrackRow({
  index,
  title,
  artist,
  album,
  durationSecs = 0,
  thumbnailUrl,
  fallbackThumbnailUrl,
  playing = false,
  paused = false,
  compact = false,
  showAlbum = true,
  showDuration = true,
  onClick,
  onArtistClick,
  onContextMenu,
  style,
}: TrackRowProps) {
  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.target !== e.currentTarget) return;
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      onClick();
    }
  };

  const artistEl = onArtistClick ? (
    <button
      type="button"
      onClick={(e) => {
        e.stopPropagation();
        onArtistClick();
      }}
      className="block max-w-full text-left text-[13px] leading-[18px] text-ink-secondary hover:text-ink-primary hover:underline truncate cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent rounded-sm"
    >
      {artist}
    </button>
  ) : (
    <Text as="div" size="sm" tone="secondary" truncate>
      {artist}
    </Text>
  );

  if (compact) {
    const cls = clsx(
      'group bragi-pressable w-full h-14 px-2.5 rounded-md flex items-center gap-3 text-left cursor-pointer',
      'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
      playing ? 'bg-accent-soft' : 'hover:bg-bg-raised',
    );
    const body = (
      <>
        <div className="relative h-10 w-10 rounded-sm overflow-hidden bg-bg-raised shrink-0">
          <MediaCover
            src={thumbnailUrl}
            fallbackSrc={fallbackThumbnailUrl}
            alt={title}
            iconSize={16}
            className="h-full w-full"
            imgClassName="bragi-media-card-img"
          />
          {playing && (
            <span className="absolute inset-0 bg-bg-deep/70 flex items-center justify-center">
              <NowPlayingBars paused={paused} />
            </span>
          )}
        </div>
        <div className="min-w-0 flex-1">
          <Text
            as="div"
            size="md"
            weight="medium"
            tone={playing ? 'accent' : 'primary'}
            truncate
          >
            {title}
          </Text>
          {artistEl}
        </div>
        {durationSecs > 0 && (
          <Mono tone="muted" align="right" className="shrink-0">
            {formatTime(durationSecs)}
          </Mono>
        )}
      </>
    );

    if (onArtistClick) {
      return (
        <div
          role="button"
          tabIndex={0}
          onClick={onClick}
          onKeyDown={handleKeyDown}
          onContextMenu={onContextMenu}
          style={style}
          className={cls}
        >
          {body}
        </div>
      );
    }

    return (
      <button
        type="button"
        onClick={onClick}
        onContextMenu={onContextMenu}
        style={style}
        className={cls}
      >
        {body}
      </button>
    );
  }

  const rowCls = clsx(
    'group bragi-pressable w-full h-14 px-3 rounded-md grid items-center gap-3 text-left cursor-pointer',
    'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
    showAlbum
      ? showDuration
        ? 'grid-cols-[28px_40px_minmax(0,1fr)_52px] @[540px]:grid-cols-[28px_40px_minmax(0,1.4fr)_minmax(0,1fr)_52px]'
        : 'grid-cols-[28px_40px_minmax(0,1fr)] @[540px]:grid-cols-[28px_40px_minmax(0,1.4fr)_minmax(0,1fr)]'
      : showDuration
        ? 'grid-cols-[28px_40px_minmax(0,1fr)_52px]'
        : 'grid-cols-[28px_40px_minmax(0,1fr)]',
    playing ? 'bg-accent-soft' : 'hover:bg-bg-raised',
  );
  const rowBody = (
    <>
      <div className="flex items-center justify-end">
        {playing ? (
          <NowPlayingBars paused={paused} />
        ) : (
          <Mono tone="muted" align="right">
            {typeof index === 'number' ? index + 1 : ''}
          </Mono>
        )}
      </div>
      <MediaCover
        src={thumbnailUrl}
        fallbackSrc={fallbackThumbnailUrl}
        alt={title}
        iconSize={15}
        className="h-10 w-10 rounded-sm shrink-0"
      />
      <div className="min-w-0">
        <Text
          as="div"
          size="md"
          weight="medium"
          tone={playing ? 'accent' : 'primary'}
          truncate
        >
          {title}
        </Text>
        {artistEl}
      </div>
      {showAlbum && (
        <Text as="div" size="sm" tone="secondary" truncate className="hidden @[540px]:block">
          {album || ''}
        </Text>
      )}
      {showDuration && (
        <Mono tone="muted" align="right">
          {durationSecs > 0 ? formatTime(durationSecs) : ''}
        </Mono>
      )}
    </>
  );

  if (onArtistClick) {
    return (
      <div
        role="button"
        tabIndex={0}
        onClick={onClick}
        onKeyDown={handleKeyDown}
        onContextMenu={onContextMenu}
        style={style}
        className={rowCls}
      >
        {rowBody}
      </div>
    );
  }

  return (
    <button
      type="button"
      onClick={onClick}
      onContextMenu={onContextMenu}
      style={style}
      className={rowCls}
    >
      {rowBody}
    </button>
  );
});
TrackRow.displayName = 'TrackRow';

export interface QueueItemProps {
  title: string;
  artist: string;
  durationSecs?: number;
  thumbnailUrl?: string | null;
  fallbackThumbnailUrl?: string | null;
  current?: boolean;
  played?: boolean;
  paused?: boolean;
  draggable?: boolean;
  dragging?: boolean;
  dropIndicator?: 'before' | 'after' | null;
  onDragStart?: (e: React.DragEvent) => void;
  onDragOver?: (e: React.DragEvent) => void;
  onDrop?: (e: React.DragEvent) => void;
  onDragEnd?: (e: React.DragEvent) => void;
  onRemove?: () => void;
  onMoveUp?: () => void;
  onMoveDown?: () => void;
  onContextMenu?: (e: React.MouseEvent) => void;
  onClick: () => void;
  onArtistClick?: () => void;
}

export const QueueItem = React.memo(function QueueItem({
  title,
  artist,
  durationSecs = 0,
  thumbnailUrl,
  fallbackThumbnailUrl,
  current = false,
  played = false,
  paused = false,
  draggable = false,
  dragging = false,
  dropIndicator = null,
  onDragStart,
  onDragOver,
  onDrop,
  onDragEnd,
  onRemove,
  onMoveUp,
  onMoveDown,
  onContextMenu,
  onClick,
  onArtistClick,
}: QueueItemProps) {
  const cls = clsx(
    'group relative bragi-pressable w-full h-14 flex items-center gap-2.5 p-2 rounded-md text-left cursor-pointer',
    'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
    current ? 'bg-accent-soft' : 'hover:bg-bg-raised',
    played && !current && 'opacity-60 hover:opacity-100 transition-opacity duration-150',
    draggable && 'select-none',
    dragging && 'opacity-45',
  );

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.altKey && e.key === 'ArrowUp' && onMoveUp) {
      e.preventDefault();
      onMoveUp();
      return;
    }
    if (e.altKey && e.key === 'ArrowDown' && onMoveDown) {
      e.preventDefault();
      onMoveDown();
      return;
    }
    if (e.target !== e.currentTarget) return;
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      onClick();
    }
  };

  const content = (
    <>
      {dropIndicator === 'before' && (
        <span
          aria-hidden="true"
          className="pointer-events-none absolute inset-x-2 top-0 h-0.5 rounded-full bg-accent"
        />
      )}
      {dropIndicator === 'after' && (
        <span
          aria-hidden="true"
          className="pointer-events-none absolute inset-x-2 bottom-0 h-0.5 rounded-full bg-accent"
        />
      )}
      {draggable && (
        <span
          aria-hidden="true"
          className="shrink-0 -ml-1 text-ink-muted opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 cursor-grab transition-opacity duration-150"
        >
          <GripVertical size={14} strokeWidth={1.75} />
        </span>
      )}
      <div className="pointer-events-none relative h-10 w-10 rounded-sm overflow-hidden bg-bg-raised shrink-0">
        <MediaCover
          src={thumbnailUrl}
          fallbackSrc={fallbackThumbnailUrl}
          alt={title}
          iconSize={15}
          className="h-full w-full"
        />
        {current && (
          <span className="absolute inset-0 bg-bg-deep/70 flex items-center justify-center">
            <NowPlayingBars paused={paused} />
          </span>
        )}
      </div>
      <div className="min-w-0 flex-1">
        <Text
          as="div"
          size="md"
          weight="medium"
          tone={current ? 'accent' : 'primary'}
          truncate
        >
          {title}
        </Text>
        {onArtistClick ? (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onArtistClick();
            }}
            className="block max-w-full text-left text-[13px] leading-[18px] text-ink-secondary hover:text-ink-primary hover:underline truncate cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent rounded-sm"
          >
            {artist}
          </button>
        ) : (
          <Text as="div" size="sm" tone="secondary" truncate>
            {artist}
          </Text>
        )}
      </div>
      {durationSecs > 0 && (
        <Mono tone="muted" align="right" className="shrink-0">
          {formatTime(durationSecs)}
        </Mono>
      )}
      {onRemove && (
        <button
          type="button"
          aria-label="Remove from queue"
          title="Remove from queue"
          onClick={(e) => {
            e.stopPropagation();
            onRemove();
          }}
          className="h-6 w-6 rounded-sm inline-flex items-center justify-center shrink-0 text-ink-muted hover:text-ink-primary hover:bg-bg-hover opacity-0 group-hover:opacity-100 focus-visible:opacity-100 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent transition-opacity duration-150 cursor-pointer"
        >
          <X size={14} strokeWidth={1.75} />
        </button>
      )}
    </>
  );

  const dragProps = draggable
    ? {
        draggable: true,
        onDragStart,
        onDragEnter: (e: React.DragEvent) => e.preventDefault(),
        onDragOver,
        onDrop,
        onDragEnd,
      }
    : {};

  if (onArtistClick || onRemove) {
    return (
      <div
        role="button"
        tabIndex={0}
        data-queue-current={current ? 'true' : undefined}
        onClick={onClick}
        onKeyDown={handleKeyDown}
        onContextMenu={onContextMenu}
        className={cls}
        {...dragProps}
      >
        {content}
      </div>
    );
  }

  return (
    <button
      type="button"
      data-queue-current={current ? 'true' : undefined}
      onClick={onClick}
      onKeyDown={handleKeyDown}
      onContextMenu={onContextMenu}
      className={cls}
      {...dragProps}
    >
      {content}
    </button>
  );
});
QueueItem.displayName = 'QueueItem';
