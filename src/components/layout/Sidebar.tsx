import {
  Compass,
  Search,
  Library,
  SlidersHorizontal,
  Settings,
  Disc3,
} from 'lucide-react';
import { Badge, Mono, NavItem, Text } from '@/components/ui';
import { useAppStore, type NavTab } from '@/stores/appStore';

export function Sidebar() {
  const activeTab = useAppStore((s) => s.activeTab);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const sidebarCollapsed = useAppStore((s) => s.sidebarCollapsed);
  const config = useAppStore((s) => s.config);
  const player = useAppStore((s) => s.player);

  if (sidebarCollapsed) return null;

  const eqActive = Boolean(config?.equalizer.enabled && !config?.equalizer.bypass);

  const navItems: { id: NavTab; label: string; icon: React.ReactNode; badge?: string }[] = [
    { id: 'home', label: 'Home', icon: <Compass size={18} strokeWidth={1.75} /> },
    { id: 'search', label: 'Search', icon: <Search size={18} strokeWidth={1.75} /> },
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
      <nav aria-label="Main navigation" className="space-y-1">
        {navItems.map((item) => (
          <NavItem
            key={item.id}
            active={activeTab === item.id}
            icon={item.icon}
            badge={item.badge}
            onClick={() => setActiveTab(item.id)}
          >
            {item.label}
          </NavItem>
        ))}
      </nav>

      {/* Compact Audio engine status card (DESIGN.md §8) */}
      <div className="rounded-lg bg-bg-card bragi-surface p-3.5 space-y-1.5">
        <div className="flex items-center justify-between gap-2">
          <Text as="span" size="xs" tone="muted" weight="medium">
            Audio engine
          </Text>
          <Badge variant={player.active_stream ? 'accent' : 'neutral'} mono>
            <Disc3
              size={11}
              strokeWidth={1.75}
              className={player.is_playing ? 'animate-spin' : ''}
            />
            {player.active_stream ? player.active_stream.codec : 'Idle'}
          </Badge>
        </div>
        <Mono as="div" tone="secondary" className="truncate">
          {player.active_stream
            ? `${player.active_stream.bitrate_kbps} kbps · ${(player.active_stream.sample_rate / 1000).toFixed(1)} kHz`
            : 'Ready'}
        </Mono>
      </div>
    </aside>
  );
}
