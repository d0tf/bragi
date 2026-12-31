// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { UpdateToast } from '@/components/overlays/UpdateToast';
import { useAppStore } from '@/stores/appStore';

describe('UpdateToast', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useAppStore.setState({
      activeTab: 'home',
      activeCollection: null,
      queueOpen: false,
      updateStatus: 'idle',
      availableUpdate: null,
      updateProgress: null,
      updateError: null,
      dismissedUpdateVersion: null,
    });
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('renders available update notification, triggers install, and supports dismissal', () => {
    const installAppUpdate = vi.fn(async () => {});
    useAppStore.setState({
      updateStatus: 'available',
      availableUpdate: {
        available: true,
        current_version: '0.1.2',
        version: '0.1.3',
        notes: 'Prefetch improvements',
        pub_date: '2026-12-30',
      },
      installAppUpdate,
    });

    render(<UpdateToast />);
    expect(screen.getByText('Update available')).toBeTruthy();
    expect(screen.getByText('v0.1.3')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: 'Install' }));
    expect(installAppUpdate).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole('button', { name: 'Dismiss update notification' }));
    expect(useAppStore.getState().dismissedUpdateVersion).toBe('0.1.3');
    expect(screen.queryByText('Update available')).toBeNull();
  });

  it('hides on Settings page, shifts left when queue drawer is open, and renders download progress', () => {
    useAppStore.setState({
      activeTab: 'settings',
      activeCollection: null,
      updateStatus: 'available',
      availableUpdate: {
        available: true,
        current_version: '0.1.2',
        version: '0.1.3',
        notes: null,
        pub_date: null,
      },
    });

    const { rerender } = render(<UpdateToast />);
    expect(screen.queryByText('Update available')).toBeNull();

    useAppStore.setState({
      activeTab: 'home',
      queueOpen: true,
      updateStatus: 'downloading',
      updateProgress: { downloaded: 6400, total: 10000 },
    });
    rerender(<UpdateToast />);

    const status = screen.getByRole('status');
    expect(status.className).toContain('right-[380px]');
    expect(screen.getByText('Installing update')).toBeTruthy();
    expect(screen.getByText('v0.1.3 · 64%')).toBeTruthy();
  });

  it('renders retry and dismiss actions when update installation fails', () => {
    const installAppUpdate = vi.fn(async () => {});
    useAppStore.setState({
      updateStatus: 'error',
      updateError: 'Signature verification failed',
      availableUpdate: {
        available: true,
        current_version: '0.1.2',
        version: '0.1.3',
        notes: null,
        pub_date: null,
      },
      installAppUpdate,
    });

    render(<UpdateToast />);
    expect(screen.getByText('Update failed')).toBeTruthy();
    expect(screen.getByText('Signature verification failed')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(installAppUpdate).toHaveBeenCalledTimes(1);
  });
});
