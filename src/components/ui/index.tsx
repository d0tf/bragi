import React, { useEffect, useState } from 'react';
import { clsx } from 'clsx';
import { Music } from 'lucide-react';

/**
 * Local Bragi Design System primitives.
 * All typographic styles live strictly inside these components (Retouche clean),
 * combined with Emil Kowalski's tactile press physics & shadow-ring elevation.
 */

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
    1: 'text-[26px] leading-[1.2] font-semibold tracking-[-0.025em]',
    2: 'text-[18px] leading-[1.25] font-semibold tracking-[-0.02em]',
    3: 'text-[15px] leading-[1.3] font-semibold tracking-[-0.01em]',
    4: 'text-[13px] leading-[1.35] font-semibold',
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
    xs: 'text-[11px] leading-[1.4]',
    sm: 'text-[13px] leading-[1.45]',
    md: 'text-[14px] leading-[1.5]',
    lg: 'text-[16px] leading-[1.5]',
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

export interface LabelProps extends React.LabelHTMLAttributes<HTMLLabelElement> {
  tone?: 'secondary' | 'muted' | 'primary';
  mono?: boolean;
}

export function Label({
  tone = 'secondary',
  mono = false,
  className,
  children,
  ...rest
}: LabelProps) {
  const toneStyles = {
    primary: 'text-ink-primary',
    secondary: 'text-ink-secondary',
    muted: 'text-ink-muted',
  };
  return (
    <label
      className={clsx(
        'text-[12px] leading-[1.35] font-medium block',
        toneStyles[tone],
        mono && 'font-mono tabular-nums',
        className,
      )}
      {...rest}
    >
      {children}
    </label>
  );
}
Label.displayName = 'Label';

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
    neutral: 'bg-bg-raised text-ink-secondary border-border-hairline',
    accent: 'bg-accent-subtle text-accent border-accent/25',
    moss: 'bg-moss-subtle text-moss border-moss/25',
    ember: 'bg-ember-subtle text-ember border-ember/25',
  };
  return (
    <span
      className={clsx(
        'inline-flex items-center gap-1.5 rounded-md border px-2 py-0.5 text-[11px] leading-[1.3] font-medium',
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
    primary:
      'bg-accent text-accent-ink hover:bg-accent-hover shadow-[inset_0_1px_0_rgba(255,255,255,0.22),0_4px_14px_-4px_rgba(244,63,94,0.45)]',
    secondary:
      'bg-bg-raised text-ink-primary border border-border-hairline hover:bg-bg-hover hover:border-border-strong shadow-[inset_0_1px_0_rgba(255,255,255,0.04)]',
    ghost:
      'bg-transparent text-ink-secondary hover:bg-bg-raised hover:text-ink-primary active:bg-bg-hover',
    danger:
      'bg-ember-subtle text-ember border border-ember/25 hover:bg-ember hover:text-white',
  };
  const sizeStyles = {
    sm: 'h-8 px-3 rounded-md text-[12px] font-medium gap-1.5',
    md: 'h-9 px-4 rounded-lg text-[13px] font-medium gap-2',
  };

  return (
    <button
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
  active?: boolean;
  label: string;
}

export function IconButton({
  variant = 'ghost',
  size = 'md',
  active = false,
  label,
  className,
  children,
  ...rest
}: IconButtonProps) {
  const variantStyles = {
    ghost: active
      ? 'bg-accent-subtle text-accent hover:bg-accent-subtle'
      : 'bg-transparent text-ink-secondary hover:bg-bg-raised hover:text-ink-primary active:bg-bg-hover',
    raised: active
      ? 'bg-accent text-accent-ink hover:bg-accent-hover'
      : 'bg-bg-raised text-ink-primary border border-border-hairline hover:bg-bg-hover',
    accent:
      'bg-accent text-accent-ink hover:bg-accent-hover shadow-[inset_0_1px_0_rgba(255,255,255,0.22),0_4px_16px_-4px_rgba(244,63,94,0.5)]',
    danger:
      'bg-transparent text-ink-secondary hover:bg-ember hover:text-white active:bg-ember',
  };
  const sizeStyles = {
    sm: 'h-7 w-7 rounded-md',
    md: 'h-9 w-9 rounded-lg',
    lg: 'h-10 w-10 rounded-full',
  };

  return (
    <button
      type="button"
      aria-label={label}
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

export interface InputProps extends React.InputHTMLAttributes<HTMLInputElement> {
  mono?: boolean;
}

export function Input({ mono = false, className, ...rest }: InputProps) {
  return (
    <input
      className={clsx(
        'h-9 w-full rounded-lg bg-bg-raised border border-border-hairline px-3',
        'text-[13px] leading-[1.4] text-ink-primary placeholder:text-ink-muted',
        'hover:border-border-strong focus-visible:outline-2 focus-visible:outline-offset-0 focus-visible:outline-accent focus-visible:border-accent',
        'disabled:opacity-50 transition-[border-color,background-color] duration-150',
        mono && 'font-mono tabular-nums',
        className,
      )}
      {...rest}
    />
  );
}
Input.displayName = 'Input';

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
      className={clsx(
        'bragi-pressable w-full h-9 px-3 rounded-lg flex items-center gap-2.5 text-[13px] leading-[1.35] font-medium cursor-pointer',
        'focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent',
        active
          ? 'bg-bg-raised text-ink-primary shadow-[0_0_0_1px_var(--bragi-border-hairline),inset_0_1px_0_rgba(255,255,255,0.04)]'
          : 'text-ink-secondary hover:bg-bg-card hover:text-ink-primary',
        className,
      )}
      {...rest}
    >
      <span className={clsx('shrink-0 transition-colors duration-150', active ? 'text-accent' : 'text-ink-muted')}>
        {icon}
      </span>
      <span className="truncate flex-1 text-left">{children}</span>
      {badge && (
        <span className="text-[10px] font-mono tabular-nums text-ink-muted bg-bg-deep px-1.5 py-0.5 rounded-sm border border-border-hairline">
          {badge}
        </span>
      )}
    </button>
  );
}
NavItem.displayName = 'NavItem';

export interface SwitchProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  label: string;
}

export function Switch({ checked, onChange, disabled, label }: SwitchProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={clsx(
        'relative inline-flex h-5 w-9 shrink-0 items-center rounded-full border transition-[background-color,border-color] duration-150 cursor-pointer',
        'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent',
        'disabled:opacity-45 disabled:pointer-events-none',
        checked
          ? 'bg-accent border-accent'
          : 'bg-bg-raised border-border-strong hover:border-ink-muted',
      )}
    >
      <span
        className={clsx(
          'pointer-events-none inline-block h-3.5 w-3.5 rounded-full transition-transform duration-150 ease-[var(--ease-out)]',
          checked
            ? 'translate-x-[18px] bg-accent-ink'
            : 'translate-x-[3px] bg-ink-secondary',
        )}
      />
    </button>
  );
}
Switch.displayName = 'Switch';

