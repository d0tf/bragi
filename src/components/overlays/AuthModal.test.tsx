// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AuthState } from '@/types/bragi';

type EventHandler<T = unknown> = (ev: { payload: T }) => void;

const eventHandlers = new Map<string, EventHandler>();
const unlistenMock = vi.fn();
const mockListen = vi.fn(async (name: string, handler: EventHandler) => {
  eventHandlers.set(name, handler);
  return unlistenMock;
});
const mockOpenUrl = vi.fn(async () => {});
const mockStartYtmWebviewLogin = vi.fn(async () => {});
const mockCancelYtmLogin = vi.fn(async () => {});
const mockLoginWithCookie = vi.fn<(raw: string) => Promise<AuthState>>();
const mockLogout = vi.fn<() => Promise<AuthState>>();

vi.mock('@tauri-apps/api/event', () => ({
  listen: mockListen,
}));

vi.mock('@tauri-apps/plugin-opener', () => ({
  openUrl: mockOpenUrl,
}));

vi.mock('@/lib/tauri', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/tauri')>();
  return {
    ...actual,
    bragiApi: {
      ...actual.bragiApi,
      startYtmWebviewLogin: mockStartYtmWebviewLogin,
      cancelYtmLogin: mockCancelYtmLogin,
      loginWithCookie: mockLoginWithCookie,
      logout: mockLogout,
    },
  };
});

const { useAppStore } = await import('@/stores/appStore');
const { AuthModal } = await import('@/components/overlays/AuthModal');

const GUEST_AUTH: AuthState = {
  is_logged_in: false,
  account_name: null,
  account_handle: null,
  avatar_url: null,
};

const SIGNED_IN_AUTH: AuthState = {
  is_logged_in: true,
  account_name: 'Bragi Listener',
  account_handle: '@skald',
  avatar_url: null,
};

