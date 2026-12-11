import type { PlaybackShortcutsConfig } from '@/types/bragi';

export type PlaybackShortcutAction = keyof PlaybackShortcutsConfig;

export interface ShortcutKeyEvent {
  key: string;
  code: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}

export const DEFAULT_PLAYBACK_SHORTCUTS: PlaybackShortcutsConfig = {
  play_pause: 'Space',
  next_track: 'Shift+ArrowRight',
  prev_track: 'Shift+ArrowLeft',
  seek_forward: 'ArrowRight',
  seek_backward: 'ArrowLeft',
  toggle_mute: 'M',
  toggle_lyrics: 'L',
  toggle_queue: 'Q',
  toggle_shuffle: 'S',
  cycle_repeat: 'R',
};

export const PLAYBACK_SHORTCUT_META: {
  action: PlaybackShortcutAction;
  label: string;
  description: string;
}[] = [
  {
    action: 'play_pause',
    label: 'Play / Pause',
    description: 'Toggle playback for the current track.',
  },
  {
    action: 'next_track',
    label: 'Next track',
    description: 'Skip forward to the next track in the queue.',
  },
  {
    action: 'prev_track',
    label: 'Previous track',
    description: 'Restart the current track or return to the previous one.',
  },
  {
    action: 'seek_forward',
    label: 'Seek forward 5s',
    description: 'Jump ahead 5 seconds in the current track.',
  },
  {
    action: 'seek_backward',
    label: 'Seek backward 5s',
    description: 'Rewind 5 seconds in the current track.',
  },
  {
    action: 'toggle_mute',
    label: 'Mute / Unmute',
    description: 'Silence or restore playback audio volume.',
  },
  {
    action: 'toggle_lyrics',
    label: 'Toggle lyrics stage',
    description: 'Open or close the full-stage lyrics and artwork view.',
  },
  {
    action: 'toggle_queue',
    label: 'Toggle queue drawer',
    description: 'Show or hide the Up Next playback queue.',
  },
  {
    action: 'toggle_shuffle',
    label: 'Toggle shuffle',
    description: 'Enable or disable shuffled queue playback.',
  },
  {
    action: 'cycle_repeat',
    label: 'Cycle repeat mode',
    description: 'Switch between repeat off, repeat all, and repeat one.',
  },
];

export const RESERVED_APP_SHORTCUTS = new Set([
  'Ctrl+K',
  'Ctrl+,',
  'Ctrl+B',
  'Ctrl+R',
  'Ctrl+0',
  'Ctrl+=',
  'Ctrl+Shift+=',
  'Ctrl+-',
  'Alt+ArrowLeft',
  'Alt+ArrowRight',
  'Escape',
]);

const MODIFIER_KEYS = new Set(['Control', 'Shift', 'Alt', 'Meta']);

const CODE_TO_KEY: Record<string, string> = {
  Space: 'Space',
  Comma: ',',
  Period: '.',
  Slash: '/',
  Semicolon: ';',
  Quote: "'",
  BracketLeft: '[',
  BracketRight: ']',
  Backslash: '\\',
  Backquote: '`',
  Minus: '-',
  Equal: '=',
  NumpadAdd: '=',
  NumpadSubtract: '-',
  ArrowLeft: 'ArrowLeft',
  ArrowRight: 'ArrowRight',
  ArrowUp: 'ArrowUp',
  ArrowDown: 'ArrowDown',
  Escape: 'Escape',
  Enter: 'Enter',
  NumpadEnter: 'Enter',
  Tab: 'Tab',
  Home: 'Home',
  End: 'End',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  Insert: 'Insert',
};

const KEY_ALIASES: Record<string, string> = {
  ' ': 'Space',
  space: 'Space',
  spacebar: 'Space',
  esc: 'Escape',
  escape: 'Escape',
  left: 'ArrowLeft',
  arrowleft: 'ArrowLeft',
  right: 'ArrowRight',
  arrowright: 'ArrowRight',
  up: 'ArrowUp',
  arrowup: 'ArrowUp',
  down: 'ArrowDown',
  arrowdown: 'ArrowDown',
  enter: 'Enter',
  return: 'Enter',
  tab: 'Tab',
  home: 'Home',
  end: 'End',
  pageup: 'PageUp',
  pagedown: 'PageDown',
  insert: 'Insert',
  '+': '=',
  plus: '=',
};

