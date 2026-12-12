import { useEffect, useRef, useState } from 'react';
import { Heading, Text } from '@/components/ui';
import {
  DEFAULT_PLAYBACK_SHORTCUTS,
  PLAYBACK_SHORTCUT_META,
  findShortcutConflict,
  formatShortcutLabel,
  isReservedShortcut,
  isValidGlobalShortcut,
  keyboardEventToShortcut,
  normalizeShortcut,
  resolvePlaybackShortcuts,
} from '@/lib/shortcuts';
import { bragiApi } from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';
import type { AppConfig, AudioCacheStats, AudioOutputDevice } from '@/types/bragi';
import { AboutSection } from './settings/AboutSection';
import { AppearanceSection } from './settings/AppearanceSection';
import { PlaybackSection } from './settings/PlaybackSection';
import { PluginsSection } from './settings/PluginsSection';
import { QualitySection } from './settings/QualitySection';
import { ShortcutsSection } from './settings/ShortcutsSection';
import {
  DEFAULT_AUDIO_CACHE,
  GLOBAL_VOLUME_SHORTCUT_META,
  SECTIONS,
  isGlobalVolumeTarget,
  type GlobalVolumeShortcutAction,
  type SettingsSectionId,
  type ShortcutNotice,
  type ShortcutRecorderTarget,
} from './settings/types';
import { WindowsSection } from './settings/WindowsSection';

