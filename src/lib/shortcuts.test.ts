import { describe, expect, it } from 'vitest';
import {
  DEFAULT_PLAYBACK_SHORTCUTS,
  PLAYBACK_SHORTCUT_META,
  RESERVED_APP_SHORTCUTS,
  findShortcutConflict,
  formatShortcutLabel,
  isEditableEventTarget,
  isReservedShortcut,
  isShortcutCaptureActive,
  isValidGlobalShortcut,
  keyboardEventToShortcut,
  matchesShortcut,
  normalizeShortcut,
  shouldSuppressBrowserShortcut,
  type ShortcutKeyEvent,
} from './shortcuts';

function makeKeyEvent(overrides: Partial<ShortcutKeyEvent> = {}): ShortcutKeyEvent {
  return {
    key: '',
    code: '',
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    shiftKey: false,
    ...overrides,
  };
}

describe('shortcuts', () => {
  describe('defaults & metadata', () => {
    it('defines metadata for all 10 playback shortcut actions', () => {
      const actions = PLAYBACK_SHORTCUT_META.map((m) => m.action);
      expect(actions).toHaveLength(10);
      expect(new Set(actions)).toEqual(new Set(Object.keys(DEFAULT_PLAYBACK_SHORTCUTS)));
    });

    it('has zero collisions between default playback shortcuts and reserved shortcuts', () => {
      for (const [action, binding] of Object.entries(DEFAULT_PLAYBACK_SHORTCUTS)) {
        const normalized = normalizeShortcut(binding);
        expect(RESERVED_APP_SHORTCUTS.has(normalized), `${action} (${normalized})`).toBe(false);
        expect(isReservedShortcut(normalized), `${action} (${normalized})`).toBe(false);
        expect(
          findShortcutConflict(
            DEFAULT_PLAYBACK_SHORTCUTS,
            action as keyof typeof DEFAULT_PLAYBACK_SHORTCUTS,
            binding,
          ),
        ).toBeNull();
      }
    });
  });

  describe('normalizeShortcut', () => {
    it('orders modifiers canonically as Ctrl+Alt+Shift+<Key>', () => {
      expect(normalizeShortcut('shift+control+alt+m')).toBe('Ctrl+Alt+Shift+M');
      expect(normalizeShortcut('Alt+Ctrl+arrowright')).toBe('Ctrl+Alt+ArrowRight');
      expect(normalizeShortcut('shift+ArrowLeft')).toBe('Shift+ArrowLeft');
    });

    it('normalizes space, single letters, arrows, and function keys', () => {
      expect(normalizeShortcut(' ')).toBe('Space');
      expect(normalizeShortcut('space')).toBe('Space');
      expect(normalizeShortcut('m')).toBe('M');
      expect(normalizeShortcut('f8')).toBe('F8');
      expect(normalizeShortcut('arrowdown')).toBe('ArrowDown');
      expect(normalizeShortcut('Ctrl++')).toBe('Ctrl+=');
    });

    it('returns empty string for empty, whitespace, or modifier-only inputs', () => {
      expect(normalizeShortcut('')).toBe('');
      expect(normalizeShortcut('   ')).toBe('');
      expect(normalizeShortcut('Ctrl+Shift')).toBe('');
    });
  });

  describe('keyboardEventToShortcut & matchesShortcut', () => {
    it('ignores bare modifier keypresses', () => {
      expect(keyboardEventToShortcut(makeKeyEvent({ key: 'Control', code: 'ControlLeft', ctrlKey: true }))).toBeNull();
      expect(keyboardEventToShortcut(makeKeyEvent({ key: 'Shift', code: 'ShiftLeft', shiftKey: true }))).toBeNull();
      expect(keyboardEventToShortcut(makeKeyEvent({ key: 'Alt', code: 'AltLeft', altKey: true }))).toBeNull();
      expect(keyboardEventToShortcut(makeKeyEvent({ key: 'Meta', code: 'MetaLeft', metaKey: true }))).toBeNull();
    });

    it('formats Space, letters, digits, arrows, and modifiers accurately', () => {
      expect(keyboardEventToShortcut(makeKeyEvent({ key: ' ', code: 'Space' }))).toBe('Space');
      expect(keyboardEventToShortcut(makeKeyEvent({ key: 'm', code: 'KeyM' }))).toBe('M');
      expect(
        keyboardEventToShortcut(
          makeKeyEvent({ key: 'ArrowRight', code: 'ArrowRight', shiftKey: true }),
        ),
      ).toBe('Shift+ArrowRight');
      expect(
        keyboardEventToShortcut(makeKeyEvent({ key: 'ArrowLeft', code: 'ArrowLeft' })),
      ).toBe('ArrowLeft');
      expect(
        keyboardEventToShortcut(makeKeyEvent({ key: 'k', code: 'KeyK', metaKey: true })),
      ).toBe('Ctrl+K');
      expect(
        keyboardEventToShortcut(makeKeyEvent({ key: '1', code: 'Digit1', altKey: true })),
      ).toBe('Alt+1');
    });

    it('matches exact combinations and distinguishes Shift+ArrowRight from bare ArrowRight', () => {
      const shiftRight = makeKeyEvent({ key: 'ArrowRight', code: 'ArrowRight', shiftKey: true });
      const bareRight = makeKeyEvent({ key: 'ArrowRight', code: 'ArrowRight' });
      const bareLeft = makeKeyEvent({ key: 'ArrowLeft', code: 'ArrowLeft' });
      const space = makeKeyEvent({ key: ' ', code: 'Space' });
      const muteKey = makeKeyEvent({ key: 'm', code: 'KeyM' });

      expect(matchesShortcut(space, 'Space')).toBe(true);
      expect(matchesShortcut(muteKey, 'M')).toBe(true);
      expect(matchesShortcut(shiftRight, 'Shift+ArrowRight')).toBe(true);
      expect(matchesShortcut(shiftRight, 'ArrowRight')).toBe(false);
      expect(matchesShortcut(bareRight, 'ArrowRight')).toBe(true);
      expect(matchesShortcut(bareRight, 'Shift+ArrowRight')).toBe(false);
      expect(matchesShortcut(bareLeft, 'ArrowLeft')).toBe(true);
      expect(matchesShortcut(bareLeft, '')).toBe(false);
    });
  });

  describe('findShortcutConflict', () => {
    it('detects reserved app-chrome shortcuts', () => {
      expect(findShortcutConflict(DEFAULT_PLAYBACK_SHORTCUTS, 'play_pause', 'Ctrl+K')).toEqual({
        kind: 'reserved',
      });
      expect(
        findShortcutConflict(DEFAULT_PLAYBACK_SHORTCUTS, 'prev_track', 'Alt+ArrowLeft'),
      ).toEqual({ kind: 'reserved' });
      expect(findShortcutConflict(DEFAULT_PLAYBACK_SHORTCUTS, 'toggle_lyrics', 'Escape')).toEqual({
        kind: 'reserved',
      });
      expect(isReservedShortcut('Ctrl+Shift+=')).toBe(true);
    });

    it('detects browser-suppressed combos as reserved while allowing valid custom playback shortcuts', () => {
      const browserReserved = [
        'Ctrl+F',
        'Ctrl+S',
        'Ctrl+P',
        'Ctrl+G',
        'Ctrl+W',
        'Ctrl+Shift+I',
        'Ctrl+Shift+J',
        'Ctrl+Shift+C',
        'Ctrl+Shift+M',
        'Ctrl+Shift+Delete',
        'Alt+D',
        'F3',
        'F5',
        'F7',
        'F12',
      ];
      for (const combo of browserReserved) {
        expect(isReservedShortcut(normalizeShortcut(combo)), combo).toBe(true);
        expect(findShortcutConflict(DEFAULT_PLAYBACK_SHORTCUTS, 'play_pause', combo), combo).toEqual({
          kind: 'reserved',
        });
      }

      const allowed = ['Shift+ArrowRight', 'Ctrl+ArrowRight', 'Ctrl+Alt+P', 'F8', 'Space'];
      for (const combo of allowed) {
        expect(isReservedShortcut(normalizeShortcut(combo)), combo).toBe(false);
      }

      expect(findShortcutConflict(DEFAULT_PLAYBACK_SHORTCUTS, 'play_pause', 'Space')).toBeNull();
      expect(findShortcutConflict(DEFAULT_PLAYBACK_SHORTCUTS, 'next_track', 'Shift+ArrowRight')).toBeNull();
      expect(findShortcutConflict(DEFAULT_PLAYBACK_SHORTCUTS, 'play_pause', 'Ctrl+ArrowRight')).toBeNull();
      expect(findShortcutConflict(DEFAULT_PLAYBACK_SHORTCUTS, 'play_pause', 'Ctrl+Alt+P')).toBeNull();
      expect(findShortcutConflict(DEFAULT_PLAYBACK_SHORTCUTS, 'play_pause', 'F8')).toBeNull();
    });

    it('detects duplicate bindings against other playback actions but ignores self', () => {
      expect(findShortcutConflict(DEFAULT_PLAYBACK_SHORTCUTS, 'toggle_lyrics', 'M')).toEqual({
        kind: 'action',
        action: 'toggle_mute',
      });
      expect(findShortcutConflict(DEFAULT_PLAYBACK_SHORTCUTS, 'toggle_mute', 'M')).toBeNull();
      expect(findShortcutConflict(DEFAULT_PLAYBACK_SHORTCUTS, 'toggle_mute', '')).toBeNull();
    });
  });

  describe('formatShortcutLabel', () => {
    it('formats arrows, modifiers, and unassigned combos for Kbd display', () => {
      expect(formatShortcutLabel('Shift+ArrowRight')).toBe('Shift + →');
      expect(formatShortcutLabel('ArrowLeft')).toBe('←');
      expect(formatShortcutLabel('Ctrl+Alt+ArrowUp')).toBe('Ctrl + Alt + ↑');
      expect(formatShortcutLabel('Space')).toBe('Space');
      expect(formatShortcutLabel('')).toBe('Unassigned');
      expect(formatShortcutLabel('   ')).toBe('Unassigned');
    });
  });

  describe('isValidGlobalShortcut', () => {
    it('requires a modifier key or function key for system-wide global hotkeys', () => {
      expect(isValidGlobalShortcut('Ctrl+Alt+ArrowUp')).toBe(true);
      expect(isValidGlobalShortcut('Ctrl+Alt+ArrowDown')).toBe(true);
      expect(isValidGlobalShortcut('Alt+F9')).toBe(true);
      expect(isValidGlobalShortcut('Shift+M')).toBe(true);
      expect(isValidGlobalShortcut('F8')).toBe(true);
      expect(isValidGlobalShortcut('F12')).toBe(true);

      expect(isValidGlobalShortcut('')).toBe(false);
      expect(isValidGlobalShortcut('   ')).toBe(false);
      expect(isValidGlobalShortcut('A')).toBe(false);
      expect(isValidGlobalShortcut('Space')).toBe(false);
      expect(isValidGlobalShortcut('ArrowUp')).toBe(false);
      expect(isValidGlobalShortcut('Escape')).toBe(false);
    });
  });

  describe('isEditableEventTarget', () => {
    it('returns true for form inputs, contenteditable, and shortcut recorders', () => {
      expect(isEditableEventTarget({ tagName: 'INPUT' } as unknown as EventTarget)).toBe(true);
      expect(isEditableEventTarget({ tagName: 'textarea' } as unknown as EventTarget)).toBe(true);
      expect(isEditableEventTarget({ tagName: 'SELECT' } as unknown as EventTarget)).toBe(true);
      expect(
        isEditableEventTarget({ tagName: 'DIV', isContentEditable: true } as unknown as EventTarget),
      ).toBe(true);
      expect(
        isEditableEventTarget({
          tagName: 'BUTTON',
          closest: (sel: string) => (sel.includes('data-shortcut-capture') ? ({} as Element) : null),
        } as unknown as EventTarget),
      ).toBe(true);
      expect(
        isEditableEventTarget({
          tagName: 'BUTTON',
          isContentEditable: false,
          closest: () => null,
        } as unknown as EventTarget),
      ).toBe(false);
      expect(isEditableEventTarget(null)).toBe(false);
    });
  });

  describe('isShortcutCaptureActive', () => {
    it('returns true when a shortcut capture button is present and false otherwise', () => {
      const activeDoc = {
        querySelector: (selector: string) =>
          selector === '[data-shortcut-capture="true"]' ? ({} as Element) : null,
      };
      const inactiveDoc = {
        querySelector: () => null,
      };

      expect(isShortcutCaptureActive(activeDoc)).toBe(true);
      expect(isShortcutCaptureActive(inactiveDoc)).toBe(false);
      expect(isShortcutCaptureActive(null)).toBe(false);
    });
  });

  describe('shouldSuppressBrowserShortcut', () => {
    it('blocks WebView2 browser chrome shortcuts including Ctrl+F, F3, F5, F7, Alt+D, and prod DevTools/reload', () => {
      const alwaysBlocked: ShortcutKeyEvent[] = [
        makeKeyEvent({ key: 'f', code: 'KeyF', ctrlKey: true }),
        makeKeyEvent({ key: 'F', code: 'KeyF', ctrlKey: true, shiftKey: true }),
        makeKeyEvent({ key: 'g', code: 'KeyG', ctrlKey: true }),
        makeKeyEvent({ key: 'h', code: 'KeyH', ctrlKey: true }),
        makeKeyEvent({ key: 'j', code: 'KeyJ', ctrlKey: true }),
        makeKeyEvent({ key: 'l', code: 'KeyL', ctrlKey: true }),
        makeKeyEvent({ key: 'e', code: 'KeyE', ctrlKey: true }),
        makeKeyEvent({ key: 'n', code: 'KeyN', ctrlKey: true }),
        makeKeyEvent({ key: 'o', code: 'KeyO', ctrlKey: true }),
        makeKeyEvent({ key: 'p', code: 'KeyP', ctrlKey: true }),
        makeKeyEvent({ key: 's', code: 'KeyS', ctrlKey: true }),
        makeKeyEvent({ key: 't', code: 'KeyT', ctrlKey: true }),
        makeKeyEvent({ key: 'u', code: 'KeyU', ctrlKey: true }),
        makeKeyEvent({ key: 'w', code: 'KeyW', ctrlKey: true }),
        makeKeyEvent({ key: 'd', code: 'KeyD', altKey: true }),
        makeKeyEvent({ key: 'F1', code: 'F1' }),
        makeKeyEvent({ key: 'F3', code: 'F3' }),
        makeKeyEvent({ key: 'F5', code: 'F5' }),
        makeKeyEvent({ key: 'F6', code: 'F6' }),
        makeKeyEvent({ key: 'F7', code: 'F7' }),
        makeKeyEvent({ key: 'F11', code: 'F11' }),
      ];

      for (const ev of alwaysBlocked) {
        expect(shouldSuppressBrowserShortcut(ev, false)).toBe(true);
        expect(shouldSuppressBrowserShortcut(ev, true)).toBe(true);
      }

      const prodOnlyBlocked: ShortcutKeyEvent[] = [
        makeKeyEvent({ key: 'F12', code: 'F12' }),
        makeKeyEvent({ key: 'r', code: 'KeyR', ctrlKey: true }),
        makeKeyEvent({ key: 'I', code: 'KeyI', ctrlKey: true, shiftKey: true }),
        makeKeyEvent({ key: 'J', code: 'KeyJ', ctrlKey: true, shiftKey: true }),
        makeKeyEvent({ key: 'C', code: 'KeyC', ctrlKey: true, shiftKey: true }),
      ];

      for (const ev of prodOnlyBlocked) {
        expect(shouldSuppressBrowserShortcut(ev, false)).toBe(true);
        expect(shouldSuppressBrowserShortcut(ev, true)).toBe(false);
      }
    });

    it('preserves text editing, Bragi chrome shortcuts, and playback shortcuts', () => {
      const allowed: ShortcutKeyEvent[] = [
        makeKeyEvent({ key: 'c', code: 'KeyC', ctrlKey: true }),
        makeKeyEvent({ key: 'v', code: 'KeyV', ctrlKey: true }),
        makeKeyEvent({ key: 'x', code: 'KeyX', ctrlKey: true }),
        makeKeyEvent({ key: 'a', code: 'KeyA', ctrlKey: true }),
        makeKeyEvent({ key: 'z', code: 'KeyZ', ctrlKey: true }),
        makeKeyEvent({ key: 'y', code: 'KeyY', ctrlKey: true }),
        makeKeyEvent({ key: 'Z', code: 'KeyZ', ctrlKey: true, shiftKey: true }),
        makeKeyEvent({ key: 'k', code: 'KeyK', ctrlKey: true }),
        makeKeyEvent({ key: 'b', code: 'KeyB', ctrlKey: true }),
        makeKeyEvent({ key: ',', code: 'Comma', ctrlKey: true }),
        makeKeyEvent({ key: '=', code: 'Equal', ctrlKey: true }),
        makeKeyEvent({ key: '-', code: 'Minus', ctrlKey: true }),
        makeKeyEvent({ key: '0', code: 'Digit0', ctrlKey: true }),
        makeKeyEvent({ key: 'ArrowLeft', code: 'ArrowLeft', altKey: true }),
        makeKeyEvent({ key: 'ArrowRight', code: 'ArrowRight', ctrlKey: true }),
        makeKeyEvent({ key: ' ', code: 'Space' }),
      ];

      for (const ev of allowed) {
        expect(shouldSuppressBrowserShortcut(ev, false)).toBe(false);
      }
    });
  });
});
