// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SponsorBlockToast } from '@/components/player/SponsorBlockToast';
import { useAppStore } from '@/stores/appStore';

describe('SponsorBlockToast', () => {
  const origUndo = useAppStore.getState().undoSponsorSkip;
  const origDismiss = useAppStore.getState().dismissSponsorToast;

  beforeEach(() => {
    useAppStore.setState({
      sponsorToast: null,
      undoSponsorSkip: origUndo,
      dismissSponsorToast: origDismiss,
    });
  });

  afterEach(() => {
    useAppStore.setState({
      sponsorToast: null,
      undoSponsorSkip: origUndo,
      dismissSponsorToast: origDismiss,
    });
    cleanup();
    vi.restoreAllMocks();
  });

  it('renders nothing when sponsorToast is null', () => {
    const { container } = render(<SponsorBlockToast />);
    expect(container.firstChild).toBeNull();
  });

  it('renders skipped category and timestamps and invokes undo and dismiss handlers', () => {
    const undoSpy = vi.fn(async () => {});
    const dismissSpy = vi.fn();

    useAppStore.setState({
      sponsorToast: {
        category: 'music_offtopic',
        from_secs: 0,
        to_secs: 18,
        uuid: 'seg-uuid-1',
      },
      undoSponsorSkip: undoSpy,
      dismissSponsorToast: dismissSpy,
    });

    render(<SponsorBlockToast />);

    expect(screen.getByRole('status')).toBeTruthy();
    expect(screen.getByText('Skipped music offtopic')).toBeTruthy();
    expect(screen.getByText('0:00 → 0:18')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: /undo/i }));
    expect(undoSpy).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole('button', { name: /dismiss/i }));
    expect(dismissSpy).toHaveBeenCalledTimes(1);
  });
});
