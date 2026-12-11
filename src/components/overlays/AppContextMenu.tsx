import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Clipboard,
  Copy,
  Disc3,
  ListChecks,
  ListMusic,
  ListPlus,
  ListStart,
  MicVocal,
  Pause,
  Play,
  RefreshCw,
  Scissors,
  Share2,
  SkipBack,
  SkipForward,
  Trash2,
  X,
} from 'lucide-react';
import { gsap, prefersReducedMotion } from '@/lib/motion';
import { buildCleanCollectionShareUrl, buildCleanTrackShareUrl } from '@/lib/share';
import { formatShortcutLabel, resolvePlaybackShortcuts } from '@/lib/shortcuts';
import { Mono } from '@/components/ui';
import { useAppStore, type ContextMenuTarget } from '@/stores/appStore';

interface MenuState {
  x: number;
  y: number;
  editableEl: HTMLInputElement | HTMLTextAreaElement | null;
  hasSelection: boolean;
  selectedText: string;
  contextTarget: ContextMenuTarget | null;
}

interface MenuItem {
  id: string;
  label: string;
  shortcut?: string;
  icon: React.ReactNode;
  disabled?: boolean;
  onSelect: () => void;
}

function isEditableInput(el: EventTarget | null): HTMLInputElement | HTMLTextAreaElement | null {
  if (el instanceof HTMLTextAreaElement) return el;
  if (el instanceof HTMLInputElement) {
    const type = el.type.toLowerCase();
    if (
      type === 'text' ||
      type === 'search' ||
      type === 'url' ||
      type === 'email' ||
      type === 'password' ||
      type === 'tel' ||
      type === 'number'
    ) {
      return el;
    }
  }
  return null;
}

/**
 * Custom Bragi desktop context menu (DESIGN.md v2).
 * Suppresses WebView2's default browser menu (Inspect, Save as, Print, More tools)
 * and provides native-feeling Navigation, Refresh, Playback, and Text Edit actions.
 */
export function AppContextMenu() {
  const [menu, setMenu] = useState<MenuState | null>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onContextMenu = (e: MouseEvent) => {
      e.preventDefault();
      const target = e.target;
      const editableEl = isEditableInput(target);
      const contextTarget = useAppStore.getState().contextMenuTarget;
      if (contextTarget) {
        useAppStore.getState().setContextMenuTarget(null);
      }

      let selectedText = '';
      if (editableEl) {
        const start = editableEl.selectionStart ?? 0;
        const end = editableEl.selectionEnd ?? 0;
        if (end > start) {
          selectedText = editableEl.value.slice(start, end);
        }
      } else {
        selectedText = window.getSelection()?.toString() ?? '';
      }

      setMenu({
        x: e.clientX,
        y: e.clientY,
        editableEl,
        hasSelection: selectedText.length > 0,
        selectedText,
        contextTarget,
      });
    };

    const closeMenu = () => {
      useAppStore.getState().setContextMenuTarget(null);
      setMenu(null);
    };

    const onPointerDown = (e: PointerEvent) => {
      if (menuRef.current && menuRef.current.contains(e.target as Node)) return;
      closeMenu();
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') closeMenu();
    };

    const onScroll = (e: Event) => {
      const target = e.target;
      if (target instanceof Element && target.closest('[data-lyrics-scroll="true"]')) {
        return;
      }
      closeMenu();
    };

    window.addEventListener('contextmenu', onContextMenu);
    window.addEventListener('pointerdown', onPointerDown, true);
    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('resize', closeMenu);
    window.addEventListener('blur', closeMenu);
    window.addEventListener('scroll', onScroll, true);

    return () => {
      window.removeEventListener('contextmenu', onContextMenu);
      window.removeEventListener('pointerdown', onPointerDown, true);
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('resize', closeMenu);
      window.removeEventListener('blur', closeMenu);
      window.removeEventListener('scroll', onScroll, true);
    };
  }, []);

  if (!menu) return null;

  return (
    <AppContextMenuPanel
      menu={menu}
      menuRef={menuRef}
      onClose={() => {
        useAppStore.getState().setContextMenuTarget(null);
        setMenu(null);
      }}
    />
  );
}

