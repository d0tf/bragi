import { useEffect, useRef, useState, type ComponentProps } from 'react';
import { openUrl } from '@tauri-apps/plugin-opener';
import { Download, Globe, Minus, Plus, RefreshCw, Star, X } from 'lucide-react';
import {
  Button,
  Card,
  Chip,
  Heading,
  Input,
  Kbd,
  Mono,
  Select,
  SettingRow,
  Text,
  Toggle,
} from '@/components/ui';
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
  type PlaybackShortcutAction,
} from '@/lib/shortcuts';
import { bragiApi } from '@/lib/tauri';
import { useAppStore } from '@/stores/appStore';
import type {
  AppConfig,
  AudioCacheConfig,
  AudioCacheStats,
  AudioOutputDevice,
  CodecPreference,
  DiscordStatusDisplay,
  LyricsProviderId,
  QualityPreference,
  ThemeMode,
} from '@/types/bragi';

const APP_VERSION = typeof __APP_VERSION__ !== 'undefined' ? __APP_VERSION__ : 'dev';

type SettingsSectionId =
  | 'appearance'
  | 'playback'
  | 'shortcuts'
  | 'quality'
  | 'windows'
  | 'plugins'
  | 'about';

const SECTIONS: { id: SettingsSectionId; label: string }[] = [
  { id: 'appearance', label: 'Appearance' },
  { id: 'playback', label: 'Playback' },
  { id: 'shortcuts', label: 'Shortcuts' },
  { id: 'quality', label: 'Audio quality' },
  { id: 'windows', label: 'Windows' },
  { id: 'plugins', label: 'Plugins' },
  { id: 'about', label: 'About' },
];

const SPONSOR_CATEGORIES = [
  { id: 'music_offtopic', label: 'Non-music' },
  { id: 'sponsor', label: 'Sponsor' },
  { id: 'intro', label: 'Intro' },
  { id: 'outro', label: 'Outro' },
  { id: 'interaction', label: 'Reminders' },
  { id: 'selfpromo', label: 'Self-promo' },
];

const BRAGI_GITHUB_URL = 'https://github.com/d0tf/bragi';
const BRAGI_WEBSITE_URL = 'https://bragi.teamtom.club';

type GlobalVolumeShortcutAction = 'global_volume_up' | 'global_volume_down';
type ShortcutRecorderTarget = PlaybackShortcutAction | GlobalVolumeShortcutAction;

const GLOBAL_VOLUME_SHORTCUT_META: {
  action: GlobalVolumeShortcutAction;
  label: string;
  description: string;
}[] = [
  {
    action: 'global_volume_up',
    label: 'Global volume up',
    description: 'Increase volume from any app (requires Ctrl, Alt, Shift, or F1–F24).',
  },
  {
    action: 'global_volume_down',
    label: 'Global volume down',
    description: 'Decrease volume from any app (requires Ctrl, Alt, Shift, or F1–F24).',
  },
];

function isGlobalVolumeTarget(
  target: ShortcutRecorderTarget,
): target is GlobalVolumeShortcutAction {
  return target === 'global_volume_up' || target === 'global_volume_down';
}

const DEFAULT_AUDIO_CACHE: AudioCacheConfig = {
  enabled: true,
  max_size_mb: 512,
};

function BufferedNumberInput({
  value,
  min,
  max,
  integer = false,
  onCommit,
  ...rest
}: Omit<
  ComponentProps<typeof Input>,
  'value' | 'defaultValue' | 'onChange' | 'onFocus' | 'onBlur' | 'onKeyDown' | 'type'
> & {
  value: number;
  min: number;
  max: number;
  integer?: boolean;
  onCommit: (next: number) => void;
}) {
  const commit = (el: HTMLInputElement) => {
    const raw = el.value.trim();
    const parsed = raw === '' ? Number.NaN : Number(raw);
    if (!Number.isFinite(parsed)) {
      el.value = String(value);
      return;
    }
    const normalized = integer ? Math.round(parsed) : parsed;
    const clamped = Math.max(min, Math.min(max, normalized));
    el.value = String(clamped);
    if (clamped !== value) {
      onCommit(clamped);
    }
  };

  return (
    <Input
      key={value}
      type="number"
      min={min}
      max={max}
      defaultValue={String(value)}
      onBlur={(e) => commit(e.currentTarget)}
      onKeyDown={(e) => {
        if (e.key === 'Enter') {
          e.preventDefault();
          commit(e.currentTarget);
        } else if (e.key === 'Escape') {
          e.preventDefault();
          e.currentTarget.value = String(value);
        }
      }}
      {...rest}
    />
  );
}

