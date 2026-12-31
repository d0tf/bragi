import { useRef } from 'react';
import {
  Compass,
  Heart,
  Library,
  SlidersHorizontal,
  Settings,
} from 'lucide-react';
import { MediaCover, Mono, NavItem, Text } from '@/components/ui';
import { gsap, prefersReducedMotion, useGSAP } from '@/lib/motion';
import { useAppStore, type NavTab } from '@/stores/appStore';

function normalizeCollectionId(id: string): string {
  return id.replace(/^VL/, '');
}

export function Sidebar() {
  const activeTab = useAppStore((s) => s.activeTab);
  const activeCollection = useAppStore((s) => s.activeCollection);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const sidebarCollapsed = useAppStore((s) => s.sidebarCollapsed);
  const config = useAppStore((s) => s.config);
  const auth = useAppStore((s) => s.auth);
  const libraryData = useAppStore((s) => s.libraryData);
  const libraryFilter = useAppStore((s) => s.libraryFilter);
  const setLibraryFilter = useAppStore((s) => s.setLibraryFilter);
  const openCollection = useAppStore((s) => s.openCollection);
  const setContextMenuTarget = useAppStore((s) => s.setContextMenuTarget);
  const updateStatus = useAppStore((s) => s.updateStatus);
  const availableUpdate = useAppStore((s) => s.availableUpdate);

  const navRef = useRef<HTMLElement>(null);
  const indicatorRef = useRef<HTMLDivElement>(null);
  const itemRefs = useRef<Partial<Record<NavTab, HTMLDivElement | null>>>({});
  const hasPositionedRef = useRef(false);

  const highlightedTab: NavTab | null = activeCollection ? null : activeTab;

  useGSAP(
    () => {
      if (sidebarCollapsed || !indicatorRef.current) return;
      const target = highlightedTab ? itemRefs.current[highlightedTab] : null;
      if (!target) {
        gsap.to(indicatorRef.current, {
          autoAlpha: 0,
          duration: prefersReducedMotion() ? 0 : 0.16,
          ease: 'power2.out',
          overwrite: 'auto',
        });
        return;
      }

      const y = target.offsetTop;
      const height = target.offsetHeight;
      if (!hasPositionedRef.current || prefersReducedMotion()) {
        gsap.set(indicatorRef.current, { y, height, autoAlpha: 1 });
        hasPositionedRef.current = true;
      } else {
        gsap.to(indicatorRef.current, {
          y,
          height,
          autoAlpha: 1,
          duration: 0.26,
          ease: 'power3.out',
          overwrite: 'auto',
        });
      }
    },
    { dependencies: [highlightedTab, sidebarCollapsed], scope: navRef },
  );

  if (sidebarCollapsed) return null;

  const eqActive = Boolean(config?.equalizer.enabled && !config?.equalizer.bypass);
  const settingsBadge =
    updateStatus === 'available' && availableUpdate?.version
      ? `v${availableUpdate.version}`
      : updateStatus === 'downloading'
        ? 'Updating'
        : undefined;
  const likedCount = libraryData?.liked_tracks.length ?? 0;
  const playlists = libraryData?.playlists ?? [];
  const showQuickPlaylists = auth.is_logged_in && (likedCount > 0 || playlists.length > 0);
  const activePlaylistId =
    activeCollection?.kind === 'playlist' ? normalizeCollectionId(activeCollection.id) : null;
  const likedActive = activeTab === 'library' && !activeCollection && libraryFilter === 'liked';

  const navItems: { id: NavTab; label: string; icon: React.ReactNode; badge?: string }[] = [
    { id: 'home', label: 'Home', icon: <Compass size={18} strokeWidth={1.75} /> },
    { id: 'library', label: 'Library', icon: <Library size={18} strokeWidth={1.75} /> },
    {
      id: 'equalizer',
      label: 'Equalizer',
      icon: <SlidersHorizontal size={18} strokeWidth={1.75} />,
      badge: eqActive ? config?.equalizer.active_preset : 'Off',
    },
    {
      id: 'settings',
      label: 'Settings',
      icon: <Settings size={18} strokeWidth={1.75} />,
      badge: settingsBadge,
    },
  ];

  return (
    <aside className="w-[232px] shrink-0 bg-bg-deep flex flex-col gap-3 p-3 overflow-hidden">
      <nav ref={navRef} aria-label="Main navigation" className="relative space-y-1 shrink-0">
        <div
          ref={indicatorRef}
          aria-hidden="true"
          className="pointer-events-none absolute inset-x-0 top-0 h-[38px] rounded-md bg-bg-raised opacity-0 will-change-transform"
        />
        {navItems.map((item) => {
          const isActive = highlightedTab === item.id;
          return (
            <div
              key={item.id}
              ref={(el) => {
                itemRefs.current[item.id] = el;
              }}
              className="relative z-10"
            >
              <NavItem
                active={isActive}
                icon={item.icon}
                badge={item.badge}
                onClick={() => setActiveTab(item.id)}
                className={isActive ? '!bg-transparent' : undefined}
              >
                {item.label}
              </NavItem>
            </div>
          );
        })}
      </nav>

      {showQuickPlaylists && (
        <div className="flex-1 min-h-0 flex flex-col gap-2 pt-3 border-t border-hairline">
          <Text as="div" size="xs" tone="muted" weight="medium" className="px-3 shrink-0">
            Playlists
          </Text>
          <div
            aria-label="Quick playlists"
            className="flex-1 min-h-0 overflow-y-auto space-y-0.5 pr-0.5"
          >
            {likedCount > 0 && (
              <button
                type="button"
                aria-current={likedActive ? 'page' : undefined}
                onClick={() => {
                  setLibraryFilter('liked');
                  setActiveTab('library');
                }}
                className={`bragi-pressable w-full h-9 px-2.5 rounded-md flex items-center gap-2.5 text-left cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent ${
                  likedActive
                    ? 'bg-bg-raised text-ink-primary'
                    : 'text-ink-secondary hover:bg-bg-card hover:text-ink-primary'
                }`}
              >
                <span className="h-6 w-6 rounded-sm shrink-0 bg-accent-soft text-accent flex items-center justify-center">
                  <Heart size={13} strokeWidth={2} />
                </span>
                <Text
                  as="span"
                  size="sm"
                  weight={likedActive ? 'medium' : 'normal'}
                  tone={likedActive ? 'primary' : 'secondary'}
                  className="flex-1 min-w-0 truncate"
                >
                  Liked songs
                </Text>
                <Mono tone="muted" className="shrink-0">
                  {likedCount}
                </Mono>
              </button>
            )}

            {playlists.map((pl) => {
              const isPlaylistActive = activePlaylistId === normalizeCollectionId(pl.id);
              return (
                <button
                  key={pl.id}
                  type="button"
                  aria-current={isPlaylistActive ? 'page' : undefined}
                  onClick={() => void openCollection(pl.id, 'playlist')}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    setContextMenuTarget({
                      collection: { id: pl.id, kind: 'playlist', title: pl.title },
                    });
                  }}
                  title={pl.title}
                  className={`bragi-pressable w-full h-9 px-2.5 rounded-md flex items-center gap-2.5 text-left cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent ${
                    isPlaylistActive
                      ? 'bg-bg-raised text-ink-primary'
                      : 'text-ink-secondary hover:bg-bg-card hover:text-ink-primary'
                  }`}
                >
                  <MediaCover
                    src={pl.thumbnail_url}
                    alt={pl.title}
                    className="h-6 w-6 rounded-sm shrink-0"
                    iconSize={12}
                  />
                  <Text
                    as="span"
                    size="sm"
                    weight={isPlaylistActive ? 'medium' : 'normal'}
                    tone={isPlaylistActive ? 'primary' : 'secondary'}
                    className="flex-1 min-w-0 truncate"
                  >
                    {pl.title}
                  </Text>
                </button>
              );
            })}
          </div>
        </div>
      )}
    </aside>
  );
}