function AppContextMenuPanel({
  menu,
  menuRef,
  onClose,
}: {
  menu: MenuState;
  menuRef: RefObject<HTMLDivElement | null>;
  onClose: () => void;
}) {
  const navIndex = useAppStore((s) => s.navIndex);
  const navHistoryLen = useAppStore((s) => s.navHistory.length);
  const lyricsOpen = useAppStore((s) => s.lyricsOpen);
  const stageMode = useAppStore((s) => s.stageMode);
  const queueOpen = useAppStore((s) => s.queueOpen);
  const currentTrack = useAppStore((s) => s.player.current_track);
  const hasCurrentTrack = Boolean(currentTrack);
  const isPlaying = useAppStore((s) => s.player.is_playing);
  const queueIndex = useAppStore((s) => s.player.queue_index);
  const configShortcuts = useAppStore((s) => s.config?.shortcuts);
  const navigateBack = useAppStore((s) => s.navigateBack);
  const navigateForward = useAppStore((s) => s.navigateForward);
  const setLyricsOpen = useAppStore((s) => s.setLyricsOpen);
  const openStage = useAppStore((s) => s.openStage);
  const setQueueOpen = useAppStore((s) => s.setQueueOpen);
  const togglePlayPause = useAppStore((s) => s.togglePlayPause);
  const playPrev = useAppStore((s) => s.playPrev);
  const playNext = useAppStore((s) => s.playNext);
  const playNextInQueue = useAppStore((s) => s.playNextInQueue);
  const addToQueue = useAppStore((s) => s.addToQueue);
  const removeFromQueue = useAppStore((s) => s.removeFromQueue);
  const copyShareLink = useAppStore((s) => s.copyShareLink);
  const refreshCurrentView = useAppStore((s) => s.refreshCurrentView);

  const [coords, setCoords] = useState<{ left: number; top: number }>({
    left: menu.x,
    top: menu.y,
  });

  // Clamp menu position inside viewport & play subtle GSAP pop from click point
  useLayoutEffect(() => {
    const el = menuRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const pad = 10;
    const maxLeft = Math.max(pad, window.innerWidth - rect.width - pad);
    const maxTop = Math.max(pad, window.innerHeight - rect.height - pad);
    const clampedLeft = Math.max(pad, Math.min(menu.x, maxLeft));
    const clampedTop = Math.max(pad, Math.min(menu.y, maxTop));

    setCoords({ left: clampedLeft, top: clampedTop });

    if (!prefersReducedMotion()) {
      const originX = clampedLeft < menu.x ? 'right' : 'left';
      const originY = clampedTop < menu.y ? 'bottom' : 'top';
      gsap.fromTo(
        el,
        { opacity: 0, scale: 0.95, transformOrigin: `${originY} ${originX}` },
        {
          opacity: 1,
          scale: 1,
          duration: 0.14,
          ease: 'power2.out',
          overwrite: 'auto',
          clearProps: 'transform',
        },
      );
    }
  }, [menu, menuRef]);

  const run = (fn: () => void) => {
    onClose();
    fn();
  };

  const replaceEditableSelection = (
    el: HTMLInputElement | HTMLTextAreaElement,
    replacement: string,
  ) => {
    const start = el.selectionStart;
    const end = el.selectionEnd;
    const hasSelectionRange = start !== null && end !== null;
    const nextValue = hasSelectionRange
      ? el.value.slice(0, start) + replacement + el.value.slice(end)
      : replacement;
    const proto =
      el instanceof HTMLTextAreaElement
        ? HTMLTextAreaElement.prototype
        : HTMLInputElement.prototype;
    const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
    if (setter) {
      setter.call(el, nextValue);
    } else {
      el.value = nextValue;
    }
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.focus();
    if (hasSelectionRange) {
      const caret = start + replacement.length;
      try {
        el.setSelectionRange(caret, caret);
      } catch {
        // Ignore input types (such as number) that disallow setSelectionRange
      }
    }
  };

  const sections: MenuItem[][] = [];

  if (menu.editableEl) {
    const el = menu.editableEl;
    const writable = !el.readOnly && !el.disabled;
    sections.push([
      {
        id: 'cut',
        label: 'Cut',
        shortcut: 'Ctrl+X',
        icon: <Scissors size={14} strokeWidth={1.75} />,
        disabled: !writable || !menu.hasSelection,
        onSelect: () => {
          if (!menu.hasSelection) return;
          void navigator.clipboard?.writeText(menu.selectedText).catch(() => {});
          replaceEditableSelection(el, '');
        },
      },
      {
        id: 'copy',
        label: 'Copy',
        shortcut: 'Ctrl+C',
        icon: <Copy size={14} strokeWidth={1.75} />,
        disabled: !menu.hasSelection,
        onSelect: () => {
          if (!menu.hasSelection) return;
          void navigator.clipboard?.writeText(menu.selectedText).catch(() => {});
        },
      },
      {
        id: 'paste',
        label: 'Paste',
        shortcut: 'Ctrl+V',
        icon: <Clipboard size={14} strokeWidth={1.75} />,
        disabled: !writable,
        onSelect: () => {
          void navigator.clipboard
            ?.readText()
            .then((text) => {
              if (text) replaceEditableSelection(el, text);
            })
            .catch(() => {});
        },
      },
      {
        id: 'select-all',
        label: 'Select All',
        shortcut: 'Ctrl+A',
        icon: <ListChecks size={14} strokeWidth={1.75} />,
        disabled: el.value.length === 0,
        onSelect: () => {
          el.focus();
          el.select();
        },
      },
    ]);
  } else {
    if (menu.contextTarget && 'track' in menu.contextTarget) {
      const { track, queueIndex: targetQueueIdx } = menu.contextTarget;
      const trackItems: MenuItem[] = [
        {
          id: 'play-next',
          label: 'Play Next',
          icon: <ListStart size={14} strokeWidth={1.75} />,
          onSelect: () => void playNextInQueue(track),
        },
        {
          id: 'add-to-queue',
          label: 'Add to Queue',
          icon: <ListPlus size={14} strokeWidth={1.75} />,
          onSelect: () => void addToQueue(track),
        },
      ];
      const trackShareUrl = buildCleanTrackShareUrl(track.video_id);
      if (trackShareUrl) {
        trackItems.push({
          id: 'copy-track-link',
          label: 'Copy link',
          icon: <Share2 size={14} strokeWidth={1.75} />,
          onSelect: () => void copyShareLink(trackShareUrl),
        });
      }
      if (typeof targetQueueIdx === 'number' && targetQueueIdx !== queueIndex) {
        trackItems.push({
          id: 'remove-from-queue',
          label: 'Remove from Queue',
          icon: <Trash2 size={14} strokeWidth={1.75} />,
          onSelect: () => void removeFromQueue(targetQueueIdx),
        });
      }
      sections.push(trackItems);
    } else if (menu.contextTarget && 'collection' in menu.contextTarget) {
      const { collection } = menu.contextTarget;
      const collectionUrl = buildCleanCollectionShareUrl(collection.id, collection.kind);
      if (collectionUrl) {
        sections.push([
          {
            id: 'copy-collection-link',
            label: 'Copy link',
            icon: <Share2 size={14} strokeWidth={1.75} />,
            onSelect: () => void copyShareLink(collectionUrl),
          },
        ]);
      }
    }

    const canBack = lyricsOpen || navIndex > 0;
    const canForward = !lyricsOpen && navIndex < navHistoryLen - 1;

    if (menu.hasSelection) {
      sections.push([
        {
          id: 'copy-selection',
          label: 'Copy',
          shortcut: 'Ctrl+C',
          icon: <Copy size={14} strokeWidth={1.75} />,
          onSelect: () => {
            void navigator.clipboard?.writeText(menu.selectedText).catch(() => {});
          },
        },
      ]);
    }

    sections.push([
      {
        id: 'back',
        label: 'Back',
        shortcut: 'Alt+←',
        icon: <ArrowLeft size={14} strokeWidth={1.75} />,
        disabled: !canBack,
        onSelect: () => {
          if (lyricsOpen) {
            setLyricsOpen(false);
          } else {
            navigateBack();
          }
        },
      },
      {
        id: 'forward',
        label: 'Forward',
        shortcut: 'Alt+→',
        icon: <ArrowRight size={14} strokeWidth={1.75} />,
        disabled: !canForward,
        onSelect: () => navigateForward(),
      },
      {
        id: 'refresh',
        label: 'Refresh',
        shortcut: 'Ctrl+R',
        icon: <RefreshCw size={14} strokeWidth={1.75} />,
        onSelect: () => void refreshCurrentView(),
      },
    ]);

    if (hasCurrentTrack) {
      const shortcuts = resolvePlaybackShortcuts(configShortcuts);
      const shortcutHint = (binding: string) =>
        binding.trim() ? formatShortcutLabel(binding) : undefined;

      sections.push([
        {
          id: 'play-pause',
          label: isPlaying ? 'Pause' : 'Play',
          shortcut: shortcutHint(shortcuts.play_pause),
          icon: isPlaying ? (
            <Pause size={14} strokeWidth={1.75} />
          ) : (
            <Play size={14} strokeWidth={1.75} />
          ),
          onSelect: () => void togglePlayPause(),
        },
        {
          id: 'prev',
          label: 'Previous Track',
          shortcut: shortcutHint(shortcuts.prev_track),
          icon: <SkipBack size={14} strokeWidth={1.75} />,
          onSelect: () => void playPrev(),
        },
        {
          id: 'next',
          label: 'Next Track',
          shortcut: shortcutHint(shortcuts.next_track),
          icon: <SkipForward size={14} strokeWidth={1.75} />,
          onSelect: () => void playNext(),
        },
      ]);

      sections.push([
        lyricsOpen && stageMode === 'cover'
          ? {
              id: 'open-lyrics',
              label: 'Switch to Lyrics',
              icon: <MicVocal size={14} strokeWidth={1.75} />,
              onSelect: () => openStage('lyrics'),
            }
          : lyricsOpen && stageMode === 'lyrics'
            ? {
                id: 'open-cover',
                label: 'Switch to Cover',
                icon: <Disc3 size={14} strokeWidth={1.75} />,
                onSelect: () => openStage('cover'),
              }
            : {
                id: 'open-cover-stage',
                label: 'Now Playing Stage',
                icon: <Disc3 size={14} strokeWidth={1.75} />,
                onSelect: () => openStage('cover'),
              },
        ...(lyricsOpen
          ? [
              {
                id: 'close-stage',
                label: 'Close Stage',
                shortcut: 'Esc',
                icon: <X size={14} strokeWidth={1.75} />,
                onSelect: () => setLyricsOpen(false),
              },
            ]
          : []),
        {
          id: 'toggle-queue',
          label: queueOpen ? 'Hide Queue' : 'Show Queue',
          shortcut: shortcutHint(shortcuts.toggle_queue),
          icon: <ListMusic size={14} strokeWidth={1.75} />,
          onSelect: () => setQueueOpen(!queueOpen),
        },
        ...(!menu.contextTarget && currentTrack
          ? (() => {
              const currentUrl = buildCleanTrackShareUrl(currentTrack.video_id);
              return currentUrl
                ? [
                    {
                      id: 'copy-current-track-link',
                      label: 'Copy link',
                      icon: <Share2 size={14} strokeWidth={1.75} />,
                      onSelect: () => void copyShareLink(currentUrl),
                    },
                  ]
                : [];
            })()
          : []),
      ]);
    }
  }

  return (
    <div
      ref={menuRef}
      role="menu"
      aria-label="Bragi context menu"
      style={{ left: coords.left, top: coords.top }}
      className="fixed z-50 min-w-[212px] rounded-xl bg-bg-card bragi-floating p-1.5 select-none"
    >
      {sections.map((items, sIdx) => (
        <div key={sIdx}>
          {sIdx > 0 && <div className="my-1.5 h-px bg-hairline" />}
          <div className="space-y-0.5">
            {items.map((item) => (
              <button
                key={item.id}
                type="button"
                role="menuitem"
                disabled={item.disabled}
                onClick={() => run(item.onSelect)}
                className="w-full flex items-center justify-between gap-4 px-2.5 py-1.5 rounded-lg text-[13px] leading-[18px] text-ink-primary hover:bg-bg-hover disabled:opacity-40 disabled:pointer-events-none transition-colors duration-100 cursor-pointer focus-visible:outline-2 focus-visible:outline-accent"
              >
                <span className="flex items-center gap-2.5 min-w-0">
                  <span className="text-ink-secondary shrink-0">{item.icon}</span>
                  <span className="truncate">{item.label}</span>
                </span>
                {item.shortcut && (
                  <Mono tone="muted" className="shrink-0 text-[11px]">
                    {item.shortcut}
                  </Mono>
                )}
              </button>
            ))}
          </div>
        </div>
      ))}
    </div>
  );
}
