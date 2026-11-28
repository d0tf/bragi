import { useEffect, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { openUrl } from '@tauri-apps/plugin-opener';
import {
  ChevronDown,
  ChevronUp,
  ClipboardPaste,
  ExternalLink,
  FileUp,
  KeyRound,
  LogIn,
  LogOut,
  ShieldCheck,
  Terminal,
  User,
  X,
} from 'lucide-react';
import { Badge, Button, Heading, IconButton, Text } from '@/components/ui';
import { bragiApi } from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';

type CookieGuideTab = 'file' | 'devtools';

const YTM_WEB_URL = 'https://music.youtube.com';
const CHROME_COOKIES_EXT_URL =
  'https://chromewebstore.google.com/detail/get-cookiestxt-locally/cclelndahbckbenkjhflpdbgdldlbecc';
const FIREFOX_COOKIES_EXT_URL =
  'https://addons.mozilla.org/firefox/addon/get-cookies-txt-locally/';

export function AuthModal() {
  const open = useAppStore((s) => s.authModalOpen);
  const setOpen = useAppStore((s) => s.setAuthModalOpen);
  const auth = useAppStore((s) => s.auth);

  const [waitingPopup, setWaitingPopup] = useState(false);
  const [showCookieFallback, setShowCookieFallback] = useState(false);
  const [cookieTab, setCookieTab] = useState<CookieGuideTab>('file');
  const [cookieInput, setCookieInput] = useState('');
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  // Close modal automatically once sign-in succeeds
  useEffect(() => {
    if (open && auth.is_logged_in && waitingPopup) {
      setWaitingPopup(false);
      setError(null);
      setOpen(false);
    }
  }, [open, auth.is_logged_in, waitingPopup, setOpen]);

  // Detect if user manually closes the popup or an unexpected storage error occurs
  useEffect(() => {
    if (!open || !waitingPopup) return;
    let active = true;
    const unlistenClosed = listen<void>('auth:webview-closed', () => {
      if (active) {
        setWaitingPopup(false);
      }
    });
    const unlistenErr = listen<string>('auth:webview-error', (ev) => {
      if (active) {
        setWaitingPopup(false);
        setError(ev.payload);
      }
    });
    return () => {
      active = false;
      void unlistenClosed.then((unlisten) => unlisten());
      void unlistenErr.then((unlisten) => unlisten());
    };
  }, [open, waitingPopup]);

  // Close modal on Escape key
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        if (waitingPopup) {
          void bragiApi.cancelYtmLogin();
          setWaitingPopup(false);
        }
        setError(null);
        setOpen(false);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, waitingPopup, setOpen]);

  if (!open) return null;

  const handleClose = () => {
    if (waitingPopup) {
      void bragiApi.cancelYtmLogin();
      setWaitingPopup(false);
    }
    setError(null);
    setOpen(false);
  };

  const handleStartPopupLogin = async () => {
    setLoading(true);
    setError(null);
    try {
      await bragiApi.startYtmWebviewLogin();
      setWaitingPopup(true);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  };

  const submitCookiePayload = async (raw: string) => {
    if (!raw.trim()) {
      setError('Clipboard or input is empty. Copy a request or import a cookies.txt file first.');
      return;
    }
    setLoading(true);
    setError(null);
    try {
      await bragiApi.loginWithCookie(raw);
      setCookieInput('');
      setShowCookieFallback(false);
      setWaitingPopup(false);
      setOpen(false);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  };

  const handlePasteAndConnect = async () => {
    setError(null);
    try {
      const clipText = await navigator.clipboard.readText();
      if (!clipText.trim()) {
        setError('Your clipboard is empty. Copy as cURL from music.youtube.com first.');
        return;
      }
      setCookieInput(clipText);
      await submitCookiePayload(clipText);
    } catch {
      setError('Could not read clipboard automatically — paste manually into the box below.');
    }
  };

  const handleFileChange = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file) return;
    try {
      const text = await file.text();
      await submitCookiePayload(text);
    } catch {
      setError('Failed to read the selected cookies.txt file.');
    }
  };

  const handleLogout = async () => {
    setLoading(true);
    try {
      await bragiApi.logout();
      setOpen(false);
    } finally {
      setLoading(false);
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="YouTube Music Account"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) {
          handleClose();
        }
      }}
      className="bragi-modal-backdrop fixed inset-0 z-50 bg-black/70 backdrop-blur-xs flex items-center justify-center p-4"
    >
      <div className="bragi-modal-panel bragi-floating w-full max-w-lg max-h-[88vh] overflow-y-auto rounded-2xl bg-bg-card p-6 space-y-5">
        <div className="flex items-start justify-between gap-4">
          <div className="space-y-1">
            <Heading level={2}>
              {auth.is_logged_in ? 'Connected Account' : 'Sign in to YouTube Music'}
            </Heading>
            <Text size="xs" tone="secondary">
              {auth.is_logged_in
                ? 'Your YouTube Music session is stored securely in Windows Credential Manager.'
                : 'Sync your real Liked Songs, playlists, history, and personalized Home directly via music.youtube.com API.'}
            </Text>
          </div>
          <IconButton label="Close" size="sm" onClick={handleClose}>
            <X size={15} strokeWidth={1.75} />
          </IconButton>
        </div>

        {auth.is_logged_in ? (
          <div className="space-y-4">
            <div className="rounded-xl bg-bg-raised border border-border-hairline p-4 flex items-center justify-between gap-3">
              <div className="flex items-center gap-3 min-w-0">
                {auth.avatar_url ? (
                  <img
                    src={auth.avatar_url}
                    alt={auth.account_name ?? 'Account'}
                    className="h-10 w-10 rounded-full object-cover shrink-0 border border-border-strong"
                  />
                ) : (
                  <div className="h-10 w-10 rounded-full bg-bg-card border border-border-hairline flex items-center justify-center text-ink-secondary shrink-0">
                    <User size={18} strokeWidth={1.75} />
                  </div>
                )}
                <div className="min-w-0">
                  <Text size="sm" weight="medium" tone="primary" truncate>
                    {auth.account_name ?? 'YouTube Music Account'}
                  </Text>
                  <Text size="xs" tone="muted" truncate>
                    {auth.account_handle ?? 'Synced directly with YouTube Music'}
                  </Text>
                </div>
              </div>
              <Badge variant="moss">
                <ShieldCheck size={11} strokeWidth={1.75} />
                Active
              </Badge>
            </div>
            <div className="flex justify-end gap-2">
              <Button variant="secondary" onClick={handleClose}>
                Done
              </Button>
              <Button variant="danger" loading={loading} onClick={handleLogout}>
                <LogOut size={14} strokeWidth={1.75} />
                Sign out
              </Button>
            </div>
          </div>
        ) : (
          <div className="space-y-4">
            {waitingPopup ? (
              <div className="rounded-xl bg-bg-deep border border-accent/35 p-5 text-center space-y-2.5">
                <div className="flex justify-center">
                  <span className="h-5 w-5 rounded-full border-2 border-accent border-t-transparent animate-spin" />
                </div>
                <Text size="sm" weight="medium" tone="primary">
                  Waiting for YouTube Music sign-in...
                </Text>
                <Text size="xs" tone="secondary">
                  Finish signing in inside the popup window. Bragi will capture your session into
                  Windows Credential Manager and close the popup automatically.
                </Text>
              </div>
            ) : (
              <div className="rounded-xl bg-bg-raised/80 border border-border-hairline p-4 space-y-1.5">
                <div className="flex items-center gap-2">
                  <ShieldCheck size={14} strokeWidth={1.75} className="text-moss shrink-0" />
                  <Text as="span" size="xs" weight="medium" tone="primary">
                    One-time sign-in — Zero Background Browser
                  </Text>
                </div>
                <Text size="xs" tone="secondary">
                  Opens an isolated sign-in window that closes immediately once your session is
                  saved in Windows Credential Manager. Bragi stays 100% native UI + Pure-Rust audio.
                </Text>
              </div>
            )}

            {error && (
              <div className="rounded-lg bg-ember-subtle border border-ember/30 p-3">
                <Text size="xs" tone="ember">
                  {error}
                </Text>
              </div>
            )}

            <div className="flex items-center justify-end gap-2">
              <Button variant="ghost" onClick={handleClose}>
                {waitingPopup ? 'Cancel' : 'Continue as Guest'}
              </Button>
              {!waitingPopup && (
                <Button variant="primary" loading={loading} onClick={handleStartPopupLogin}>
                  <LogIn size={14} strokeWidth={1.75} />
                  Sign in with YouTube Music
                </Button>
              )}
            </div>

            {/* Beginner-Friendly Guided Cookie Fallback */}
            <div className="border-t border-border-hairline pt-3.5 space-y-3">
              <button
                type="button"
                onClick={() => setShowCookieFallback((v) => !v)}
                className="w-full flex items-center justify-between text-left text-ink-secondary hover:text-ink-primary cursor-pointer"
              >
                <span className="flex items-center gap-2">
                  <KeyRound size={13} strokeWidth={1.75} className="text-ink-muted" />
                  <Text as="span" size="xs" weight="medium" tone="secondary">
                    Alternative: Sign in using Browser Cookie (Step-by-Step Guide)
                  </Text>
                </span>
                {showCookieFallback ? (
                  <ChevronUp size={14} strokeWidth={1.75} />
                ) : (
                  <ChevronDown size={14} strokeWidth={1.75} />
                )}
              </button>

              {showCookieFallback && (
                <div className="rounded-xl bg-bg-deep border border-border-hairline p-4 space-y-3.5">
                  {/* Method switcher + quick open link */}
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="inline-flex rounded-lg bg-bg-card border border-border-hairline p-0.5">
                      <button
                        type="button"
                        onClick={() => setCookieTab('file')}
                        className={`px-2.5 py-1 rounded-md text-[11px] font-medium flex items-center gap-1.5 cursor-pointer ${
                          cookieTab === 'file'
                            ? 'bg-accent text-accent-ink'
                            : 'text-ink-secondary hover:text-ink-primary'
                        }`}
                      >
                        <FileUp size={12} strokeWidth={1.75} />
                        Import cookies.txt
                      </button>
                      <button
                        type="button"
                        onClick={() => setCookieTab('devtools')}
                        className={`px-2.5 py-1 rounded-md text-[11px] font-medium flex items-center gap-1.5 cursor-pointer ${
                          cookieTab === 'devtools'
                            ? 'bg-accent text-accent-ink'
                            : 'text-ink-secondary hover:text-ink-primary'
                        }`}
                      >
                        <Terminal size={12} strokeWidth={1.75} />
                        No Extension (DevTools)
                      </button>
                    </div>

                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => void openUrl(YTM_WEB_URL)}
                    >
                      <ExternalLink size={12} strokeWidth={1.75} />
                      Open YouTube Music
                    </Button>
                  </div>

                  {cookieTab === 'file' ? (
                    <div className="space-y-3">
                      <ol className="space-y-2 text-[12px] text-ink-secondary leading-relaxed">
                        <li className="flex gap-2">
                          <span className="font-mono text-[11px] text-accent shrink-0">1.</span>
                          <span>
                            Open{' '}
                            <span className="font-mono text-ink-primary">music.youtube.com</span> in
                            Chrome, Edge, or Firefox (Incognito recommended so the session lasts
                            longer) and sign in.
                          </span>
                        </li>
                        <li className="flex gap-2">
                          <span className="font-mono text-[11px] text-accent shrink-0">2.</span>
                          <span className="space-y-1.5">
                            <span className="block">
                              Export a <span className="font-mono text-ink-primary">cookies.txt</span>{' '}
                              file using the open-source{' '}
                              <span className="text-ink-primary font-medium">
                                Get cookies.txt LOCALLY
                              </span>{' '}
                              extension:
                            </span>
                            <span className="flex flex-wrap gap-2">
                              <button
                                type="button"
                                onClick={() => void openUrl(CHROME_COOKIES_EXT_URL)}
                                className="inline-flex items-center gap-1 text-[11px] text-accent hover:underline cursor-pointer"
                              >
                                Chrome / Edge Web Store
                                <ExternalLink size={10} strokeWidth={1.75} />
                              </button>
                              <span className="text-ink-muted">·</span>
                              <button
                                type="button"
                                onClick={() => void openUrl(FIREFOX_COOKIES_EXT_URL)}
                                className="inline-flex items-center gap-1 text-[11px] text-accent hover:underline cursor-pointer"
                              >
                                Firefox Add-ons
                                <ExternalLink size={10} strokeWidth={1.75} />
                              </button>
                            </span>
                          </span>
                        </li>
                        <li className="flex gap-2">
                          <span className="font-mono text-[11px] text-accent shrink-0">3.</span>
                          <span>
                            Click the button below to import the downloaded{' '}
                            <span className="font-mono text-ink-primary">.txt</span> file — Bragi
                            connects immediately.
                          </span>
                        </li>
                      </ol>

                      <input
                        ref={fileInputRef}
                        type="file"
                        accept=".txt,text/plain"
                        className="hidden"
                        onChange={handleFileChange}
                      />

                      <div className="flex items-center justify-end gap-2 pt-1">
                        <Button
                          variant="secondary"
                          size="sm"
                          loading={loading}
                          onClick={() => fileInputRef.current?.click()}
                        >
                          <FileUp size={13} strokeWidth={1.75} />
                          Import cookies.txt File
                        </Button>
                      </div>
                    </div>
                  ) : (
                    <div className="space-y-3">
                      <ol className="space-y-2 text-[12px] text-ink-secondary leading-relaxed">
                        <li className="flex gap-2">
                          <span className="font-mono text-[11px] text-accent shrink-0">1.</span>
                          <span>
                            Open{' '}
                            <span className="font-mono text-ink-primary">music.youtube.com</span>{' '}
                            while signed in, then press{' '}
                            <kbd className="font-mono text-[10px] px-1.5 py-0.5 rounded-sm bg-bg-card border border-border-hairline text-ink-primary">
                              F12
                            </kbd>{' '}
                            and open the <span className="text-ink-primary font-medium">Network</span>{' '}
                            tab.
                          </span>
                        </li>
                        <li className="flex gap-2">
                          <span className="font-mono text-[11px] text-accent shrink-0">2.</span>
                          <span>
                            Type <span className="font-mono text-ink-primary">browse</span> in the
                            filter box and press{' '}
                            <kbd className="font-mono text-[10px] px-1.5 py-0.5 rounded-sm bg-bg-card border border-border-hairline text-ink-primary">
                              F5
                            </kbd>{' '}
                            to reload.
                          </span>
                        </li>
                        <li className="flex gap-2">
                          <span className="font-mono text-[11px] text-accent shrink-0">3.</span>
                          <span>
                            Right-click any <span className="font-mono text-ink-primary">browse</span>{' '}
                            request → <span className="text-ink-primary font-medium">Copy</span> →{' '}
                            <span className="text-ink-primary font-medium">Copy as cURL</span> (cmd,
                            bash, PowerShell, or fetch all work).
                          </span>
                        </li>
                        <li className="flex gap-2">
                          <span className="font-mono text-[11px] text-accent shrink-0">4.</span>
                          <span>Click the 1-click button below to paste and connect:</span>
                        </li>
                      </ol>

                      <div className="flex flex-wrap items-center justify-end gap-2">
                        <Button
                          variant="primary"
                          size="sm"
                          loading={loading}
                          onClick={handlePasteAndConnect}
                        >
                          <ClipboardPaste size={13} strokeWidth={1.75} />
                          Paste from Clipboard &amp; Connect
                        </Button>
                      </div>

                      <div className="space-y-2 pt-1 border-t border-border-hairline">
                        <Text size="xs" tone="muted">
                          Or paste manually below (Cookie header, cURL, PowerShell, fetch, or
                          cookies.txt):
                        </Text>
                        <textarea
                          value={cookieInput}
                          onChange={(e) => setCookieInput(e.target.value)}
                          rows={2}
                          placeholder="Paste copied cURL / Cookie / cookies.txt here..."
                          className="w-full rounded-lg bg-bg-card border border-border-hairline focus:border-accent/60 focus:outline-none p-2.5 font-mono text-[11px] text-ink-primary placeholder:text-ink-muted resize-none"
                        />
                        <div className="flex justify-end">
                          <Button
                            variant="secondary"
                            size="sm"
                            loading={loading}
                            disabled={!cookieInput.trim()}
                            onClick={() => void submitCookiePayload(cookieInput)}
                          >
                            Connect Manually
                          </Button>
                        </div>
                      </div>
                    </div>
                  )}
                </div>
              )}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
