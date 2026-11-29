import { describe, expect, it, vi } from 'vitest';
import { createSeekScrubberController } from '@/lib/useSeekScrubber';

describe('createSeekScrubberController', () => {
  it('commits dragged position once even when pointerup fires twice', () => {
    const seekTo = vi.fn(async () => {});
    const setSeekPreviewSecs = vi.fn();
    const onScrubbingChange = vi.fn();

    const controller = createSeekScrubberController({
      seekTo,
      setSeekPreviewSecs,
      onScrubbingChange,
    });

    controller.pointerDown();
    expect(controller.isScrubbing()).toBe(true);
    controller.change(42);
    controller.change(75.5);

    // Simulate both input onPointerUp and window pointerup firing
    controller.commit();
    controller.commit();

    expect(controller.isScrubbing()).toBe(false);
    expect(seekTo).toHaveBeenCalledTimes(1);
    expect(seekTo).toHaveBeenCalledWith(75.5);
    expect(setSeekPreviewSecs).toHaveBeenNthCalledWith(1, 42);
    expect(setSeekPreviewSecs).toHaveBeenNthCalledWith(2, 75.5);
    expect(setSeekPreviewSecs).not.toHaveBeenCalledWith(null);
    expect(onScrubbingChange).toHaveBeenLastCalledWith(false);
  });

  it('clears preview without seeking when pointer released without moving', () => {
    const seekTo = vi.fn(async () => {});
    const setSeekPreviewSecs = vi.fn();
    const onScrubbingChange = vi.fn();

    const controller = createSeekScrubberController({
      seekTo,
      setSeekPreviewSecs,
      onScrubbingChange,
    });

    controller.pointerDown();
    expect(controller.isScrubbing()).toBe(true);

    controller.commit();
    controller.commit();

    expect(controller.isScrubbing()).toBe(false);
    expect(seekTo).not.toHaveBeenCalled();
    expect(setSeekPreviewSecs).toHaveBeenCalledTimes(1);
    expect(setSeekPreviewSecs).toHaveBeenCalledWith(null);
    expect(onScrubbingChange).toHaveBeenLastCalledWith(false);
  });

  it('ignores keyUp when not actively scrubbing and commits after keyboard change', () => {
    const seekTo = vi.fn(async () => {});
    const setSeekPreviewSecs = vi.fn();

    const controller = createSeekScrubberController({
      seekTo,
      setSeekPreviewSecs,
    });

    // Tabbing into the slider triggers keyUp without any preceding change/pointerDown
    controller.keyUp(30);
    expect(controller.isScrubbing()).toBe(false);
    expect(seekTo).not.toHaveBeenCalled();
    expect(setSeekPreviewSecs).not.toHaveBeenCalled();

    // Arrow key adjustment triggers change, then keyUp commits once
    controller.change(35);
    expect(controller.isScrubbing()).toBe(true);
    expect(setSeekPreviewSecs).toHaveBeenCalledWith(35);

    controller.keyUp(35);
    expect(controller.isScrubbing()).toBe(false);
    expect(seekTo).toHaveBeenCalledTimes(1);
    expect(seekTo).toHaveBeenCalledWith(35);

    // Subsequent blur after commit does not seek again
    controller.blur();
    expect(seekTo).toHaveBeenCalledTimes(1);
  });

  it('clears seek preview on unmount during an active drag without committing a seek', () => {
    const seekTo = vi.fn(async () => {});
    const setSeekPreviewSecs = vi.fn();

    const controller = createSeekScrubberController({
      seekTo,
      setSeekPreviewSecs,
    });

    controller.pointerDown();
    controller.change(90);
    expect(controller.isScrubbing()).toBe(true);

    controller.unmount();

    expect(controller.isScrubbing()).toBe(false);
    expect(seekTo).not.toHaveBeenCalled();
    expect(setSeekPreviewSecs).toHaveBeenLastCalledWith(null);

    // Repeating unmount is a no-op once cleaned up
    const callsAfterFirstUnmount = setSeekPreviewSecs.mock.calls.length;
    controller.unmount();
    expect(setSeekPreviewSecs).toHaveBeenCalledTimes(callsAfterFirstUnmount);
  });
});
