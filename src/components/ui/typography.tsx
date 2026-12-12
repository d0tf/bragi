import type React from 'react';
import { clsx } from 'clsx';

/**
 * Bragi Design System v2 typographic primitives (DESIGN.md §2).
 * All typographic styles live exclusively here.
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
