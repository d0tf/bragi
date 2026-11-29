import { useRef } from 'react';
import {
  Compass,
  Library,
  SlidersHorizontal,
  Settings,
  Disc3,
} from 'lucide-react';
import { Badge, Mono, NavItem, Text } from '@/components/ui';
import { gsap, prefersReducedMotion, useGSAP } from '@/lib/motion';
import { useAppStore, type NavTab } from '@/stores/appStore';

export function Sidebar() {
  const activeTab = useAppStore((s) => s.activeTab);
  const activeCollection = useAppStore((s) => s.activeCollection);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const sidebarCollapsed = useAppStore((s) => s.sidebarCollapsed);
  const config = useAppStore((s) => s.config);
  const activeStream = useAppStore((s) => s.player.active_stream);
  const isPlaying = useAppStore((s) => s.player.is_playing);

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
      badge: 'Ctrl ,',
    },
  ];

  return (
    <aside className="w-[232px] shrink-0 bg-bg-deep flex flex-col justify-between p-3">
      <nav ref={navRef} aria-label="Main navigation" className="relative space-y-1">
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

      {/* Compact Audio engine status card (DESIGN.md §8) */}
      <div className="rounded-lg bg-bg-card bragi-surface p-4 space-y-2">
        <div className="flex items-center justify-between gap-2">
          <Text as="span" size="xs" tone="muted" weight="medium">
            Audio engine
          </Text>
          <Badge variant={activeStream ? 'accent' : 'neutral'} mono>
            <Disc3
              size={11}
              strokeWidth={1.75}
              className={isPlaying ? 'animate-spin' : ''}
            />
            {activeStream ? activeStream.codec : 'Idle'}
          </Badge>
        </div>
        <Mono as="div" tone="secondary" className="truncate">
          {activeStream
            ? `${activeStream.bitrate_kbps} kbps · ${(activeStream.sample_rate / 1000).toFixed(1)} kHz`
            : 'Ready'}
        </Mono>
      </div>
    </aside>
  );
}