const DISPLAY_KEY_LABELS: Record<string, string> = {
  ArrowLeft: '←',
  ArrowRight: '→',
  ArrowUp: '↑',
  ArrowDown: '↓',
  Space: 'Space',
  Escape: 'Esc',
};

function normalizePrimaryKey(token: string): string {
  if (token === ' ') return 'Space';
  const trimmed = token.trim();
  if (!trimmed) return '';

  const lower = trimmed.toLowerCase();
  if (lower in KEY_ALIASES) {
    return KEY_ALIASES[lower];
  }

  if (/^f([1-9]|1[0-9]|2[0-4])$/i.test(trimmed)) {
    return trimmed.toUpperCase();
  }

  if (/^[a-z]$/i.test(trimmed)) {
    return trimmed.toUpperCase();
  }

  return trimmed;
}

function splitShortcutTokens(raw: string): string[] {
  const tokens: string[] = [];
  let current = '';
  for (let i = 0; i < raw.length; i += 1) {
    const ch = raw[i];
    if (ch === '+') {
      if (current.trim().length > 0) {
        tokens.push(current.trim());
        current = '';
      } else if (i === raw.length - 1 || raw.slice(i + 1).trim().length === 0) {
        // Trailing '+' represents the plus key itself (e.g. "Ctrl++").
        tokens.push('+');
        break;
      }
    } else {
      current += ch;
    }
  }
  if (current.trim().length > 0) {
    tokens.push(current.trim());
  } else if (raw === ' ') {
    tokens.push(' ');
  }
  return tokens;
}

export function normalizeShortcut(raw: string): string {
  if (!raw) return '';
  if (raw === ' ') return 'Space';
  if (!raw.trim()) return '';

  const tokens = splitShortcutTokens(raw);
  let ctrl = false;
  let alt = false;
  let shift = false;
  let primaryKey = '';

  for (const token of tokens) {
    const lower = token.toLowerCase();
    if (lower === 'ctrl' || lower === 'control' || lower === 'meta' || lower === 'cmd' || lower === 'command') {
      ctrl = true;
      continue;
    }
    if (lower === 'alt' || lower === 'option') {
      alt = true;
      continue;
    }
    if (lower === 'shift') {
      shift = true;
      continue;
    }
    primaryKey = normalizePrimaryKey(token);
  }

  if (!primaryKey) return '';

  const parts: string[] = [];
  if (ctrl) parts.push('Ctrl');
  if (alt) parts.push('Alt');
  if (shift) parts.push('Shift');
  parts.push(primaryKey);
  return parts.join('+');
}

export function formatShortcutLabel(combo: string): string {
  const normalized = normalizeShortcut(combo);
  if (!normalized) return 'Unassigned';

  const parts = splitShortcutTokens(normalized).map(
    (part) => DISPLAY_KEY_LABELS[part] ?? part,
  );
  return parts.join(' + ');
}

function extractPrimaryKeyFromEvent(e: ShortcutKeyEvent): string | null {
  if (MODIFIER_KEYS.has(e.key)) return null;

  const code = e.code || '';
  if (code in CODE_TO_KEY) {
    return CODE_TO_KEY[code];
  }

  const keyLetter = /^Key([A-Z])$/.exec(code);
  if (keyLetter) {
    return keyLetter[1];
  }

  const digitMatch = /^(?:Digit|Numpad)([0-9])$/.exec(code);
  if (digitMatch) {
    return digitMatch[1];
  }

  const fnMatch = /^F([1-9]|1[0-9]|2[0-4])$/.exec(code);
  if (fnMatch) {
    return `F${fnMatch[1]}`;
  }

  const normalizedKey = normalizePrimaryKey(e.key);
  if (!normalizedKey || MODIFIER_KEYS.has(normalizedKey)) return null;
  return normalizedKey;
}

export function keyboardEventToShortcut(e: ShortcutKeyEvent): string | null {
  const primary = extractPrimaryKeyFromEvent(e);
  if (!primary) return null;

  const parts: string[] = [];
  if (e.ctrlKey || e.metaKey) parts.push('Ctrl');
  if (e.altKey) parts.push('Alt');
  if (e.shiftKey) parts.push('Shift');
  parts.push(primary);
  return parts.join('+');
}

