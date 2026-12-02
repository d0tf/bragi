// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { LyricsToolbar, type LyricsToolbarProps } from './LyricsToolbar';

function makeProps(overrides: Partial<LyricsToolbarProps> = {}): LyricsToolbarProps {
  return {
    stageMode: 'lyrics',
    isCover: false,
    ambientEnabled: true,
    lyricsProvider: 'lrclib',
    selectedProvider: null,
    hasRomanization: true,
    showRomanization: true,
    lyricsLoading: false,
    onStageModeSwitch: vi.fn(),
    onToggleAmbient: vi.fn(),
    onSelectProvider: vi.fn(),
    onToggleRomanization: vi.fn(),
    onReloadLyrics: vi.fn(),
    onClose: vi.fn(),
    ...overrides,
  };
}

describe('LyricsToolbar', () => {
  afterEach(() => {
    cleanup();
  });

  it('places the Romaji icon toggle right next to the ambient video toggle with active crimson state', () => {
    const onToggleRomanization = vi.fn();
    const { container } = render(
      <LyricsToolbar
        {...makeProps({ showRomanization: true, onToggleRomanization })}
      />,
    );

    const ambientBtn = screen.getByRole('button', { name: /Disable ambient music video/i });
    const romajiBtn = screen.getByRole('button', { name: /Hide romanized lyrics \(Romaji\)/i });

    expect(romajiBtn.getAttribute('aria-pressed')).toBe('true');
    expect(romajiBtn.className).toContain('bg-accent-soft');
    expect(romajiBtn.className).toContain('text-accent');

    // Romaji toggle is immediately adjacent to the ambient video toggle in DOM order
    const toolbarChildren = Array.from(container.firstElementChild?.children ?? []);
    expect(toolbarChildren.indexOf(romajiBtn)).toBe(toolbarChildren.indexOf(ambientBtn) + 1);

    fireEvent.click(romajiBtn);
    expect(onToggleRomanization).toHaveBeenCalledTimes(1);
  });

  it('renders muted grey inactive state when Romaji is off and hides when unavailable or in cover mode', () => {
    const { rerender } = render(
      <LyricsToolbar {...makeProps({ showRomanization: false })} />,
    );

    const offBtn = screen.getByRole('button', { name: /Show romanized lyrics \(Romaji\)/i });
    expect(offBtn.getAttribute('aria-pressed')).toBe('false');
    expect(offBtn.className).toContain('text-ink-secondary');
    expect(offBtn.className).not.toContain('bg-accent-soft');

    rerender(<LyricsToolbar {...makeProps({ hasRomanization: false })} />);
    expect(screen.queryByRole('button', { name: /romanized lyrics/i })).toBeNull();

    rerender(<LyricsToolbar {...makeProps({ isCover: true, stageMode: 'cover' })} />);
    expect(screen.queryByRole('button', { name: /romanized lyrics/i })).toBeNull();
  });
});
