import { useEffect } from 'react';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { Search } from 'lucide-react';
import { TitleBar } from '@/components/layout/TitleBar';
import { Sidebar } from '@/components/layout/Sidebar';
import { PlayerBar } from '@/components/player/PlayerBar';
import { QueueDrawer } from '@/components/player/QueueDrawer';
import { VolumeHud } from '@/components/player/VolumeHud';
import { SponsorBlockToast } from '@/components/player/SponsorBlockToast';
import { LyricsStage } from '@/components/overlays/LyricsStage';
import { AuthModal } from '@/components/overlays/AuthModal';
import { HomePage } from '@/pages/HomePage';
import { SearchPage } from '@/pages/SearchPage';
import { LibraryPage } from '@/pages/LibraryPage';
import { EqualizerPage } from '@/pages/EqualizerPage';
import { SettingsPage } from '@/pages/SettingsPage';
import { Text } from '@/components/ui';
import { useAppStore } from '@/stores/appStore';

export default function App() {
  const init = useAppStore((s) => s.init);
  const activeTab = useAppStore((s) => s.activeTab);
  const errorMessage = useAppStore((s) => s.player.error_message);
  const uiZoom = useAppStore((s) => s.uiZoom);
  const zoomHudValue = useAppStore((s) => s.zoomHudValue);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const setLyricsOpen = useAppStore((s) => s.setLyricsOpen);
  const toggleSidebar = useAppStore((s) => s.toggleSidebar);
  const stepUiZoom = useAppStore((s) => s.stepUiZoom);
  const resetUiZoom = useAppStore((s) => s.resetUiZoom);

  useEffect(() => {
    void init();
  }, [init]);

  // Apply native WebView2 zoom level smoothly whenever uiZoom changes
  useEffect(() => {
    try {
      void getCurrentWebview().setZoom(uiZoom).catch(() => {});
    } catch {
      // Ignore outside Tauri WebView environment
    }
  }, [uiZoom]);

  // Global desktop shortcuts: Ctrl+, (Settings), Ctrl+B (Toggle Sidebar), Ctrl+/Ctrl+Shift++ / Ctrl- / Ctrl+0 (Zoom)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;

      // Ctrl + , -> Open Settings
      if (e.key === ',' || e.code === 'Comma') {
        e.preventDefault();
        setLyricsOpen(false);
        setActiveTab('settings');
        return;
      }

      // Ctrl + B -> Hide / Show Navigation Sidebar
      if (!e.shiftKey && e.key.toLowerCase() === 'b') {
        e.preventDefault();
        toggleSidebar();
        return;
      }

      // Ctrl + (+) / Ctrl + (=) / Ctrl + Shift + (+) / Ctrl + Numpad+ -> Zoom In
      if (e.key === '+' || e.key === '=' || e.code === 'Equal' || e.code === 'NumpadAdd') {
        e.preventDefault();
        stepUiZoom(0.1);
        return;
      }

      // Ctrl + (-) / Ctrl + Numpad- -> Zoom Out
      if (e.key === '-' || e.key === '_' || e.code === 'Minus' || e.code === 'NumpadSubtract') {
        e.preventDefault();
        stepUiZoom(-0.1);
        return;
      }

      // Ctrl + 0 / Ctrl + Numpad0 -> Reset Zoom to 100%
      if (e.key === '0' || e.code === 'Digit0' || e.code === 'Numpad0') {
        e.preventDefault();
        resetUiZoom();
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [setActiveTab, setLyricsOpen, toggleSidebar, stepUiZoom, resetUiZoom]);

  return (
    <div className="h-screen w-screen flex flex-col bg-bg-canvas text-ink-primary overflow-hidden">
      <TitleBar />

      <div className="flex-1 min-h-0 flex relative overflow-hidden">
        <Sidebar />

        <main className="flex-1 min-w-0 overflow-y-auto bg-bg-canvas">
          {errorMessage && (
            <div className="mx-6 mt-4 rounded-lg bg-ember-subtle border border-ember/30 px-4 py-2.5 text-[12px] text-ember">
              {errorMessage}
            </div>
          )}

          {activeTab === 'home' && <HomePage />}
          {activeTab === 'search' && <SearchPage />}
          {activeTab === 'library' && <LibraryPage />}
          {activeTab === 'equalizer' && <EqualizerPage />}
          {activeTab === 'settings' && <SettingsPage />}
        </main>

        <QueueDrawer />
      </div>

      <PlayerBar />

      {/* Overlays */}
      <LyricsStage />
      <VolumeHud />
      {zoomHudValue !== null && (
        <div
          role="status"
          aria-live="polite"
          className="bragi-toast-enter bragi-floating fixed top-14 right-5 z-50 rounded-xl bg-bg-card/95 px-3.5 py-2 flex items-center gap-2 pointer-events-none"
        >
          <Search size={13} strokeWidth={1.75} className="text-accent" />
          <Text as="span" size="xs" weight="semibold" tone="primary" mono>
            Zoom {zoomHudValue}%
          </Text>
        </div>
      )}
      <SponsorBlockToast />
      <AuthModal />
    </div>
  );
}
