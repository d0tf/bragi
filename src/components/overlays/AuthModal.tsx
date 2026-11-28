import { useEffect, useState } from 'react';
import { openUrl } from '@tauri-apps/plugin-opener';
import { Copy, Check, ExternalLink, LogOut, ShieldCheck, X, User } from 'lucide-react';
import { Badge, Button, Heading, IconButton, Text } from '@/components/ui';
import { bragiApi } from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';
import type { DeviceLoginPrompt } from '@/types/bragi';

export function AuthModal() {
  const open = useAppStore((s) => s.authModalOpen);
  const setOpen = useAppStore((s) => s.setAuthModalOpen);
  const auth = useAppStore((s) => s.auth);

  const [prompt, setPrompt] = useState<DeviceLoginPrompt | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    if (!open || !prompt) return;
    let cancelled = false;
    let timerId: ReturnType<typeof setTimeout> | undefined;

    const scheduleNext = () => {
      timerId = setTimeout(async () => {
        if (cancelled) return;
        try {
          const result = await bragiApi.pollBrowserLogin();
          if (cancelled) return;
          if (result && result.is_logged_in) {
            setPrompt(null);
            setOpen(false);
            return;
          }
        } catch (e) {
          if (cancelled) return;
          setError(String(e));
          setPrompt(null);
          return;
        }
        if (!cancelled) {
          scheduleNext();
        }
      }, 3500);
    };

    scheduleNext();

    return () => {
      cancelled = true;
      if (timerId !== undefined) {
        clearTimeout(timerId);
      }
    };
  }, [open, prompt, setOpen]);

  if (!open) return null;

  const handleClose = () => {
    if (prompt) {
      void bragiApi.cancelBrowserLogin();
      setPrompt(null);
    }
    setError(null);
    setOpen(false);
  };

  const handleStartLogin = async () => {
    setLoading(true);
    setError(null);
    try {
      const res = await bragiApi.startBrowserLogin();
      setPrompt(res);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  };

  const handleCopy = async () => {
    if (!prompt) return;
    await navigator.clipboard.writeText(prompt.user_code);
    setCopied(true);
    setTimeout(() => setCopied(false), 1800);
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
      aria-label="Google Account Sign In"
      className="bragi-modal-backdrop fixed inset-0 z-50 bg-black/70 backdrop-blur-xs flex items-center justify-center p-4"
    >
      <div className="bragi-modal-panel bragi-floating w-full max-w-md rounded-2xl bg-bg-card p-6 space-y-5">
        <div className="flex items-start justify-between gap-4">
          <div className="space-y-1">
            <Heading level={2}>
              {auth.is_logged_in ? 'Connected Account' : 'Sign in via Default Browser'}
            </Heading>
            <Text size="xs" tone="secondary">
              {auth.is_logged_in
                ? 'Your OAuth token is stored securely in Windows Credential Manager.'
                : 'No in-app browser. Select your already signed-in Google account directly in your own browser.'}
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
                    {auth.account_name ?? 'Google Account'}
                  </Text>
                  <Text size="xs" tone="muted" truncate>
                    {auth.account_handle ?? 'Synced with YouTube Music Library'}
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
        ) : prompt ? (
          <div className="space-y-4">
            <div className="rounded-xl bg-bg-deep border border-accent/35 p-5 text-center space-y-2.5">
              <Text size="xs" tone="muted">
                Confirm this code in your default browser
              </Text>
              <div className="flex items-center justify-center gap-2">
                <span className="font-mono text-[26px] font-semibold tracking-[0.18em] text-accent">
                  {prompt.user_code}
                </span>
                <IconButton label="Copy code" size="sm" onClick={handleCopy}>
                  {copied ? (
                    <Check size={14} strokeWidth={1.75} className="text-moss" />
                  ) : (
                    <Copy size={14} strokeWidth={1.75} />
                  )}
                </IconButton>
              </div>
              <Text size="xs" tone="secondary">
                Waiting for approval in browser...
              </Text>
            </div>

            <div className="flex items-center justify-between gap-2">
              <Button
                variant="secondary"
                size="sm"
                onClick={() => void openUrl(prompt.verification_url)}
              >
                <ExternalLink size={13} strokeWidth={1.75} />
                Re-open Browser
              </Button>
              <Button variant="ghost" size="sm" onClick={handleClose}>
                Cancel
              </Button>
            </div>
          </div>
        ) : (
          <div className="space-y-4">
            <div className="rounded-xl bg-bg-raised/80 border border-border-hairline p-4 space-y-1.5">
              <div className="flex items-center gap-2">
                <ShieldCheck size={14} strokeWidth={1.75} className="text-moss shrink-0" />
                <Text as="span" size="xs" weight="medium" tone="primary">
                  Zero password entry inside Bragi
                </Text>
              </div>
              <Text size="xs" tone="secondary">
                Bragi opens google.com/device in your default browser (Chrome, Edge, or Firefox).
                Pick your existing account, click Allow, and Bragi receives the OAuth token automatically.
              </Text>
            </div>

            {error && (
              <div className="rounded-lg bg-ember-subtle border border-ember/30 p-3">
                <Text size="xs" tone="ember">
                  {error}
                </Text>
              </div>
            )}

            <div className="flex justify-end gap-2">
              <Button variant="ghost" onClick={handleClose}>
                Continue as Guest
              </Button>
              <Button variant="primary" loading={loading} onClick={handleStartLogin}>
                <ExternalLink size={14} strokeWidth={1.75} />
                Open Default Browser
              </Button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
