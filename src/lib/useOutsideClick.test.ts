// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { createElement, useRef } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useOutsideClick } from '@/lib/useOutsideClick';

function Harness({
  enabled,
  onOutsideClick,
}: {
  enabled: boolean;
  onOutsideClick: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useOutsideClick(ref, enabled, onOutsideClick);
  return createElement(
    'div',
    null,
    createElement(
      'div',
      { ref, 'data-testid': 'inside' },
      createElement('button', { type: 'button' }, 'Inside button'),
    ),
    createElement('div', { 'data-testid': 'outside' }, 'Outside'),
  );
}

describe('useOutsideClick', () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('invokes callback on outside mousedown and ignores clicks inside the ref element', () => {
    const onOutsideClick = vi.fn();
    render(createElement(Harness, { enabled: true, onOutsideClick }));

    fireEvent.mouseDown(screen.getByRole('button', { name: 'Inside button' }));
    fireEvent.mouseDown(screen.getByTestId('inside'));
    expect(onOutsideClick).not.toHaveBeenCalled();

    fireEvent.mouseDown(screen.getByTestId('outside'));
    expect(onOutsideClick).toHaveBeenCalledTimes(1);

    fireEvent.mouseDown(document.body);
    expect(onOutsideClick).toHaveBeenCalledTimes(2);
  });

  it('does not attach listener while disabled and cleans up on disable or unmount', () => {
    const addSpy = vi.spyOn(window, 'addEventListener');
    const removeSpy = vi.spyOn(window, 'removeEventListener');
    const onOutsideClick = vi.fn();

    const { rerender, unmount } = render(
      createElement(Harness, { enabled: false, onOutsideClick }),
    );
    expect(addSpy).not.toHaveBeenCalledWith('mousedown', expect.any(Function));

    fireEvent.mouseDown(screen.getByTestId('outside'));
    expect(onOutsideClick).not.toHaveBeenCalled();

    rerender(createElement(Harness, { enabled: true, onOutsideClick }));
    expect(addSpy).toHaveBeenCalledWith('mousedown', expect.any(Function));

    rerender(createElement(Harness, { enabled: false, onOutsideClick }));
    expect(removeSpy).toHaveBeenCalledWith('mousedown', expect.any(Function));

    rerender(createElement(Harness, { enabled: true, onOutsideClick }));
    unmount();
    expect(removeSpy).toHaveBeenCalledTimes(2);
  });

  it('uses latest callback without re-subscribing the window mousedown listener', () => {
    const addSpy = vi.spyOn(window, 'addEventListener');
    const first = vi.fn();
    const second = vi.fn();

    const { rerender } = render(createElement(Harness, { enabled: true, onOutsideClick: first }));
    expect(addSpy).toHaveBeenCalledTimes(1);

    rerender(createElement(Harness, { enabled: true, onOutsideClick: second }));
    expect(addSpy).toHaveBeenCalledTimes(1);

    fireEvent.mouseDown(screen.getByTestId('outside'));
    expect(first).not.toHaveBeenCalled();
    expect(second).toHaveBeenCalledTimes(1);
  });
});
