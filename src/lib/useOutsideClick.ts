import { useEffect, useRef, type RefObject } from 'react';

/**
 * Invoke `onOutsideClick` when a `mousedown` occurs outside `ref.current` while `enabled` is true.
 * Stores `onOutsideClick` in a ref so inline callbacks never re-subscribe the window listener.
 */
export function useOutsideClick<T extends HTMLElement>(
  ref: RefObject<T | null>,
  enabled: boolean,
  onOutsideClick: () => void,
): void {
  const onOutsideClickRef = useRef(onOutsideClick);
  onOutsideClickRef.current = onOutsideClick;

  useEffect(() => {
    if (!enabled) return;
    const onMouseDown = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) {
        onOutsideClickRef.current();
      }
    };
    window.addEventListener('mousedown', onMouseDown);
    return () => window.removeEventListener('mousedown', onMouseDown);
  }, [ref, enabled]);
}
