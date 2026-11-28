import { useEffect, useRef, useState } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import {
  Minus,
  Square,
  Copy,
  X,
  ShieldCheck,
  LogIn,
  User,
  PanelLeftClose,
  PanelLeftOpen,
} from 'lucide-react';
import {
  Badge,
  BragiMark,
  Button,
  Heading,
  IconButton,
  SearchField,
} from '@/components/ui';
import { useAppStore } from '@/stores/appStore';

export function TitleBar() {
  const auth = useAppStore((s) => s.auth);
  const config = useAppStore((s) => s.config);
  const activeTab = useAppStore((s) => s.activeTab);
  const searchQuery = useAppStore((s) => s.searchQuery);
  const sidebarCollapsed = useAppStore((s) => s.sidebarCollapsed);
  const toggleSidebar = useAppStore((s) => s.toggleSidebar);
  const setAuthModalOpen = useAppStore((s) => s.setAuthModalOpen);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const setLyricsOpen = useAppStore((s) => s.setLyricsOpen);
  const setSearchQuery = useAppStore((s) => s.setSearchQuery);

  const searchInputRef = useRef<HTMLInputElement>(null);
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const win = getCurrentWindow();
    void win.isMaximized().then(setMaximized).catch(() => {});
  }, []);

  // Instant Ctrl+K global search shortcut (zero animation — DESIGN.md §6)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setLyricsOpen(false);
        setActiveTab('search');
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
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
      className="h-12 shrink-0 bg-bg-deep px-3 grid grid-cols-[1fr_minmax(220px,440px)_1fr] items-center gap-3 select-none"
    >
      {/* Left: Sidebar toggle + Berkanan mark + Brand + Private badge */}
      <div data-tauri-drag-region className="flex items-center gap-2.5 min-w-0">
        <IconButton
          label={sidebarCollapsed ? 'Show sidebar (Ctrl+B)' : 'Hide sidebar (Ctrl+B)'}
          size="sm"
          onClick={toggleSidebar}
        >
          {sidebarCollapsed ? (
            <PanelLeftOpen size={16} strokeWidth={1.75} />
          ) : (
            <PanelLeftClose size={16} strokeWidth={1.75} />
          )}
        </IconButton>
        <BragiMark size={18} />
        <Heading level={3} className="select-none">
          Bragi
        </Heading>
        {dntEnabled && (
          <Badge variant="moss">
            <ShieldCheck size={12} strokeWidth={1.75} />
            Private
          </Badge>
        )}
      </div>

      {/* Center: Live SearchField (32px tall, up to 440px wide, Ctrl K) */}
      <SearchField
        ref={searchInputRef}
        id="bragi-search-input"
        compact
        shortcut="Ctrl K"
        aria-label="Search YouTube Music"
        placeholder="Search songs, albums, artists..."
        value={searchQuery}
        onFocus={() => {
          setLyricsOpen(false);
          if (activeTab !== 'search') setActiveTab('search');
        }}
        onChange={(e) => {
          setSearchQuery(e.target.value);
          setLyricsOpen(false);
          if (activeTab !== 'search') setActiveTab('search');
        }}
        onClear={() => {
          setSearchQuery('');
          searchInputRef.current?.focus();
        }}
        containerClassName="w-full"
      />

      {/* Right: Account & Windows chrome */}
      <div data-tauri-drag-region className="flex items-center justify-end gap-1.5">
        {auth.is_logged_in ? (
          <Button variant="ghost" size="sm" onClick={() => setAuthModalOpen(true)}>
            {auth.avatar_url ? (
              <img
                src={auth.avatar_url}
                alt={auth.account_name ?? 'Account'}
                className="h-5 w-5 rounded-full object-cover shrink-0"
              />
            ) : (
              <User size={14} strokeWidth={1.75} className="shrink-0" />
            )}
            <span className="max-w-[120px] truncate">
              {auth.account_name ?? 'Account'}
            </span>
          </Button>
        ) : (
          <Button variant="secondary" size="sm" onClick={() => setAuthModalOpen(true)}>
            <LogIn size={14} strokeWidth={1.75} />
            Sign in
          </Button>
        )}

        <div className="h-4 w-px bg-hairline mx-1" aria-hidden="true" />

        <IconButton label="Minimize" size="sm" onClick={handleMinimize}>
          <Minus size={15} strokeWidth={1.75} />
        </IconButton>
        <IconButton
          label={maximized ? 'Restore' : 'Maximize'}
          size="sm"
          onClick={handleToggleMax}
        >
          {maximized ? (
            <Copy size={13} strokeWidth={1.75} />
          ) : (
            <Square size={13} strokeWidth={1.75} />
          )}
        </IconButton>
        <IconButton label="Close" variant="danger" size="sm" onClick={handleClose}>
          <X size={15} strokeWidth={1.75} />
        </IconButton>
      </div>
    </header>
  );
}
