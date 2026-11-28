import { useEffect, useState } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import {
  Minus,
  Square,
  Copy,
  X,
  ShieldCheck,
  LogIn,
  User,
  Search,
  PanelLeftClose,
  PanelLeftOpen,
} from 'lucide-react';
import { Badge, Button, IconButton, Text } from '@/components/ui';
import { useAppStore } from '@/stores/appStore';

export function TitleBar() {
  const auth = useAppStore((s) => s.auth);
  const config = useAppStore((s) => s.config);
  const sidebarCollapsed = useAppStore((s) => s.sidebarCollapsed);
  const toggleSidebar = useAppStore((s) => s.toggleSidebar);
  const setAuthModalOpen = useAppStore((s) => s.setAuthModalOpen);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const setLyricsOpen = useAppStore((s) => s.setLyricsOpen);
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const win = getCurrentWindow();
    void win.isMaximized().then(setMaximized).catch(() => {});
  }, []);

  // Instant Ctrl+K global search shortcut (zero animation per Emil Kowalski's 100+/day rule)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setLyricsOpen(false);
        setActiveTab('search');
        requestAnimationFrame(() => {
          const input = document.getElementById('bragi-search-input');
          if (input instanceof HTMLInputElement) {
            input.focus();
            input.select();
          }
        });
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [setActiveTab, setLyricsOpen]);

  const handleMinimize = () => void getCurrentWindow().minimize();
  const handleToggleMax = async () => {
    const win = getCurrentWindow();
    await win.toggleMaximize();
    setMaximized(await win.isMaximized());
  };
  const handleClose = () => void getCurrentWindow().close();

  const dntEnabled = config?.do_not_track.enabled ?? true;

  return (
    <header
      data-tauri-drag-region
      className="h-11 shrink-0 bg-bg-deep border-b border-border-hairline px-3 grid grid-cols-[1fr_auto_1fr] items-center select-none"
    >
      {/* Left: Sidebar Toggle + Brand mark */}
      <div data-tauri-drag-region className="flex items-center gap-2">
        <IconButton
          label={sidebarCollapsed ? 'Show Navigation (Ctrl+B)' : 'Hide Navigation (Ctrl+B)'}
          size="sm"
          active={!sidebarCollapsed}
          onClick={toggleSidebar}
        >
          {sidebarCollapsed ? (
            <PanelLeftOpen size={15} strokeWidth={1.75} />
          ) : (
            <PanelLeftClose size={15} strokeWidth={1.75} />
          )}
        </IconButton>
        <span
          aria-hidden="true"
          className="h-5 w-5 rounded-md bg-bg-card border border-accent/40 flex items-center justify-center font-mono text-[11px] font-semibold text-accent shrink-0"
        >
          ᚫ
        </span>
        <Text as="span" size="sm" weight="semibold" tone="primary">
          Bragi
        </Text>
        {dntEnabled && (
          <Badge variant="moss">
            <ShieldCheck size={11} strokeWidth={1.75} />
            Private
          </Badge>
        )}
      </div>

      {/* Center: Quiet Search (Ctrl+K) trigger */}
      <button
        type="button"
        onClick={() => {
          setLyricsOpen(false);
          setActiveTab('search');
          requestAnimationFrame(() => {
            document.getElementById('bragi-search-input')?.focus();
          });
        }}
        className="bragi-pressable h-7 w-64 rounded-lg bg-bg-card border border-border-hairline hover:border-border-strong hover:bg-bg-raised px-2.5 flex items-center justify-between gap-2 cursor-pointer"
      >
        <span className="flex items-center gap-2 min-w-0">
          <Search size={13} strokeWidth={1.75} className="text-ink-muted shrink-0" />
          <Text as="span" size="xs" tone="muted" truncate>
            Search songs, albums, artists...
          </Text>
        </span>
        <kbd className="font-mono text-[10px] text-ink-muted bg-bg-deep border border-border-hairline rounded-sm px-1.5 py-0.5 shrink-0">
          Ctrl K
        </kbd>
      </button>

      {/* Right: Account & Windows chrome */}
      <div className="flex items-center justify-end gap-1.5">
        {auth.is_logged_in ? (
          <Button
            variant="ghost"
            size="sm"
            onClick={() => setAuthModalOpen(true)}
          >
            {auth.avatar_url ? (
              <img
                src={auth.avatar_url}
                alt={auth.account_name ?? 'Account'}
                className="h-4 w-4 rounded-full object-cover shrink-0"
              />
            ) : (
              <User size={13} strokeWidth={1.75} className="shrink-0" />
            )}
            <span className="max-w-[130px] truncate">
              {auth.account_name ?? 'Google Account'}
            </span>
          </Button>
        ) : (
          <Button
            variant="secondary"
            size="sm"
            onClick={() => setAuthModalOpen(true)}
          >
            <LogIn size={13} strokeWidth={1.75} />
            Sign in
          </Button>
        )}

        <div className="h-4 w-px bg-border-hairline mx-1" aria-hidden="true" />

        <IconButton label="Minimize" size="sm" onClick={handleMinimize}>
          <Minus size={14} strokeWidth={1.75} />
        </IconButton>
        <IconButton
          label={maximized ? 'Restore' : 'Maximize'}
          size="sm"
          onClick={handleToggleMax}
        >
          {maximized ? (
            <Copy size={12} strokeWidth={1.75} />
          ) : (
            <Square size={12} strokeWidth={1.75} />
          )}
        </IconButton>
        <IconButton
          label="Close"
          variant="danger"
          size="sm"
          onClick={handleClose}
        >
          <X size={14} strokeWidth={1.75} />
        </IconButton>
      </div>
    </header>
  );
}