function formatMb(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 MB';
  const mb = bytes / (1024 * 1024);
  return mb >= 100 ? `${Math.round(mb)} MB` : `${mb.toFixed(1)} MB`;
}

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
  const [shortcutNotice, setShortcutNotice] = useState<{
    tone: 'ember' | 'secondary';
    text: string;
  } | null>(null);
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

  const savedOutputDevice = config.general.audio_output_device?.trim() ?? '';
  const matchedOutputDevice =
    savedOutputDevice.length > 0
      ? (audioDevices.find((d) => d.name.trim() === savedOutputDevice) ??
        audioDevices.find(
          (d) => d.name.trim().toLowerCase() === savedOutputDevice.toLowerCase(),
        ))
      : undefined;
  const selectOutputValue = matchedOutputDevice ? matchedOutputDevice.name : savedOutputDevice;

  const toggleSponsorCategory = (cat: string) => {
    patch((d) => {
      const exists = d.sponsorblock.categories.includes(cat);
      d.sponsorblock.categories = exists
        ? d.sponsorblock.categories.filter((c) => c !== cat)
        : [...d.sponsorblock.categories, cat];
      return d;
    });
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
          {/* 1. Appearance */}
          <section id="settings-appearance" className="space-y-3 scroll-mt-6">
            <Heading level={3}>Appearance</Heading>
            <Card padding="none">
              <SettingRow
                title="Theme"
                description="Switch between Obsidian Dark and Pure Light."
                control={
                  <Select
                    aria-label="Theme"
                    value={config.appearance.theme}
                    onChange={(e) =>
                      patch((d) => {
                        d.appearance.theme = e.target.value as ThemeMode;
                        return d;
                      })
                    }
                  >
                    <option value="skald-dark">Obsidian Dark</option>
                    <option value="vellum-light">Pure Light</option>
                  </Select>
                }
              />

              <SettingRow
                title="Interface zoom"
                description="Scale the entire interface up or down."
                control={
                  <div className="inline-flex items-center h-9 p-1 gap-1 rounded-md bg-bg-raised bragi-inset-strong">
                    <button
                      type="button"
                      aria-label="Zoom out (Ctrl -)"
                      title="Zoom out (Ctrl -)"
                      disabled={uiZoom <= 0.8}
                      onClick={() => stepUiZoom(-0.1)}
                      className="bragi-pressable inline-flex items-center justify-center h-7 w-7 rounded-sm text-ink-secondary hover:bg-bg-hover hover:text-ink-primary disabled:opacity-40 disabled:pointer-events-none cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
                    >
                      <Minus size={13} strokeWidth={1.75} />
                    </button>
                    <button
                      type="button"
                      onClick={resetUiZoom}
                      title="Reset zoom to 100% (Ctrl 0)"
                      className="bragi-pressable inline-flex items-center justify-center h-7 min-w-[52px] px-2 rounded-sm hover:bg-bg-hover cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
                    >
                      <Mono tone="primary">{Math.round(uiZoom * 100)}%</Mono>
                    </button>
                    <button
                      type="button"
                      aria-label="Zoom in (Ctrl =)"
                      title="Zoom in (Ctrl =)"
                      disabled={uiZoom >= 1.5}
                      onClick={() => stepUiZoom(0.1)}
                      className="bragi-pressable inline-flex items-center justify-center h-7 w-7 rounded-sm text-ink-secondary hover:bg-bg-hover hover:text-ink-primary disabled:opacity-40 disabled:pointer-events-none cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
                    >
                      <Plus size={13} strokeWidth={1.75} />
                    </button>
                  </div>
                }
              />
            </Card>
          </section>

          {/* 2. Playback */}
          <section id="settings-playback" className="space-y-3 scroll-mt-6">
            <Heading level={3}>Playback</Heading>
            <Card padding="none">
              <SettingRow
                title="Resume last session"
                description="Restore your last track, timestamp, and queue ready to play when Bragi opens."
                control={
                  <Toggle
                    label="Resume last session"
                    checked={config.general.resume_last_session}
                    onChange={(v) =>
                      patch((d) => {
                        d.general.resume_last_session = v;
                        return d;
                      })
                    }
                  />
                }
              />

              <SettingRow
                title="Volume normalization"
                description="Balance loudness across tracks using YouTube's loudness metadata."
                control={
                  <Toggle
                    label="Volume normalization"
                    checked={Boolean(config.general.loudness_normalization)}
                    onChange={(v) =>
                      patch((d) => {
                        d.general.loudness_normalization = v;
                        return d;
                      })
                    }
                  />
                }
              />

              <SettingRow
                title="Precise volume"
                description="Adjust volume with the scroll wheel over the player bar."
                control={
                  <Toggle
                    label="Enable precise volume"
                    checked={config.precise_volume.enabled}
                    onChange={(v) =>
                      patch((d) => {
                        d.precise_volume.enabled = v;
                        return d;
                      })
                    }
                  />
                }
              />

              <SettingRow
                title="Volume step"
                description="Percent change applied per scroll tick or shortcut press."
                control={
                  <div className="flex items-center gap-2">
                    <BufferedNumberInput
                      aria-label="Volume step"
                      mono
                      min={0.5}
                      max={15}
                      step={0.5}
                      value={config.precise_volume.step_percent}
                      onCommit={(nextStep) =>
                        patch((d) => {
                          d.precise_volume.step_percent = nextStep;
                          return d;
                        })
                      }
                      className="w-20 text-right"
                    />
                    <Mono tone="muted">%</Mono>
                  </div>
                }
              />

              <SettingRow
                title="Perceptual volume curve"
                description="Gives finer steps at low volume for quiet listening."
                control={
                  <Toggle
                    label="Perceptual volume curve"
                    checked={config.precise_volume.exponential_curve}
                    onChange={(v) =>
                      patch((d) => {
                        d.precise_volume.exponential_curve = v;
                        return d;
                      })
                    }
                  />
                }
              />
            </Card>
          </section>

          {/* 3. Keyboard shortcuts */}
          <section id="settings-shortcuts" className="space-y-3 scroll-mt-6">
            <div className="flex items-center justify-between gap-4">
              <Heading level={3}>Keyboard shortcuts</Heading>
              <Button
                variant="ghost"
                size="sm"
                disabled={shortcutsAreDefault}
                onClick={resetShortcutsToDefaults}
              >
                Reset defaults
              </Button>
            </div>
            {shortcutNotice && (
              <Text
                size="xs"
                tone={shortcutNotice.tone}
                role="status"
                aria-live="polite"
                className="px-1"
              >
                {shortcutNotice.text}
              </Text>
            )}
            <Card padding="none">
              {PLAYBACK_SHORTCUT_META.map((meta) => {
                const binding = shortcuts[meta.action];
                const isRecording = recordingAction === meta.action;
                const hasBinding = binding.trim().length > 0;
                return (
                  <SettingRow
                    key={meta.action}
                    title={meta.label}
                    description={meta.description}
                    control={
                      <div className="flex items-center gap-1.5">
                        <button
                          type="button"
                          data-shortcut-capture={isRecording ? 'true' : undefined}
                          aria-label={
                            isRecording
                              ? `Recording shortcut for ${meta.label}. Press keys, Backspace to clear, or Escape to cancel.`
                              : `Change ${meta.label} shortcut (current: ${formatShortcutLabel(binding)})`
                          }
                          aria-pressed={isRecording}
                          onClick={() => {
                            setShortcutNotice(null);
                            setRecordingAction((cur) => (cur === meta.action ? null : meta.action));
                          }}
                          onBlur={() => {
                            setRecordingAction((cur) => (cur === meta.action ? null : cur));
                          }}
                          className={`bragi-pressable inline-flex items-center justify-center min-w-[104px] h-8 px-2.5 rounded-md cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent ${
                            isRecording
                              ? 'bg-accent-soft text-accent ring-1 ring-accent'
                              : 'bg-bg-raised hover:bg-bg-hover bragi-inset-strong'
                          }`}
                        >
                          {isRecording ? (
                            <Text
                              as="span"
                              size="xs"
                              tone="accent"
                              weight="medium"
                              className="animate-pulse"
                            >
                              Press keys...
                            </Text>
                          ) : (
                            <Kbd
                              className={
                                hasBinding ? 'text-ink-primary' : 'text-ink-muted opacity-70'
                              }
                            >
                              {formatShortcutLabel(binding)}
                            </Kbd>
                          )}
                        </button>
                        {hasBinding && (
                          <button
                            type="button"
                            aria-label={`Clear ${meta.label} shortcut`}
                            title="Clear shortcut"
                            onClick={() => clearShortcut(meta.action)}
                            className="bragi-pressable inline-flex items-center justify-center h-8 w-8 rounded-md text-ink-muted hover:bg-bg-hover hover:text-ink-primary cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
                          >
                            <X size={14} strokeWidth={1.75} />
                          </button>
                        )}
                      </div>
                    }
                  />
                );
              })}
            </Card>

            <Card padding="none">
              {GLOBAL_VOLUME_SHORTCUT_META.map((meta) => {
                const binding = config.precise_volume[meta.action];
                const isRecording = recordingAction === meta.action;
                const hasBinding = binding.trim().length > 0;
                return (
                  <SettingRow
                    key={meta.action}
                    title={meta.label}
                    description={meta.description}
                    control={
                      <div className="flex items-center gap-1.5">
                        <button
                          type="button"
                          data-shortcut-capture={isRecording ? 'true' : undefined}
                          aria-label={
                            isRecording
                              ? `Recording shortcut for ${meta.label}. Press keys, Backspace to clear, or Escape to cancel.`
                              : `Change ${meta.label} shortcut (current: ${formatShortcutLabel(binding)})`
                          }
                          aria-pressed={isRecording}
                          onClick={() => {
                            setShortcutNotice(null);
                            setRecordingAction((cur) => (cur === meta.action ? null : meta.action));
                          }}
                          onBlur={() => {
                            setRecordingAction((cur) => (cur === meta.action ? null : cur));
                          }}
                          className={`bragi-pressable inline-flex items-center justify-center min-w-[104px] h-8 px-2.5 rounded-md cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent ${
                            isRecording
                              ? 'bg-accent-soft text-accent ring-1 ring-accent'
                              : 'bg-bg-raised hover:bg-bg-hover bragi-inset-strong'
                          }`}
                        >
                          {isRecording ? (
                            <Text
                              as="span"
                              size="xs"
                              tone="accent"
                              weight="medium"
                              className="animate-pulse"
                            >
                              Press keys...
                            </Text>
                          ) : (
                            <Kbd
                              className={
                                hasBinding ? 'text-ink-primary' : 'text-ink-muted opacity-70'
                              }
                            >
                              {formatShortcutLabel(binding)}
                            </Kbd>
                          )}
                        </button>
                        {hasBinding && (
                          <button
                            type="button"
                            aria-label={`Clear ${meta.label} shortcut`}
                            title="Clear shortcut"
                            onClick={() => clearShortcut(meta.action)}
                            className="bragi-pressable inline-flex items-center justify-center h-8 w-8 rounded-md text-ink-muted hover:bg-bg-hover hover:text-ink-primary cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
                          >
                            <X size={14} strokeWidth={1.75} />
                          </button>
                        )}
                      </div>
                    }
                  />
                );
              })}
            </Card>
          </section>

          {/* 4. Audio quality */}
          <section id="settings-quality" className="space-y-4 scroll-mt-6">
            <Heading level={3}>Audio quality</Heading>
            <Card padding="none">
              <SettingRow
                title="Output device"
                description="Choose a specific speaker, headset, or DAC, or follow Windows default."
                control={
                  <div className="flex items-center gap-2">
                    <Select
                      aria-label="Output device"
                      className="max-w-[260px] truncate"
                      value={selectOutputValue}
                      onChange={(e) =>
                        patch((d) => {
                          const nextVal = e.target.value.trim();
                          d.general.audio_output_device = nextVal.length > 0 ? nextVal : null;
                          return d;
                        })
                      }
                    >
                      <option value="">System default</option>
                      {audioDevices.map((device) => (
                        <option key={device.name} value={device.name}>
                          {device.is_default ? `${device.name} (Default)` : device.name}
                        </option>
                      ))}
                      {savedOutputDevice.length > 0 && !matchedOutputDevice && (
                        <option value={savedOutputDevice}>
                          {savedOutputDevice} (Disconnected)
                        </option>
                      )}
                    </Select>
                    <Button
                      variant="secondary"
                      size="sm"
                      loading={refreshingDevices}
                      onClick={() => void handleRefreshAudioDevices()}
                    >
                      Refresh
                    </Button>
                  </div>
                }
              />

              <SettingRow
                title="Preferred stream quality"
                description="Target audio bitrate; also switchable live from the player bar."
                control={
                  <Select
                    aria-label="Preferred stream quality"
                    value={config.quality_changer.preference}
                    onChange={(e) =>
                      patch((d) => {
                        d.quality_changer.preference = e.target.value as QualityPreference;
                        return d;
                      })
                    }
                  >
                    <option value="auto">Auto (best)</option>
                    <option value="best">Best available</option>
                    <option value="high">High (160 kbps)</option>
                    <option value="medium">Medium (128 kbps)</option>
                    <option value="low">Data saver</option>
                  </Select>
                }
              />

              <SettingRow
                title="Preferred codec"
                description="Choose Opus (48 kHz) or AAC (44.1 kHz)."
                control={
                  <Select
                    aria-label="Preferred codec"
                    value={config.quality_changer.codec_preference}
                    onChange={(e) =>
                      patch((d) => {
                        d.quality_changer.codec_preference = e.target.value as CodecPreference;
                        return d;
                      })
                    }
                  >
                    <option value="auto">Auto</option>
                    <option value="opus">Opus</option>
                    <option value="aac">AAC</option>
                  </Select>
                }
              />
            </Card>

            {/* Offline audio cache */}
            <Card padding="none">
              <SettingRow
                title="Offline audio cache"
                description="Cache played songs locally for instant replay and offline playback."
                control={
                  <Toggle
                    label="Offline audio cache"
                    checked={audioCache.enabled}
                    onChange={(v) =>
                      patch((d) => {
                        d.audio_cache = {
                          ...(d.audio_cache ?? DEFAULT_AUDIO_CACHE),
                          enabled: v,
                        };
                        return d;
                      })
                    }
                  />
                }
              />

              <SettingRow
                title="Cache size limit"
                description="Maximum disk space used for cached tracks; oldest songs are evicted automatically."
                control={
                  <Select
                    aria-label="Cache size limit"
                    disabled={!audioCache.enabled}
                    value={String(audioCache.max_size_mb)}
                    onChange={(e) => void handleCacheLimitChange(Number(e.target.value))}
                  >
                    <option value="128">128 MB</option>
                    <option value="256">256 MB</option>
                    <option value="512">512 MB</option>
                    <option value="1024">1 GB</option>
                    <option value="2048">2 GB</option>
                    <option value="4096">4 GB</option>
                  </Select>
                }
              />

              <SettingRow
                title="Cached storage"
                description="Locally cached audio stored on this device."
                control={
                  <div className="flex items-center gap-3">
                    <Mono tone="secondary">
                      {cacheStats
                        ? `${formatMb(cacheStats.total_bytes)} / ${Math.round(cacheStats.max_bytes / 1048576)} MB · ${cacheStats.entry_count} ${cacheStats.entry_count === 1 ? 'track' : 'tracks'}`
                        : `0 MB / ${audioCache.max_size_mb} MB · 0 tracks`}
                    </Mono>
                    <Button
                      variant="secondary"
                      size="sm"
                      disabled={clearingCache || !cacheStats || cacheStats.entry_count === 0}
                      onClick={() => void handleClearCache()}
                    >
                      Clear cache
                    </Button>
                  </div>
                }
              />
            </Card>
          </section>

          {/* 4. Windows */}
          <section id="settings-windows" className="space-y-3 scroll-mt-6">
            <Heading level={3}>Windows</Heading>
            <Card padding="none">
              <SettingRow
                title="Close to system tray"
                description="Keep music playing when you close the window."
                control={
                  <Toggle
                    label="Close to system tray"
                    checked={config.general.close_to_tray}
                    onChange={(v) =>
                      patch((d) => {
                        d.general.close_to_tray = v;
                        return d;
                      })
                    }
                  />
                }
              />

              <SettingRow
                title="Minimize to system tray"
                description="Hide the taskbar button when you minimize Bragi."
                control={
                  <Toggle
                    label="Minimize to system tray"
                    checked={config.general.minimize_to_tray}
                    onChange={(v) =>
                      patch((d) => {
                        d.general.minimize_to_tray = v;
                        return d;
                      })
                    }
                  />
                }
              />

              <SettingRow
                title="Ultra-low-RAM tray mode"
                description="Unload the UI process when sent to the tray to minimize memory usage while music keeps playing. Re-opening takes a brief moment."
                control={
                  <Toggle
                    label="Ultra-low-RAM tray mode"
                    checked={Boolean(config.general.unload_webview_in_tray)}
                    onChange={(v) =>
                      patch((d) => {
                        d.general.unload_webview_in_tray = v;
                        return d;
                      })
                    }
                  />
                }
              />

              <SettingRow
                title="Start at Windows login"
                description="Launch Bragi automatically when you sign in to Windows."
                control={
                  <Toggle
                    label="Start at Windows login"
                    checked={config.general.start_at_login}
                    onChange={(v) =>
                      patch((d) => {
                        d.general.start_at_login = v;
                        return d;
                      })
                    }
                  />
                }
              />
            </Card>
          </section>

          {/* 5. Plugins */}
          <section id="settings-plugins" className="space-y-4 scroll-mt-6">
            <Heading level={3}>Plugins</Heading>

            {/* Lyrics */}
            <Card padding="none">
              <SettingRow
                title="Synced lyrics"
                description="Show synchronized lyrics in the full-stage lyrics view."
                control={
                  <Toggle
                    label="Enable synced lyrics"
                    checked={config.synced_lyrics.enabled}
                    onChange={(v) =>
                      patch((d) => {
                        d.synced_lyrics.enabled = v;
                        return d;
                      })
                    }
                  />
                }
              />

              <SettingRow
                title="Primary lyrics source"
                description="Falls back to the second source automatically when a track is missing."
                control={
                  <Select
                    aria-label="Primary lyrics source"
                    value={config.synced_lyrics.preferred_provider}
                    onChange={(e) =>
                      patch((d) => {
                        d.synced_lyrics.preferred_provider = e.target.value as LyricsProviderId;
                        return d;
                      })
                    }
                  >
                    <option value="lrclib">LRCLIB</option>
                    <option value="ytmusic">YouTube Music</option>
                  </Select>
                }
              />

              <SettingRow
                title="Show line timestamps"
                description="Display timestamps next to each synchronized lyric line."
                control={
                  <Toggle
                    label="Show line timestamps"
                    checked={config.synced_lyrics.show_time_codes}
                    onChange={(v) =>
                      patch((d) => {
                        d.synced_lyrics.show_time_codes = v;
                        return d;
                      })
                    }
                  />
                }
              />
            </Card>

            {/* SponsorBlock */}
            <Card padding="none">
              <SettingRow
                title="SponsorBlock"
                description="Skip non-music intros, outros, and sponsor segments automatically."
                control={
                  <Toggle
                    label="Enable SponsorBlock"
                    checked={config.sponsorblock.enabled}
                    onChange={(v) =>
                      patch((d) => {
                        d.sponsorblock.enabled = v;
                        return d;
                      })
                    }
                  />
                }
              />

              <SettingRow
                title="Skip categories"
                description="Choose which segments SponsorBlock jumps past."
                control={
                  <div className="flex flex-wrap justify-end gap-2 max-w-md">
                    {SPONSOR_CATEGORIES.map((c) => (
                      <Chip
                        key={c.id}
                        selected={config.sponsorblock.categories.includes(c.id)}
                        onClick={() => toggleSponsorCategory(c.id)}
                      >
                        {c.label}
                      </Chip>
                    ))}
                  </div>
                }
              />

              <SettingRow
                title="Show undo toast"
                description="Offer a brief undo button after skipping a segment."
                control={
                  <Toggle
                    label="Show undo toast"
                    checked={config.sponsorblock.show_skip_toast}
                    onChange={(v) =>
                      patch((d) => {
                        d.sponsorblock.show_skip_toast = v;
                        return d;
                      })
                    }
                  />
                }
              />
            </Card>

            {/* Discord Rich Presence */}
            <Card padding="none">
              <SettingRow
                title="Discord Rich Presence"
                description="Show what you are listening to on your Discord profile."
                control={
                  <Toggle
                    label="Enable Discord Rich Presence"
                    checked={config.discord.enabled}
                    onChange={(v) =>
                      patch((d) => {
                        d.discord.enabled = v;
                        return d;
                      })
                    }
                  />
                }
              />

              <SettingRow
                title="Status display text"
                description="Choose what appears in your Discord member list status."
                control={
                  <Select
                    aria-label="Status display text"
                    value={config.discord.status_display_type}
                    onChange={(e) =>
                      patch((d) => {
                        d.discord.status_display_type = e.target.value as DiscordStatusDisplay;
                        return d;
                      })
                    }
                  >
                    <option value="title">Song title</option>
                    <option value="artist">Artist</option>
                    <option value="app">Bragi</option>
                  </Select>
                }
              />

              <SettingRow
                title="Hide time remaining"
                description="Remove the elapsed and remaining timer from Discord."
                control={
                  <Toggle
                    label="Hide time remaining"
                    checked={config.discord.hide_duration_left}
                    onChange={(v) =>
                      patch((d) => {
                        d.discord.hide_duration_left = v;
                        return d;
                      })
                    }
                  />
                }
              />

              <SettingRow
                title="Show listen button"
                description="Include a Listen on Bragi link button on your activity (visible to others viewing your profile)."
                control={
                  <Toggle
                    label="Show listen button"
                    checked={config.discord.show_listen_button}
                    onChange={(v) =>
                      patch((d) => {
                        d.discord.show_listen_button = v;
                        return d;
                      })
                    }
                  />
                }
              />

              <SettingRow
                title="Clear when paused"
                description="Remove your Discord activity after music stays paused."
                control={
                  <div className="flex items-center gap-3">
                    <div className="flex items-center gap-1.5">
                      <BufferedNumberInput
                        aria-label="Pause timeout minutes"
                        mono
                        min={1}
                        max={120}
                        step={1}
                        integer
                        disabled={!config.discord.activity_timeout_enabled}
                        value={Math.max(
                          1,
                          Math.round(config.discord.clear_on_pause_timeout_secs / 60),
                        )}
                        onCommit={(mins) =>
                          patch((d) => {
                            d.discord.clear_on_pause_timeout_secs = mins * 60;
                            return d;
                          })
                        }
                        className="w-16 text-right"
                      />
                      <Mono tone="muted">min</Mono>
                    </div>
                    <Toggle
                      label="Clear when paused"
                      checked={config.discord.activity_timeout_enabled}
                      onChange={(v) =>
                        patch((d) => {
                          d.discord.activity_timeout_enabled = v;
                          return d;
                        })
                      }
                    />
                  </div>
                }
              />
            </Card>
          </section>

          {/* 6. About */}
          <section id="settings-about" className="space-y-3 scroll-mt-6">
            <Heading level={3}>About</Heading>
            <Card padding="none">
              <SettingRow
                title="Bragi"
                description="Desktop YouTube Music client with built-in privacy protection."
                control={<Mono tone="secondary">v{APP_VERSION}</Mono>}
              />
              <SettingRow
                title="Updates"
                description={
                  updateStatus === 'checking'
                    ? 'Checking GitHub Releases for updates...'
                    : updateStatus === 'available' && availableUpdate?.version
                      ? `Version v${availableUpdate.version} is available and verified.`
                      : updateStatus === 'downloading'
                        ? updateProgress?.total && updateProgress.total > 0
                          ? `Downloading update (${Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))}%)...`
                          : 'Downloading and installing update...'
                        : updateStatus === 'up-to-date'
                          ? 'Bragi is up to date.'
                          : updateStatus === 'error' && updateError
                            ? updateError
                            : 'Signed automatic updates via GitHub Releases.'
                }
                control={
                  <div className="flex items-center gap-2">
                    {updateStatus === 'available' && availableUpdate?.version ? (
                      <>
                        <Button
                          variant="primary"
                          size="sm"
                          onClick={() => void installAppUpdate()}
                        >
                          <Download size={14} strokeWidth={1.75} />
                          Install v{availableUpdate.version}
                        </Button>
                        <Button
                          variant="secondary"
                          size="sm"
                          onClick={() => void checkForAppUpdate()}
                        >
                          Recheck
                        </Button>
                      </>
                    ) : (
                      <Button
                        variant="secondary"
                        size="sm"
                        disabled={updateStatus === 'checking' || updateStatus === 'downloading'}
                        onClick={() => void checkForAppUpdate()}
                      >
                        <RefreshCw
                          size={14}
                          strokeWidth={1.75}
                          className={
                            updateStatus === 'checking' || updateStatus === 'downloading'
                              ? 'animate-spin'
                              : ''
                          }
                        />
                        {updateStatus === 'checking'
                          ? 'Checking...'
                          : updateStatus === 'downloading'
                            ? 'Installing...'
                            : 'Check for updates'}
                      </Button>
                    )}
                  </div>
                }
              />
              <SettingRow
                title="Support Bragi"
                description="Open source on GitHub — star the repository to support development."
                control={
                  <div className="flex items-center gap-2">
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() => void openUrl(BRAGI_WEBSITE_URL).catch(() => {})}
                    >
                      <Globe size={14} strokeWidth={1.75} />
                      Website
                    </Button>
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() => void openUrl(BRAGI_GITHUB_URL).catch(() => {})}
                    >
                      <Star size={14} strokeWidth={1.75} />
                      Star on GitHub
                    </Button>
                  </div>
                }
              />
              <SettingRow
                title="Keyboard shortcuts"
                description="Reserved app shortcuts for search, settings, sidebar, and zoom."
                control={
                  <div className="flex flex-wrap justify-end gap-2">
                    <Kbd>Ctrl K</Kbd>
                    <Kbd>Ctrl ,</Kbd>
                    <Kbd>Ctrl B</Kbd>
                    <Kbd>Ctrl =</Kbd>
                    <Kbd>Ctrl -</Kbd>
                    <Kbd>Ctrl 0</Kbd>
                  </div>
                }
              />
            </Card>
          </section>
        </div>
      </div>
    </div>
  );
}
