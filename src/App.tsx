import { useEffect } from 'react';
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
import { useAppStore } from '@/stores/appStore';

export default function App() {
  const init = useAppStore((s) => s.init);
  const activeTab = useAppStore((s) => s.activeTab);
  const errorMessage = useAppStore((s) => s.player.error_message);

  useEffect(() => {
    void init();
  }, [init]);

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
      <SponsorBlockToast />
      <AuthModal />
    </div>
  );
}