export function matchesShortcut(e: ShortcutKeyEvent, binding: string): boolean {
  if (!binding || !binding.trim()) return false;
  const expected = normalizeShortcut(binding);
  if (!expected) return false;
  const actual = keyboardEventToShortcut(e);
  return actual !== null && actual === expected;
}

export function isEditableEventTarget(target: EventTarget | null): boolean {
  if (!target || typeof target !== 'object') return false;
  const el = target as {
    tagName?: unknown;
    isContentEditable?: unknown;
    getAttribute?: (name: string) => string | null;
    closest?: (selector: string) => Element | null;
  };
  const tag = typeof el.tagName === 'string' ? el.tagName.toUpperCase() : '';
  if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') {
    return true;
  }
  if (el.isContentEditable === true) {
    return true;
  }
  if (typeof el.getAttribute === 'function') {
    const ce = el.getAttribute('contenteditable');
    if (ce === '' || ce === 'true') return true;
  }
  if (typeof el.closest === 'function') {
    if (el.closest('[contenteditable="true"], [data-shortcut-capture="true"]')) {
      return true;
    }
  }
  return false;
}

export function isShortcutCaptureActive(
  doc: Pick<Document, 'querySelector'> | null = typeof document !== 'undefined' ? document : null,
): boolean {
  return Boolean(doc?.querySelector('[data-shortcut-capture="true"]'));
}

export function findShortcutConflict(
  shortcuts: PlaybackShortcutsConfig,
  action: PlaybackShortcutAction,
  candidate: string,
): { kind: 'reserved' } | { kind: 'action'; action: PlaybackShortcutAction } | null {
  const normalized = normalizeShortcut(candidate);
  if (!normalized) return null;

  if (isReservedShortcut(normalized)) {
    return { kind: 'reserved' };
  }

  for (const key of Object.keys(shortcuts) as PlaybackShortcutAction[]) {
    if (key === action) continue;
    if (normalizeShortcut(shortcuts[key]) === normalized) {
      return { kind: 'action', action: key };
    }
  }

  return null;
}

export function resolvePlaybackShortcuts(
  shortcuts?: Partial<PlaybackShortcutsConfig> | null,
): PlaybackShortcutsConfig {
  if (!shortcuts) return { ...DEFAULT_PLAYBACK_SHORTCUTS };
  return {
    play_pause: shortcuts.play_pause ?? DEFAULT_PLAYBACK_SHORTCUTS.play_pause,
    next_track: shortcuts.next_track ?? DEFAULT_PLAYBACK_SHORTCUTS.next_track,
    prev_track: shortcuts.prev_track ?? DEFAULT_PLAYBACK_SHORTCUTS.prev_track,
    seek_forward: shortcuts.seek_forward ?? DEFAULT_PLAYBACK_SHORTCUTS.seek_forward,
    seek_backward: shortcuts.seek_backward ?? DEFAULT_PLAYBACK_SHORTCUTS.seek_backward,
    toggle_mute: shortcuts.toggle_mute ?? DEFAULT_PLAYBACK_SHORTCUTS.toggle_mute,
    toggle_lyrics: shortcuts.toggle_lyrics ?? DEFAULT_PLAYBACK_SHORTCUTS.toggle_lyrics,
    toggle_queue: shortcuts.toggle_queue ?? DEFAULT_PLAYBACK_SHORTCUTS.toggle_queue,
    toggle_shuffle: shortcuts.toggle_shuffle ?? DEFAULT_PLAYBACK_SHORTCUTS.toggle_shuffle,
    cycle_repeat: shortcuts.cycle_repeat ?? DEFAULT_PLAYBACK_SHORTCUTS.cycle_repeat,
  };
}