export interface CardProps extends React.HTMLAttributes<HTMLDivElement> {
  padding?: 'none' | 'sm' | 'md' | 'lg';
}

export function Card({ padding = 'md', className, children, ...rest }: CardProps) {
  const padStyles = {
    none: '',
    sm: 'p-2',
    md: 'p-4',
    lg: 'p-5',
  };
  return (
    <div
      className={clsx(
        'rounded-xl bg-bg-card bragi-surface',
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
    <div className="flex items-center justify-between gap-6 py-3 border-b border-border-hairline last:border-b-0">
      <div className="min-w-0 flex-1">
        <div className="text-[13px] leading-[1.4] font-medium text-ink-primary">{title}</div>
        {description && (
          <div className="text-[12px] leading-[1.45] text-ink-muted mt-0.5 max-w-[65ch]">{description}</div>
        )}
      </div>
      <div className="shrink-0">{control}</div>
    </div>
  );
}
SettingRow.displayName = 'SettingRow';

export interface MediaCoverProps {
  src?: string | null;
  alt: string;
  className?: string;
  imgClassName?: string;
  iconSize?: number;
  loading?: 'lazy' | 'eager';
}

export function MediaCover({
  src,
  alt,
  className,
  imgClassName,
  iconSize = 18,
  loading = 'lazy',
}: MediaCoverProps) {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [src]);

  const cleanSrc = src?.trim() ?? '';
  if (!cleanSrc || failed) {
    return (
      <div
        aria-label={alt}
        className={clsx(
          'flex items-center justify-center bg-bg-deep text-ink-muted',
          className,
        )}
      >
        <Music size={iconSize} strokeWidth={1.65} />
      </div>
    );
  }

  return (
    <img
      src={cleanSrc}
      alt={alt}
      loading={loading}
      onError={() => setFailed(true)}
      className={clsx('object-cover bg-bg-deep', className, imgClassName)}
    />
  );
}
MediaCover.displayName = 'MediaCover';
