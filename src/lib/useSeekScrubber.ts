import {
  useEffect,
  useRef,
  useState,
  type ChangeEvent,
  type InputHTMLAttributes,
  type KeyboardEvent,
} from 'react';

export interface UseSeekScrubberOptions {
  seekTo: (secs: number) => Promise<void>;
  setSeekPreviewSecs: (secs: number | null) => void;
}

export interface SeekScrubberControllerOptions {
  seekTo: (secs: number) => Promise<void>;
  setSeekPreviewSecs: (secs: number | null) => void;
  onScrubbingChange?: (scrubbing: boolean) => void;
}

export interface SeekScrubberController {
  isScrubbing: () => boolean;
  pointerDown: () => void;
  change: (value: number) => void;
  commit: () => void;
  keyUp: (value: number) => void;
  blur: () => void;
  unmount: () => void;
  setCallbacks: (opts: SeekScrubberControllerOptions) => void;
}

export type SeekRangeProps = Pick<
  InputHTMLAttributes<HTMLInputElement>,
  'onPointerDown' | 'onChange' | 'onPointerUp' | 'onPointerCancel' | 'onKeyUp' | 'onBlur'
>;

export interface UseSeekScrubberResult {
  isScrubbing: boolean;
  rangeProps: SeekRangeProps;
}

export function createSeekScrubberController(
  opts: SeekScrubberControllerOptions,
): SeekScrubberController {
  let callbacks = opts;
  let scrubbing = false;
  let scrubValue: number | null = null;

  const commit = () => {
    if (!scrubbing && scrubValue === null) return;
    const target = scrubValue;
    scrubValue = null;
    scrubbing = false;
    callbacks.onScrubbingChange?.(false);
    if (target !== null) {
      void callbacks.seekTo(target);
    } else {
      callbacks.setSeekPreviewSecs(null);
    }
  };

  return {
    isScrubbing: () => scrubbing,
    pointerDown: () => {
      scrubbing = true;
      callbacks.onScrubbingChange?.(true);
    },
    change: (value: number) => {
      scrubValue = value;
      scrubbing = true;
      callbacks.onScrubbingChange?.(true);
      callbacks.setSeekPreviewSecs(value);
    },
    commit,
    keyUp: (value: number) => {
      if (!scrubbing && scrubValue === null) return;
      scrubValue = value;
      commit();
    },
    blur: () => {
      if (scrubValue !== null) commit();
    },
    unmount: () => {
      if (scrubbing || scrubValue !== null) {
        scrubbing = false;
        scrubValue = null;
        callbacks.setSeekPreviewSecs(null);
      }
    },
    setCallbacks: (nextOpts: SeekScrubberControllerOptions) => {
      callbacks = nextOpts;
    },
  };
}

export function useSeekScrubber({
  seekTo,
  setSeekPreviewSecs,
}: UseSeekScrubberOptions): UseSeekScrubberResult {
  const [isScrubbing, setIsScrubbing] = useState(false);
  const controllerRef = useRef<SeekScrubberController | null>(null);
  if (controllerRef.current === null) {
    controllerRef.current = createSeekScrubberController({
      seekTo,
      setSeekPreviewSecs,
      onScrubbingChange: setIsScrubbing,
    });
  }
  const controller = controllerRef.current;
  controller.setCallbacks({
    seekTo,
    setSeekPreviewSecs,
    onScrubbingChange: setIsScrubbing,
  });

  useEffect(() => {
    if (!isScrubbing) return;
    const onRelease = () => controller.commit();
    window.addEventListener('pointerup', onRelease);
    window.addEventListener('pointercancel', onRelease);
    window.addEventListener('blur', onRelease);
    return () => {
      window.removeEventListener('pointerup', onRelease);
      window.removeEventListener('pointercancel', onRelease);
      window.removeEventListener('blur', onRelease);
    };
  }, [isScrubbing, controller]);

  useEffect(() => {
    return () => {
      controller.unmount();
    };
  }, [controller]);

  const rangeProps: SeekRangeProps = {
    onPointerDown: () => controller.pointerDown(),
    onChange: (e: ChangeEvent<HTMLInputElement>) => {
      controller.change(Number(e.target.value));
    },
    onPointerUp: () => controller.commit(),
    onPointerCancel: () => controller.commit(),
    onKeyUp: (e: KeyboardEvent<HTMLInputElement>) => {
      controller.keyUp(Number(e.currentTarget.value));
    },
    onBlur: () => controller.blur(),
  };

  return { isScrubbing, rangeProps };
}