const SUPPRESSED_BROWSER_FUNCTION_KEYS = new Set(['F1', 'F3', 'F5', 'F6', 'F7', 'F11']);
const SUPPRESSED_BROWSER_CTRL_KEYS = new Set([
  'e', // browser search bar
  'f', // WebView2 Find-in-page bar
  'g', // Find next/previous
  'h', // browser History
  'j', // browser Downloads
  'l', // browser Address bar
  'n', // New browser window
  'o', // Open file dialog
  'p', // Print dialog
  's', // Save Page As
  't', // New browser tab
  'u', // View Source
  'w', // Close tab/window
]);
const SUPPRESSED_BROWSER_CTRL_SHIFT_KEYS = new Set([
  'b', // bookmarks bar
  'e', // browser search
  'f', // find
  'g', // find previous
  'm', // profile switcher
  'n', // InPrivate window
  'o', // favorites manager
  'p', // system print
  'r', // hard reload
  't', // reopen closed tab
  'delete', // clear browsing data
]);

/**
 * Returns true when a shortcut combo is safe to register as a system-wide global hotkey
 * (requires at least one modifier key — Ctrl, Alt, or Shift — or a function key F1–F24).
 */
export function isValidGlobalShortcut(raw: string): boolean {
  const normalized = normalizeShortcut(raw);
  if (!normalized) return false;
  const tokens = splitShortcutTokens(normalized);
  if (tokens.length === 0) return false;

  const hasModifier = tokens.some((t) => t === 'Ctrl' || t === 'Alt' || t === 'Shift');
  if (hasModifier) return true;

  const primary = tokens[tokens.length - 1];
  return /^F([1-9]|1[0-9]|2[0-4])$/.test(primary);
}

/**
 * Returns true when a normalized shortcut combo is reserved by Bragi app chrome
 * or suppressed at the WebView2 browser layer (preventing dead-letter bindings).
 */
export function isReservedShortcut(normalized: string): boolean {
  if (!normalized) return false;
  if (RESERVED_APP_SHORTCUTS.has(normalized)) return true;
  if (normalized === 'F12' || normalized === 'Alt+D') return true;
  if (SUPPRESSED_BROWSER_FUNCTION_KEYS.has(normalized)) return true;

  if (normalized.startsWith('Ctrl+Shift+')) {
    const key = normalized.slice('Ctrl+Shift+'.length).toLowerCase();
    return SUPPRESSED_BROWSER_CTRL_SHIFT_KEYS.has(key) || key === 'i' || key === 'j' || key === 'c';
  }

  if (
    normalized.startsWith('Ctrl+') &&
    !normalized.startsWith('Ctrl+Alt+') &&
    !normalized.startsWith('Ctrl+Shift+')
  ) {
    const key = normalized.slice('Ctrl+'.length).toLowerCase();
    return SUPPRESSED_BROWSER_CTRL_KEYS.has(key) || key === 'r';
  }

  return false;
}

/**
 * Returns true when a keydown event would trigger an unwanted native Edge/WebView2 browser
 * feature (Find bar, Caret browsing, Print, Save, Downloads, History, View Source, etc.).
 * Preserves standard text editing (`Ctrl+C/V/X/A/Z/Y`), Bragi chrome shortcuts (`Ctrl+K`,
 * `Ctrl+B`, `Ctrl+,`, `Ctrl++/-/0`), and customizable playback shortcuts.
 */
export function shouldSuppressBrowserShortcut(e: ShortcutKeyEvent, isDev: boolean): boolean {
  const key = e.key;
  const lowerKey = key.toLowerCase();

  if (SUPPRESSED_BROWSER_FUNCTION_KEYS.has(key)) {
    return true;
  }
  if (!isDev && key === 'F12') {
    return true;
  }

  // Alt+D focuses Edge's browser address bar
  if (e.altKey && !e.ctrlKey && !e.metaKey && lowerKey === 'd') {
    return true;
  }

  if (!(e.ctrlKey || e.metaKey) || e.altKey) {
    return false;
  }

  if (!isDev && lowerKey === 'r') {
    return true;
  }

  if (e.shiftKey) {
    if (SUPPRESSED_BROWSER_CTRL_SHIFT_KEYS.has(lowerKey)) {
      return true;
    }
    if (!isDev && (lowerKey === 'i' || lowerKey === 'j' || lowerKey === 'c')) {
      return true;
    }
    return false;
  }

  return SUPPRESSED_BROWSER_CTRL_KEYS.has(lowerKey);
}