export function SettingsPage() {
  const config = useAppStore((s) => s.config);
  const updateConfig = useAppStore((s) => s.updateConfig);
  const uiZoom = useAppStore((s) => s.uiZoom);
  const stepUiZoom = useAppStore((s) => s.stepUiZoom);
  const resetUiZoom = useAppStore((s) => s.resetUiZoom);
  const updateStatus = useAppStore((s) => s.updateStatus);
  const availableUpdate = useAppStore((s) => s.availableUpdate);
  const updateProgress = useAppStore((s) => s.updateProgress);
  const updateError = useAppStore((s) => s.updateError);
  const checkForAppUpdate = useAppStore((s) => s.checkForAppUpdate);
  const installAppUpdate = useAppStore((s) => s.installAppUpdate);

  const [activeSection, setActiveSection] = useState<SettingsSectionId>('appearance');
  const [recordingAction, setRecordingAction] = useState<ShortcutRecorderTarget | null>(null);
  const [shortcutNotice, setShortcutNotice] = useState<ShortcutNotice | null>(null);
  const [cacheStats, setCacheStats] = useState<AudioCacheStats | null>(null);
  const [clearingCache, setClearingCache] = useState(false);
  const [audioDevices, setAudioDevices] = useState<AudioOutputDevice[]>([]);
  const [refreshingDevices, setRefreshingDevices] = useState(false);
  const containerRef = useRef<HTMLDivElement>(null);
  const lockUntilRef = useRef(0);
  const noticeTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    let cancelled = false;
    bragiApi
      .getAudioCacheStats()
      .then((stats) => {
        if (!cancelled) setCacheStats(stats);
      })
      .catch(() => {
        // Ignore when running outside Tauri runtime
      });
    bragiApi
      .listAudioOutputDevices()
      .then((devices) => {
        if (!cancelled) setAudioDevices(devices);
      })
      .catch(() => {
        // Ignore when running outside Tauri runtime
      });
    return () => {
      cancelled = true;
      if (noticeTimerRef.current) clearTimeout(noticeTimerRef.current);
    };
  }, []);

  // Capture-phase key recorder for customizable playback shortcuts
  useEffect(() => {
    if (!recordingAction || !config) return;

    const showNotice = (tone: 'ember' | 'secondary', text: string) => {
      setShortcutNotice({ tone, text });
      if (noticeTimerRef.current) clearTimeout(noticeTimerRef.current);
      noticeTimerRef.current = setTimeout(() => {
        setShortcutNotice(null);
        noticeTimerRef.current = null;
      }, 3500);
    };

    const onCaptureKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();

      if (e.key === 'Escape') {
        setRecordingAction(null);
        return;
      }

      const currentShortcuts = resolvePlaybackShortcuts(config.shortcuts);

      if (
        (e.key === 'Backspace' || e.key === 'Delete') &&
        !e.ctrlKey &&
        !e.metaKey &&
        !e.altKey &&
        !e.shiftKey
      ) {
        const next = structuredClone(config);
        if (isGlobalVolumeTarget(recordingAction)) {
          next.precise_volume[recordingAction] = '';
        } else {
          next.shortcuts = { ...currentShortcuts, [recordingAction]: '' };
        }
        void updateConfig(next);
        setRecordingAction(null);
        setShortcutNotice(null);
        return;
      }

      const combo = keyboardEventToShortcut(e);
      if (!combo) return;

      if (isGlobalVolumeTarget(recordingAction)) {
        if (!isValidGlobalShortcut(combo)) {
          showNotice(
            'ember',
            'Global shortcuts require Ctrl, Alt, Shift, or a function key (F1–F24).',
          );
          return;
        }
        if (isReservedShortcut(combo)) {
          showNotice(
            'ember',
            `${formatShortcutLabel(combo)} is reserved by Bragi and cannot be reassigned.`,
          );
          return;
        }

        const next = structuredClone(config);
        const otherAction: GlobalVolumeShortcutAction =
          recordingAction === 'global_volume_up' ? 'global_volume_down' : 'global_volume_up';
        const reassignedFromLabels: string[] = [];

        if (normalizeShortcut(next.precise_volume[otherAction]) === combo) {
          next.precise_volume[otherAction] = '';
          const otherLabel =
            GLOBAL_VOLUME_SHORTCUT_META.find((m) => m.action === otherAction)?.label ??
            otherAction;
          reassignedFromLabels.push(otherLabel);
        }

        const updatedPlayback = { ...currentShortcuts };
        for (const meta of PLAYBACK_SHORTCUT_META) {
          if (normalizeShortcut(updatedPlayback[meta.action]) === combo) {
            updatedPlayback[meta.action] = '';
            reassignedFromLabels.push(meta.label);
          }
        }
        next.shortcuts = updatedPlayback;

        if (reassignedFromLabels.length > 0) {
          const targetLabel =
            GLOBAL_VOLUME_SHORTCUT_META.find((m) => m.action === recordingAction)?.label ??
            recordingAction;
          showNotice(
            'secondary',
            `${formatShortcutLabel(combo)} reassigned from ${reassignedFromLabels.join(', ')} to ${targetLabel}.`,
          );
        } else {
          setShortcutNotice(null);
        }

        next.precise_volume[recordingAction] = combo;
        void updateConfig(next);
        setRecordingAction(null);
        return;
      }

      const conflict = findShortcutConflict(currentShortcuts, recordingAction, combo);
      if (conflict?.kind === 'reserved') {
        showNotice(
          'ember',
          `${formatShortcutLabel(combo)} is reserved by Bragi and cannot be reassigned.`,
        );
        return;
      }

      const next = structuredClone(config);
      const updatedShortcuts = { ...currentShortcuts, [recordingAction]: combo };
      const reassignedFromLabels: string[] = [];

      if (conflict?.kind === 'action') {
        updatedShortcuts[conflict.action] = '';
        const conflictLabel =
          PLAYBACK_SHORTCUT_META.find((m) => m.action === conflict.action)?.label ??
          conflict.action;
        reassignedFromLabels.push(conflictLabel);
      }

      for (const meta of GLOBAL_VOLUME_SHORTCUT_META) {
        if (normalizeShortcut(next.precise_volume[meta.action]) === combo) {
          next.precise_volume[meta.action] = '';
          reassignedFromLabels.push(meta.label);
        }
      }

      if (reassignedFromLabels.length > 0) {
        const targetLabel =
          PLAYBACK_SHORTCUT_META.find((m) => m.action === recordingAction)?.label ??
          recordingAction;
        showNotice(
          'secondary',
          `${formatShortcutLabel(combo)} reassigned from ${reassignedFromLabels.join(', ')} to ${targetLabel}.`,
        );
      } else {
        setShortcutNotice(null);
      }

      next.shortcuts = updatedShortcuts;
      void updateConfig(next);
      setRecordingAction(null);
    };

    window.addEventListener('keydown', onCaptureKeyDown, true);
    return () => window.removeEventListener('keydown', onCaptureKeyDown, true);
  }, [recordingAction, config, updateConfig]);

  const hasConfig = config !== null;

  // Scroll-spy synced to the nearest scrollable <main> container
  useEffect(() => {
    if (!hasConfig) return;
    const scroller = containerRef.current?.closest('main');
    if (!scroller) return;

    const updateFromScroll = () => {
      if (Date.now() < lockUntilRef.current) return;
      const nearBottom =
        scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 24;
      if (nearBottom) {
        setActiveSection(SECTIONS[SECTIONS.length - 1].id);
        return;
      }

      const topOffset = scroller.getBoundingClientRect().top + 96;
      let current: SettingsSectionId = SECTIONS[0].id;
      for (const sec of SECTIONS) {
        const el = document.getElementById(`settings-${sec.id}`);
        if (el && el.getBoundingClientRect().top <= topOffset) {
          current = sec.id;
        }
      }
      setActiveSection(current);
    };

    scroller.addEventListener('scroll', updateFromScroll, { passive: true });
    updateFromScroll();
    return () => scroller.removeEventListener('scroll', updateFromScroll);
  }, [hasConfig]);

  if (!config) return null;

  const patch = (updater: (draft: AppConfig) => AppConfig) => {
    void updateConfig(updater(structuredClone(config)));
  };

  const shortcuts = resolvePlaybackShortcuts(config.shortcuts);
  const shortcutsAreDefault =
    PLAYBACK_SHORTCUT_META.every(
      ({ action }) =>
        normalizeShortcut(shortcuts[action]) ===
        normalizeShortcut(DEFAULT_PLAYBACK_SHORTCUTS[action]),
    ) &&
    normalizeShortcut(config.precise_volume.global_volume_up) === '' &&
    normalizeShortcut(config.precise_volume.global_volume_down) === '';

  const clearShortcut = (action: ShortcutRecorderTarget) => {
    setRecordingAction((cur) => (cur === action ? null : cur));
    setShortcutNotice(null);
    patch((d) => {
      if (isGlobalVolumeTarget(action)) {
        d.precise_volume[action] = '';
      } else {
        d.shortcuts = { ...resolvePlaybackShortcuts(d.shortcuts), [action]: '' };
      }
      return d;
    });
  };

  const resetShortcutsToDefaults = () => {
    setRecordingAction(null);
    setShortcutNotice(null);
    patch((d) => {
      d.shortcuts = { ...DEFAULT_PLAYBACK_SHORTCUTS };
      d.precise_volume.global_volume_up = '';
      d.precise_volume.global_volume_down = '';
      return d;
    });
  };

  const audioCache = config.audio_cache ?? DEFAULT_AUDIO_CACHE;

  const handleCacheLimitChange = async (nextMb: number) => {
    const next = structuredClone(config);
    next.audio_cache = { ...audioCache, max_size_mb: nextMb };
    await updateConfig(next);
    try {
      const refreshed = await bragiApi.getAudioCacheStats();
      setCacheStats(refreshed);
    } catch {
      // Ignore when running outside Tauri runtime
    }
  };

  const handleClearCache = async () => {
    if (clearingCache) return;
    setClearingCache(true);
    try {
      const cleared = await bragiApi.clearAudioCache();
      setCacheStats(cleared);
    } catch {
      // Ignore when running outside Tauri runtime
    } finally {
      setClearingCache(false);
    }
  };

  const handleRefreshAudioDevices = async () => {
    if (refreshingDevices) return;
    setRefreshingDevices(true);
    try {
      const devices = await bragiApi.listAudioOutputDevices();
      setAudioDevices(devices);
    } catch {
      // Ignore when running outside Tauri runtime
    } finally {
      setRefreshingDevices(false);
    }
  };

  const scrollToSection = (id: SettingsSectionId) => {
    setActiveSection(id);
    lockUntilRef.current = Date.now() + 450;
    document.getElementById(`settings-${id}`)?.scrollIntoView({ behavior: 'smooth', block: 'start' });
  };

  return (
    <div ref={containerRef} className="p-8 max-w-[1040px] mx-auto pb-16">
      <div className="space-y-1 mb-8">
        <Heading level={1}>Settings</Heading>
        <Text size="sm" tone="secondary">
          Configure appearance, playback, audio quality, Windows behavior, and plugins.
        </Text>
      </div>

      <div className="flex flex-col md:flex-row items-start gap-8">
        {/* Left section list (DESIGN.md §8) */}
        <nav
          aria-label="Settings sections"
          className="w-full md:w-[180px] shrink-0 md:sticky md:top-6 flex md:flex-col gap-1 overflow-x-auto pb-2 md:pb-0"
        >
          {SECTIONS.map((sec) => {
            const active = activeSection === sec.id;
            return (
              <button
                key={sec.id}
                type="button"
                onClick={() => scrollToSection(sec.id)}
                className={`bragi-pressable flex items-center h-9 px-3 rounded-md text-left whitespace-nowrap cursor-pointer ${
                  active
                    ? 'bg-bg-raised text-ink-primary'
                    : 'text-ink-secondary hover:bg-bg-card hover:text-ink-primary'
                }`}
              >
                <Text
                  as="span"
                  size="sm"
                  weight={active ? 'medium' : 'normal'}
                  tone={active ? 'primary' : 'secondary'}
                >
                  {sec.label}
                </Text>
              </button>
            );
          })}
        </nav>

        {/* Right settings panels (760px max per DESIGN.md §3 & §8) */}
        <div className="flex-1 min-w-0 max-w-[760px] w-full space-y-8">
          <AppearanceSection
            theme={config.appearance.theme}
            uiZoom={uiZoom}
            stepUiZoom={stepUiZoom}
            resetUiZoom={resetUiZoom}
            patch={patch}
          />
          <PlaybackSection config={config} patch={patch} />
          <ShortcutsSection
            shortcuts={shortcuts}
            preciseVolume={config.precise_volume}
            shortcutsAreDefault={shortcutsAreDefault}
            recordingAction={recordingAction}
            shortcutNotice={shortcutNotice}
            setRecordingAction={setRecordingAction}
            setShortcutNotice={setShortcutNotice}
            onClearShortcut={clearShortcut}
            onResetDefaults={resetShortcutsToDefaults}
          />
          <QualitySection
            config={config}
            audioCache={audioCache}
            cacheStats={cacheStats}
            clearingCache={clearingCache}
            audioDevices={audioDevices}
            refreshingDevices={refreshingDevices}
            onRefreshAudioDevices={handleRefreshAudioDevices}
            onCacheLimitChange={handleCacheLimitChange}
            onClearCache={handleClearCache}
            patch={patch}
          />
          <WindowsSection config={config} patch={patch} />
          <PluginsSection config={config} patch={patch} />
          <AboutSection
            updateStatus={updateStatus}
            availableUpdate={availableUpdate}
            updateProgress={updateProgress}
            updateError={updateError}
            checkForAppUpdate={checkForAppUpdate}
            installAppUpdate={installAppUpdate}
          />
        </div>
      </div>
    </div>
  );
}
