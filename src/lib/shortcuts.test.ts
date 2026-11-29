import { describe, expect, it } from 'vitest';
import {
  DEFAULT_PLAYBACK_SHORTCUTS,
  PLAYBACK_SHORTCUT_META,
  RESERVED_APP_SHORTCUTS,
  findShortcutConflict,
  formatShortcutLabel,
  isEditableEventTarget,
  keyboardEventToShortcut,
  matchesShortcut,
  normalizeShortcut,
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

    it('has zero collisions between default playback shortcuts and reserved app shortcuts', () => {
      for (const [action, binding] of Object.entries(DEFAULT_PLAYBACK_SHORTCUTS)) {
        const normalized = normalizeShortcut(binding);
        expect(RESERVED_APP_SHORTCUTS.has(normalized), `${action} (${normalized})`).toBe(false);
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
});
