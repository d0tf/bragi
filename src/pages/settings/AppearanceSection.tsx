import { Minus, Plus } from 'lucide-react';
import { Card, Heading, Mono, Select, SettingRow } from '@/components/ui';
import type { ThemeMode } from '@/types/bragi';
import type { SettingsPatchFn } from './types';

export interface AppearanceSectionProps {
  theme: ThemeMode;
  uiZoom: number;
  stepUiZoom: (delta: number) => void;
  resetUiZoom: () => void;
  patch: SettingsPatchFn;
}

export function AppearanceSection({
  theme,
  uiZoom,
  stepUiZoom,
  resetUiZoom,
  patch,
}: AppearanceSectionProps) {
  return (
    <section id="settings-appearance" className="space-y-3 scroll-mt-6">
      <Heading level={3}>Appearance</Heading>
      <Card padding="none">
        <SettingRow
          title="Theme"
          description="Switch between Obsidian Dark and Pure Light."
          control={
            <Select
              aria-label="Theme"
              value={theme}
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
  );
}