describe('AuthModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    eventHandlers.clear();
    mockLoginWithCookie.mockResolvedValue(SIGNED_IN_AUTH);
    mockLogout.mockResolvedValue(GUEST_AUTH);
    useAppStore.setState({
      authModalOpen: true,
      auth: GUEST_AUTH,
    });
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('renders nothing when closed', () => {
    useAppStore.setState({ authModalOpen: false });
    const { container } = render(<AuthModal />);
    expect(container.firstChild).toBeNull();
  });

  it('starts isolated WebView2 popup login, handles webview-error, and cancels on external close', async () => {
    const { rerender } = render(<AuthModal />);

    fireEvent.click(screen.getByRole('button', { name: /sign in with youtube music/i }));
    await waitFor(() => {
      expect(mockStartYtmWebviewLogin).toHaveBeenCalledTimes(1);
    });

    expect(screen.getByText(/waiting for youtube music sign-in/i)).toBeTruthy();
    await waitFor(() => {
      expect(eventHandlers.has('auth:webview-closed')).toBe(true);
      expect(eventHandlers.has('auth:webview-error')).toBe(true);
    });

    // Webview error stops waiting state and displays error message
    act(() => {
      eventHandlers.get('auth:webview-error')?.({ payload: 'Keyring unavailable' });
    });
    expect(screen.getByText('Keyring unavailable')).toBeTruthy();
    expect(screen.queryByText(/waiting for youtube music sign-in/i)).toBeNull();

    // Restart popup login, then simulate external modal close (e.g. Alt+Left)
    fireEvent.click(screen.getByRole('button', { name: /sign in with youtube music/i }));
    await waitFor(() => {
      expect(screen.getByText(/waiting for youtube music sign-in/i)).toBeTruthy();
    });

    act(() => {
      useAppStore.setState({ authModalOpen: false });
    });
    rerender(<AuthModal />);

    expect(mockCancelYtmLogin).toHaveBeenCalledTimes(1);
  });

  it('auto-closes modal when auth becomes logged in while waiting for popup', async () => {
    render(<AuthModal />);
    fireEvent.click(screen.getByRole('button', { name: /sign in with youtube music/i }));

    await waitFor(() => {
      expect(screen.getByText(/waiting for youtube music sign-in/i)).toBeTruthy();
    });

    act(() => {
      useAppStore.setState({ auth: SIGNED_IN_AUTH });
    });

    expect(useAppStore.getState().authModalOpen).toBe(false);
    expect(mockCancelYtmLogin).not.toHaveBeenCalled();
  });

  it('supports cookie fallback tabs, clipboard paste, manual connect, and 512 KB size guard', async () => {
    const readTextMock = vi.fn(async () => 'SAPISID=abc; SID=xyz');
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { readText: readTextMock },
    });

    const { container } = render(<AuthModal />);

    fireEvent.click(screen.getByRole('button', { name: /sign in with a browser cookie/i }));
    fireEvent.click(screen.getByRole('button', { name: /open youtube music/i }));
    expect(mockOpenUrl).toHaveBeenCalledWith('https://music.youtube.com');

    // Oversized cookies.txt (> 512 KB) is rejected client-side
    const fileInput = container.querySelector('input[type="file"]') as HTMLInputElement;
    const hugeFile = new File(['x'], 'huge.txt', { type: 'text/plain' });
    Object.defineProperty(hugeFile, 'size', { value: 512 * 1024 + 1 });
    fireEvent.change(fileInput, { target: { files: [hugeFile] } });
    expect(screen.getByText(/too large \(max 512 kb\)/i)).toBeTruthy();
    expect(mockLoginWithCookie).not.toHaveBeenCalled();

    // Switch to DevTools tab and paste from clipboard
    fireEvent.click(screen.getByRole('button', { name: /no extension \(devtools\)/i }));
    fireEvent.click(screen.getByRole('button', { name: /paste from clipboard & connect/i }));

    await waitFor(() => {
      expect(mockLoginWithCookie).toHaveBeenCalledWith('SAPISID=abc; SID=xyz');
    });
    expect(useAppStore.getState().authModalOpen).toBe(false);
  });

  it('displays connected account details and signs out on request', async () => {
    useAppStore.setState({ auth: SIGNED_IN_AUTH, authModalOpen: true });
    render(<AuthModal />);

    expect(screen.getByText('Connected account')).toBeTruthy();
    expect(screen.getByText('Bragi Listener')).toBeTruthy();
    expect(screen.getByText('@skald')).toBeTruthy();
    expect(screen.getByText('Active')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: /sign out/i }));
    await waitFor(() => {
      expect(mockLogout).toHaveBeenCalledTimes(1);
    });
    expect(useAppStore.getState().authModalOpen).toBe(false);
  });

  it('cancels pending popup login and closes modal on Escape key', async () => {
    render(<AuthModal />);
    fireEvent.click(screen.getByRole('button', { name: /sign in with youtube music/i }));
    await waitFor(() => {
      expect(screen.getByText(/waiting for youtube music sign-in/i)).toBeTruthy();
    });

    fireEvent.keyDown(window, { key: 'Escape' });
    expect(mockCancelYtmLogin).toHaveBeenCalledTimes(1);
    expect(useAppStore.getState().authModalOpen).toBe(false);
  });

  it('renders Google CDN avatar via MediaCover and falls back safely for disallowed avatar URLs', () => {
    useAppStore.setState({
      authModalOpen: true,
      auth: {
        ...SIGNED_IN_AUTH,
        avatar_url: 'https://lh3.googleusercontent.com/a/profile-pic=s96-c',
      },
    });

    const { container, rerender } = render(<AuthModal />);
    const img = container.querySelector('img') as HTMLImageElement;
    expect(img).toBeTruthy();
    expect(img.src).toBe('https://lh3.googleusercontent.com/a/profile-pic=s96-c');
    expect(img.getAttribute('referrerpolicy')).toBe('no-referrer');

    act(() => {
      useAppStore.setState({
        auth: {
          ...SIGNED_IN_AUTH,
          avatar_url: 'http://insecure.googleusercontent.com/avatar.jpg',
        },
      });
    });
    rerender(<AuthModal />);

    expect(container.querySelector('img')).toBeNull();
    expect(screen.getByText('Bragi Listener')).toBeTruthy();
  });
});
