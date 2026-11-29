import {
  useCallback,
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

export type SeekRangeProps = Pick<
  InputHTMLAttributes<HTMLInputElement>,
  'onPointerDown' | 'onChange' | 'onPointerUp' | 'onPointerCancel' | 'onKeyUp' | 'onBlur'
>;

export interface UseSeekScrubberResult {
  isScrubbing: boolean;
  rangeProps: SeekRangeProps;
}

export function useSeekScrubber({
  seekTo,
  setSeekPreviewSecs,
}: UseSeekScrubberOptions): UseSeekScrubberResult {
  const [isScrubbing, setIsScrubbing] = useState(false);
  const isScrubbingRef = useRef(false);
  const scrubValueRef = useRef<number | null>(null);
  const setSeekPreviewSecsRef = useRef(setSeekPreviewSecs);
  setSeekPreviewSecsRef.current = setSeekPreviewSecs;

  const commitScrub = useCallback(() => {
    if (!isScrubbingRef.current && scrubValueRef.current === null) return;
    const target = scrubValueRef.current;
    scrubValueRef.current = null;
    isScrubbingRef.current = false;
    setIsScrubbing(false);
    if (target !== null) {
      void seekTo(target);
    } else {
      setSeekPreviewSecs(null);
    }
  }, [seekTo, setSeekPreviewSecs]);

  useEffect(() => {
    if (!isScrubbing) return;
    const onRelease = () => commitScrub();
    window.addEventListener('pointerup', onRelease);
    window.addEventListener('pointercancel', onRelease);
    window.addEventListener('blur', onRelease);
    return () => {
      window.removeEventListener('pointerup', onRelease);
      window.removeEventListener('pointercancel', onRelease);
      window.removeEventListener('blur', onRelease);
    };
  }, [isScrubbing, commitScrub]);

  useEffect(() => {
    return () => {
      if (isScrubbingRef.current || scrubValueRef.current !== null) {
        isScrubbingRef.current = false;
        scrubValueRef.current = null;
        setSeekPreviewSecsRef.current(null);
      }
    };
  }, []);

  const rangeProps: SeekRangeProps = {
    onPointerDown: () => {
      isScrubbingRef.current = true;
      setIsScrubbing(true);
    },
    onChange: (e: ChangeEvent<HTMLInputElement>) => {
      const v = Number(e.target.value);
      scrubValueRef.current = v;
      isScrubbingRef.current = true;
      setIsScrubbing(true);
      setSeekPreviewSecs(v);
    },
    onPointerUp: () => commitScrub(),
    onPointerCancel: () => commitScrub(),
    onKeyUp: (e: KeyboardEvent<HTMLInputElement>) => {
      if (!isScrubbingRef.current && scrubValueRef.current === null) return;
      const v = Number(e.currentTarget.value);
      scrubValueRef.current = v;
      commitScrub();
    },
    onBlur: () => {
      if (scrubValueRef.current !== null) commitScrub();
    },
  };

  return { isScrubbing, rangeProps };
}
