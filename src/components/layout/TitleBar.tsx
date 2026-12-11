import { useEffect, useMemo, useRef, useState } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import {
  Minus,
  Square,
  Copy,
  X,
  LogIn,
  User,
  PanelLeftClose,
  PanelLeftOpen,
  Clock,
} from 'lucide-react';
import {
  BragiMark,
  Button,
  IconButton,
  Label,
  SearchField,
  Text,
  Wordmark,
} from '@/components/ui';
import { useAppStore } from '@/stores/appStore';

export function TitleBar() {
  const auth = useAppStore((s) => s.auth);
  const activeTab = useAppStore((s) => s.activeTab);
  const activeCollection = useAppStore((s) => s.activeCollection);
  const collectionLoading = useAppStore((s) => s.collectionLoading);
  const lyricsOpen = useAppStore((s) => s.lyricsOpen);
  const searchQuery = useAppStore((s) => s.searchQuery);
  const recentSearches = useAppStore((s) => s.recentSearches);
  const sidebarCollapsed = useAppStore((s) => s.sidebarCollapsed);
  const toggleSidebar = useAppStore((s) => s.toggleSidebar);
  const setAuthModalOpen = useAppStore((s) => s.setAuthModalOpen);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const navigateBack = useAppStore((s) => s.navigateBack);
  const setLyricsOpen = useAppStore((s) => s.setLyricsOpen);
  const setSearchQuery = useAppStore((s) => s.setSearchQuery);
  const addRecentSearch = useAppStore((s) => s.addRecentSearch);
  const removeRecentSearch = useAppStore((s) => s.removeRecentSearch);
  const clearRecentSearches = useAppStore((s) => s.clearRecentSearches);

  const searchInputRef = useRef<HTMLInputElement>(null);
  const searchWrapRef = useRef<HTMLDivElement>(null);
  const [maximized, setMaximized] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [highlightedIdx, setHighlightedIdx] = useState(-1);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    const win = getCurrentWindow();
    const syncMaximized = () => {
      void win
        .isMaximized()
        .then((val) => {
          if (!disposed) setMaximized(val);
        })
        .catch(() => {});
    };
    syncMaximized();
    void win
      .onResized(() => {
        syncMaximized();
      })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  // Instant Ctrl+K global search shortcut (zero animation — DESIGN.md §6)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setHistoryOpen(true);
        if (useAppStore.getState().searchQuery.trim()) {
          setLyricsOpen(false);
          setActiveTab('search');
        }
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [setActiveTab, setLyricsOpen]);

  // Close recent searches popover when clicking outside
  useEffect(() => {
    if (!historyOpen) return;
    const onMouseDown = (e: MouseEvent) => {
      if (searchWrapRef.current && !searchWrapRef.current.contains(e.target as Node)) {
        setHistoryOpen(false);
        setHighlightedIdx(-1);
      }
    };
    window.addEventListener('mousedown', onMouseDown);
    return () => window.removeEventListener('mousedown', onMouseDown);
  }, [historyOpen]);

  const filteredHistory = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return recentSearches;
    return recentSearches.filter(
      (item) => item.toLowerCase().includes(q) && item.toLowerCase() !== q,
    );
  }, [recentSearches, searchQuery]);

  const showHistoryPopover = historyOpen && filteredHistory.length > 0;

  const selectHistoryItem = (item: string) => {
    setSearchQuery(item);
    addRecentSearch(item);
    setLyricsOpen(false);
    setActiveTab('search');
    setHistoryOpen(false);
    setHighlightedIdx(-1);
  };

  const handleSearchKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Escape') {
      setHistoryOpen(false);
      setHighlightedIdx(-1);
      return;
    }
    if (showHistoryPopover && e.key === 'ArrowDown') {
      e.preventDefault();
      setHighlightedIdx((prev) => (prev + 1) % filteredHistory.length);
      return;
    }
    if (showHistoryPopover && e.key === 'ArrowUp') {
      e.preventDefault();
      setHighlightedIdx((prev) => (prev <= 0 ? filteredHistory.length - 1 : prev - 1));
      return;
    }
    if (e.key === 'Enter') {
      if (showHistoryPopover && highlightedIdx >= 0 && filteredHistory[highlightedIdx]) {
        e.preventDefault();
        selectHistoryItem(filteredHistory[highlightedIdx]);
      } else if (searchQuery.trim()) {
        addRecentSearch(searchQuery.trim());
        setLyricsOpen(false);
        if (activeTab !== 'search' || activeCollection !== null || collectionLoading) {
          setActiveTab('search');
        }
        setHistoryOpen(false);
        setHighlightedIdx(-1);
      }
    }
  };

  const handleMinimize = () => void getCurrentWindow().minimize();
  const handleToggleMax = async () => {
    const win = getCurrentWindow();
    await win.toggleMaximize();
    setMaximized(await win.isMaximized());
  };
  const handleClose = () => void getCurrentWindow().close();

  return (
    <header
      data-tauri-drag-region
      className="h-12 shrink-0 bg-bg-deep px-3 grid grid-cols-[1fr_minmax(220px,440px)_1fr] items-center gap-3 select-none relative z-40"
    >
      {/* Left: Sidebar toggle (hidden during Lyrics stage) + Berkanan mark + Wordmark */}
      <div data-tauri-drag-region className="flex items-center gap-2.5 min-w-0">
        {!lyricsOpen && (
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
        )}
        <button
          type="button"
          aria-label="Go to Home"
          title="Go to Home"
          onClick={() => {
            setLyricsOpen(false);
            setActiveTab('home');
          }}
          className="bragi-pressable inline-flex items-center gap-2 h-8 px-1.5 rounded-md cursor-pointer hover:bg-bg-raised focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
        >
          <BragiMark size={18} />
          <Wordmark>Bragi</Wordmark>
        </button>
      </div>

      {/* Center: Live SearchField + Custom Recent Searches Popover */}
      <div ref={searchWrapRef} className="relative w-full">
        <SearchField
          ref={searchInputRef}
          id="bragi-search-input"
          name="bragi-live-search"
          compact
          shortcut="Ctrl K"
          aria-label="Search YouTube Music"
          aria-expanded={showHistoryPopover}
          aria-autocomplete="list"
          placeholder="Search songs, albums, artists..."
          value={searchQuery}
          onFocus={() => {
            setHistoryOpen(true);
            setHighlightedIdx(-1);
            if (searchQuery.trim()) {
              setLyricsOpen(false);
              if (activeTab !== 'search' || activeCollection !== null || collectionLoading) {
                setActiveTab('search');
              }
            }
          }}
          onChange={(e) => {
            const val = e.target.value;
            setSearchQuery(val);
            setHistoryOpen(true);
            setHighlightedIdx(-1);
            if (val.trim()) {
              setLyricsOpen(false);
              if (activeTab !== 'search' || activeCollection !== null || collectionLoading) {
                setActiveTab('search');
              }
            } else if (activeTab === 'search' && !activeCollection && !collectionLoading) {
              navigateBack();
              if (useAppStore.getState().activeTab === 'search') {
                setActiveTab('home');
              }
            }
          }}
          onKeyDown={handleSearchKeyDown}
          onClear={() => {
            setSearchQuery('');
            setHistoryOpen(true);
            setHighlightedIdx(-1);
            if (activeTab === 'search' && !activeCollection && !collectionLoading) {
              navigateBack();
              if (useAppStore.getState().activeTab === 'search') {
                setActiveTab('home');
              }
            }
            searchInputRef.current?.focus();
          }}
          containerClassName="w-full"
        />

        {showHistoryPopover && (
          <div
            role="listbox"
            aria-label="Recent searches"
            className="bragi-menu-enter bragi-floating absolute inset-x-0 top-10 rounded-lg bg-bg-card p-1 z-50 space-y-0.5"
          >
            <div className="flex items-center justify-between px-2.5 py-1">
              <Label>Recent searches</Label>
              <button
                type="button"
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => {
                  clearRecentSearches();
                  setHistoryOpen(false);
                }}
                className="text-[11px] leading-[14px] font-medium text-ink-muted hover:text-ink-primary cursor-pointer"
              >
                Clear
              </button>
            </div>
            {filteredHistory.map((item, idx) => {
              const highlighted = idx === highlightedIdx;
              return (
                <div
                  key={item}
                  role="option"
                  aria-selected={highlighted}
                  className={`group flex items-center gap-2 rounded-md pr-1 ${
                    highlighted ? 'bg-bg-raised' : 'hover:bg-bg-raised'
                  }`}
                >
                  <button
                    type="button"
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => selectHistoryItem(item)}
                    className="flex-1 min-w-0 h-8 px-2.5 flex items-center gap-2.5 text-left cursor-pointer"
                  >
                    <Clock size={13} strokeWidth={1.75} className="text-ink-muted shrink-0" />
                    <Text as="span" size="sm" tone="primary" truncate>
                      {item}
                    </Text>
                  </button>
                  <button
                    type="button"
                    aria-label={`Remove ${item} from recent searches`}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => removeRecentSearch(item)}
                    className="h-6 w-6 rounded-sm flex items-center justify-center text-ink-muted hover:text-ink-primary hover:bg-bg-hover opacity-0 group-hover:opacity-100 focus-visible:opacity-100 cursor-pointer shrink-0 transition-opacity duration-100"
                  >
                    <X size={12} strokeWidth={1.75} />
                  </button>
                </div>
              );
            })}
          </div>
        )}
      </div>

      {/* Right: Account & Windows chrome */}
      <div data-tauri-drag-region className="flex items-center justify-end gap-1.5">
        {auth.is_logged_in ? (
          <Button variant="ghost" size="sm" onClick={() => setAuthModalOpen(true)}>
            {auth.avatar_url ? (
              <img
                src={auth.avatar_url}
                alt={auth.account_name ?? 'Account'}
                referrerPolicy="no-referrer"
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
