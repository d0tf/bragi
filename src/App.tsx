import { Suspense, lazy, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { Check, Search } from 'lucide-react';
import { gsap, prefersReducedMotion, useGSAP } from '@/lib/motion';
import { isShortcutCaptureActive, shouldSuppressBrowserShortcut } from '@/lib/shortcuts';
import { TitleBar } from '@/components/layout/TitleBar';
import { Sidebar } from '@/components/layout/Sidebar';
import { PlayerBar } from '@/components/player/PlayerBar';
import { QueueDrawer } from '@/components/player/QueueDrawer';
import { SponsorBlockToast } from '@/components/player/SponsorBlockToast';
import { UpdateToast } from '@/components/overlays/UpdateToast';
import { AppContextMenu } from '@/components/overlays/AppContextMenu';
import { HomePage } from '@/pages/HomePage';
import { Mono, Text } from '@/components/ui';
import { useAppStore } from '@/stores/appStore';

const CollectionPage = lazy(() =>
  import('@/pages/CollectionPage').then((m) => ({ default: m.CollectionPage })),
);
const SearchPage = lazy(() =>
  import('@/pages/SearchPage').then((m) => ({ default: m.SearchPage })),
);
const LibraryPage = lazy(() =>
  import('@/pages/LibraryPage').then((m) => ({ default: m.LibraryPage })),
);
const EqualizerPage = lazy(() =>
  import('@/pages/EqualizerPage').then((m) => ({ default: m.EqualizerPage })),
);
const SettingsPage = lazy(() =>
  import('@/pages/SettingsPage').then((m) => ({ default: m.SettingsPage })),
);
const LyricsStage = lazy(() =>
  import('@/components/overlays/LyricsStage').then((m) => ({ default: m.LyricsStage })),
);
const AuthModal = lazy(() =>
  import('@/components/overlays/AuthModal').then((m) => ({ default: m.AuthModal })),
);

function RouteLoadingFallback() {
  return (
    <div className="py-24 flex justify-center">
      <span className="h-5 w-5 rounded-full border-2 border-accent border-t-transparent animate-spin" />
    </div>
  );
}

export default function App() {
  const init = useAppStore((s) => s.init);
  const activeTab = useAppStore((s) => s.activeTab);
  const activeCollection = useAppStore((s) => s.activeCollection);
  const collectionLoading = useAppStore((s) => s.collectionLoading);
  const errorMessage = useAppStore((s) => s.player.error_message);
  const homeSyncError = useAppStore((s) => s.homeSyncError);
  const dismissHomeSyncError = useAppStore((s) => s.dismissHomeSyncError);
  const shareToast = useAppStore((s) => s.shareToast);
  const uiZoom = useAppStore((s) => s.uiZoom);
  const zoomHudValue = useAppStore((s) => s.zoomHudValue);
  const setActiveTab = useAppStore((s) => s.setActiveTab);
  const navigateBack = useAppStore((s) => s.navigateBack);
  const navigateForward = useAppStore((s) => s.navigateForward);
  const setLyricsOpen = useAppStore((s) => s.setLyricsOpen);
  const lyricsOpen = useAppStore((s) => s.lyricsOpen);
  const authModalOpen = useAppStore((s) => s.authModalOpen);
  const toggleSidebar = useAppStore((s) => s.toggleSidebar);
  const stepUiZoom = useAppStore((s) => s.stepUiZoom);
  const resetUiZoom = useAppStore((s) => s.resetUiZoom);
  const refreshCurrentView = useAppStore((s) => s.refreshCurrentView);

  const [lyricsMounted, setLyricsMounted] = useState(lyricsOpen);
  const [authMounted, setAuthMounted] = useState(authModalOpen);
  if (lyricsOpen && !lyricsMounted) {
    setLyricsMounted(true);
  }
  if (authModalOpen && !authMounted) {
    setAuthMounted(true);
  }

  const mainRef = useRef<HTMLElement>(null);
  const pageOutletRef = useRef<HTMLDivElement>(null);
  const scrollPositionsRef = useRef<Map<string, number>>(new Map());
  const firstViewRenderRef = useRef(true);
  const viewKey =
    activeCollection || collectionLoading
      ? `collection:${activeCollection?.id ?? 'loading'}`
      : `tab:${activeTab}`;
  const activeViewKeyRef = useRef(viewKey);

  useLayoutEffect(() => {
    activeViewKeyRef.current = viewKey;
    const mainEl = mainRef.current;
    if (!mainEl) return;
    mainEl.scrollTop = scrollPositionsRef.current.get(viewKey) ?? 0;
  }, [viewKey]);

  useGSAP(
    () => {
      if (firstViewRenderRef.current) {
        firstViewRenderRef.current = false;
        return;
      }
      if (!pageOutletRef.current || prefersReducedMotion()) return;
      gsap.fromTo(
        pageOutletRef.current,
        { opacity: 0, y: 8 },
        {
          opacity: 1,
          y: 0,
          duration: 0.22,
          ease: 'power2.out',
          overwrite: 'auto',
          clearProps: 'transform,opacity',
        },
      );
    },
    { dependencies: [viewKey], scope: pageOutletRef },
  );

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

  // Global desktop shortcuts: Ctrl+, (Settings), Ctrl+B (Sidebar), Ctrl++/-/0 (Zoom), Alt+Left/Right & Mouse4/Mouse5 (Back/Forward)
  useEffect(() => {
    const onCaptureKeyDown = (e: KeyboardEvent) => {
      // Handle Ctrl+R cleanly in both dev & production as a soft refresh of the active view
      if (
        !isShortcutCaptureActive() &&
        (e.ctrlKey || e.metaKey) &&
        !e.altKey &&
        !e.shiftKey &&
        e.key.toLowerCase() === 'r'
      ) {
        e.preventDefault();
        void refreshCurrentView();
        return;
      }

      // Suppress unnecessary native WebView2 / Edge browser shortcuts (Ctrl+F Find bar, F3/F5/F7, Print, Save, etc.)
      // Never stop propagation here so SettingsPage's capture-phase shortcut recorder still receives the event.
      if (shouldSuppressBrowserShortcut(e, import.meta.env.DEV)) {
        e.preventDefault();
      }
    };

    const onAppKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented || isShortcutCaptureActive()) return;

      if (
        e.key === 'BrowserBack' ||
        (e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && e.key === 'ArrowLeft')
      ) {
        e.preventDefault();
        navigateBack();
        return;
      }

      if (
        e.key === 'BrowserForward' ||
        (e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && e.key === 'ArrowRight')
      ) {
        e.preventDefault();
        navigateForward();
        return;
      }

      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;

      const lowerKey = e.key.toLowerCase();

      if (!e.shiftKey && (e.key === ',' || e.code === 'Comma')) {
        e.preventDefault();
        setLyricsOpen(false);
        setActiveTab('settings');
        return;
      }

      if (!e.shiftKey && lowerKey === 'b') {
        e.preventDefault();
        toggleSidebar();
        return;
      }

      if (e.key === '+' || e.key === '=' || e.code === 'Equal' || e.code === 'NumpadAdd') {
        e.preventDefault();
        stepUiZoom(0.1);
        return;
      }

      if (e.key === '-' || e.key === '_' || e.code === 'Minus' || e.code === 'NumpadSubtract') {
        e.preventDefault();
        stepUiZoom(-0.1);
        return;
      }

      if (!e.shiftKey && (e.key === '0' || e.code === 'Digit0' || e.code === 'Numpad0')) {
        e.preventDefault();
        resetUiZoom();
      }
    };

    const onMouseDown = (e: MouseEvent) => {
      // Block middle-click browser autoscroll circle and Mouse4/Mouse5 browser history triggers
      if (e.button === 1 || e.button === 3 || e.button === 4) {
        e.preventDefault();
      }
    };

    const onAuxClick = (e: MouseEvent) => {
      if (e.button === 1) {
        e.preventDefault();
      }
    };

    const onWheel = (e: WheelEvent) => {
      // Block WebView2 native Ctrl+Wheel browser zoom (Bragi controls zoom via uiZoom)
      if (e.ctrlKey || e.metaKey) {
        e.preventDefault();
      }
    };

    const onMouseUp = (e: MouseEvent) => {
      if (e.button === 3) {
        e.preventDefault();
        navigateBack();
      } else if (e.button === 4) {
        e.preventDefault();
        navigateForward();
      }
    };

    window.addEventListener('keydown', onCaptureKeyDown, { capture: true });
    window.addEventListener('keydown', onAppKeyDown);
    window.addEventListener('mousedown', onMouseDown);
    window.addEventListener('auxclick', onAuxClick);
    window.addEventListener('wheel', onWheel, { passive: false });
    window.addEventListener('mouseup', onMouseUp);
    return () => {
      window.removeEventListener('keydown', onCaptureKeyDown, { capture: true });
      window.removeEventListener('keydown', onAppKeyDown);
      window.removeEventListener('mousedown', onMouseDown);
      window.removeEventListener('auxclick', onAuxClick);
      window.removeEventListener('wheel', onWheel);
      window.removeEventListener('mouseup', onMouseUp);
    };
  }, [
    setActiveTab,
    navigateBack,
    navigateForward,
    setLyricsOpen,
    toggleSidebar,
    stepUiZoom,
    resetUiZoom,
    refreshCurrentView,
  ]);

  useEffect(() => {
    if (!homeSyncError) return;
    const timer = setTimeout(() => dismissHomeSyncError(), 4500);
    return () => clearTimeout(timer);
  }, [homeSyncError, dismissHomeSyncError]);

  return (
    <div className="h-screen w-screen flex flex-col bg-bg-deep text-ink-primary overflow-hidden">
      <TitleBar />

      <div className="flex-1 min-h-0 flex relative overflow-hidden">
        <Sidebar />

        {/* Framed page canvas with symmetric rounded top corners inside bg-deep chrome */}
        <main
          ref={mainRef}
          onScroll={(e) => {
            scrollPositionsRef.current.set(activeViewKeyRef.current, e.currentTarget.scrollTop);
          }}
          className="@container/main flex-1 min-w-0 overflow-y-auto bg-bg-canvas rounded-t-lg bragi-surface"
        >
          {errorMessage && (
            <div className="mx-8 mt-5 rounded-md bg-ember-soft px-4 py-2.5">
              <Text size="sm" tone="ember">
                {errorMessage}
              </Text>
            </div>
          )}

          <div ref={pageOutletRef} className="min-h-full">
            <Suspense fallback={<RouteLoadingFallback />}>
              {activeCollection || collectionLoading ? (
                <CollectionPage />
              ) : (
                <>
                  {activeTab === 'home' && <HomePage />}
                  {activeTab === 'search' && <SearchPage />}
                  {activeTab === 'library' && <LibraryPage />}
                  {activeTab === 'equalizer' && <EqualizerPage />}
                  {activeTab === 'settings' && <SettingsPage />}
                </>
              )}
            </Suspense>
          </div>
        </main>

        <QueueDrawer />
      </div>

      <PlayerBar />

      {/* Overlays */}
      {lyricsMounted && (
        <Suspense fallback={null}>
          <LyricsStage />
        </Suspense>
      )}
      {shareToast && (
        <div
          role="status"
          aria-live="polite"
          className="bragi-toast-enter bragi-floating fixed bottom-24 left-1/2 -translate-x-1/2 z-50 rounded-lg bg-bg-card px-4 py-2.5 flex items-center gap-2 pointer-events-none"
        >
          <Check size={14} strokeWidth={2} className="text-accent shrink-0" />
          <Text as="span" size="sm" tone="primary">
            {shareToast}
          </Text>
        </div>
      )}
      {zoomHudValue !== null && (
        <div
          role="status"
          aria-live="polite"
          className="bragi-toast-enter bragi-floating fixed top-14 right-5 z-50 rounded-lg bg-bg-card px-3.5 py-2 flex items-center gap-2 pointer-events-none"
        >
          <Search size={13} strokeWidth={1.75} className="text-ink-secondary" />
          <Mono tone="primary">Zoom {zoomHudValue}%</Mono>
        </div>
      )}
      {homeSyncError && (
        <div
          role="status"
          aria-live="polite"
          className="bragi-toast-enter bragi-floating fixed bottom-24 left-1/2 -translate-x-1/2 z-50 rounded-lg bg-bg-card px-4 py-2.5 flex items-center gap-3"
        >
          <Text as="span" size="sm" tone="ember">
            {homeSyncError}
          </Text>
        </div>
      )}
      <SponsorBlockToast />
      <UpdateToast />
      {authMounted && (
        <Suspense fallback={null}>
          <AuthModal />
        </Suspense>
      )}
      <AppContextMenu />
    </div>
  );
}
