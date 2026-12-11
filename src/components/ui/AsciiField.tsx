import { useEffect, useRef } from 'react';
import { clsx } from 'clsx';
import { getCurrentWindow } from '@tauri-apps/api/window';

export type AsciiFieldMode = 'aurora' | 'wave' | 'fjord';
export type AsciiFieldMask = 'hero' | 'bottom' | 'radial' | 'none';

export interface AsciiFieldProps {
  mode: AsciiFieldMode;
  speed?: number;
  accent?: number;
  mask?: AsciiFieldMask;
  className?: string;
}

const RAMP = ' .,:-=+*#%@';
const RAMP_LEN = RAMP.length;
const CELL_W = 7.2;
const CELL_H = 14;
const MAX_COLS = 640;
const MAX_ROWS = 64;
const FRAME_INTERVAL_MS = 83; // ~12 fps (DESIGN.md §5)

function hash(x: number, y: number): number {
  const n = Math.sin(x * 127.1 + y * 311.7) * 43758.5453;
  return n - Math.floor(n);
}

function fieldValue(
  mode: AsciiFieldMode,
  x: number,
  y: number,
  cols: number,
  rows: number,
  t: number,
): number {
  const u = x / cols;
  const v = y / rows;

  if (mode === 'wave') {
    const px = (x + 0.5) * CELL_W;
    const py = (y + 0.5) * CELL_H;
    const heightPx = Math.max(CELL_H, rows * CELL_H);
    const cyBase = heightPx * 0.56;

    // Layer 1: primary slow-drifting rounded swells (no rigid horizontal spine)
    const p1 = 260;
    const s1 = px - t * 26;
    const k1 = Math.floor(s1 / p1);
    const dx1 = s1 - (k1 + 0.5) * p1;
    const pulse1 = Math.pow(0.5 + 0.5 * Math.sin(k1 * 1.7 + t * 1.05), 1.35);
    const cy1 = cyBase + Math.sin(k1 * 2.1 + t * 0.65) * heightPx * 0.14;
    const rx1 = 48 + 34 * pulse1;
    const ry1 = heightPx * (0.14 + 0.22 * pulse1);
    const v1 = Math.exp(-((dx1 / rx1) ** 2 + ((py - cy1) / ry1) ** 2)) * (0.22 + 0.78 * pulse1);

    // Layer 2: secondary counter-drifting smaller orbs
    const p2 = 175;
    const s2 = px + t * 18 + 85;
    const k2 = Math.floor(s2 / p2);
    const dx2 = s2 - (k2 + 0.5) * p2;
    const pulse2 = Math.pow(0.5 + 0.5 * Math.sin(k2 * 2.3 - t * 1.3 + 1.1), 1.5);
    const cy2 = cyBase + Math.cos(k2 * 2.7 - t * 0.8) * heightPx * 0.18;
    const rx2 = 30 + 22 * pulse2;
    const ry2 = heightPx * (0.11 + 0.16 * pulse2);
    const v2 = Math.exp(-((dx2 / rx2) ** 2 + ((py - cy2) / ry2) ** 2)) * 0.72 * pulse2;

    const combined = Math.min(0.95, Math.max(v1, v2) + Math.min(v1, v2) * 0.22);
    if (combined < 0.09) return 0;
    const shaped = (combined - 0.09) / 0.91;
    return Math.min(0.94, shaped * (0.8 + 0.2 * hash(x, y)));
  }

  if (mode === 'fjord') {
    const ridge =
      0.55 +
      0.16 * Math.sin(u * 5.1 + 1.3) +
      0.08 * Math.sin(u * 13.7) +
      0.03 * Math.sin(u * 41);
    const mtn = v > ridge ? Math.min(1, 0.35 + (v - ridge) * 2.2) : 0;
    const aur =
      Math.exp(-(((v - (0.22 + 0.08 * Math.sin(u * 4 + t * 0.6))) / 0.09) ** 2)) *
      (0.5 + 0.5 * Math.sin(u * 17 + t * 1.2));
    return Math.max(mtn, aur * 0.8);
  }

  // aurora
  const c1 = 0.42 + 0.14 * Math.sin(u * 4.2 + t * 0.55) + 0.06 * Math.sin(u * 11 - t * 0.9);
  const c2 = 0.62 + 0.1 * Math.sin(u * 3.1 - t * 0.4 + 2);
  const b1 = Math.exp(-(((v - c1) / 0.17) ** 2));
  const b2 = Math.exp(-(((v - c2) / 0.1) ** 2)) * 0.65;
  const curtain = 0.72 + 0.28 * Math.sin(u * 37 + Math.sin(u * 5 + t) * 2 + v * 3);
  return Math.min(1, (b1 + b2) * curtain);
}

/**
 * Pure frame builder returning one string per layer (base, dense, accent).
 * Designed for < 1 ms per frame at 1440p hero/band dimensions.
 */
export function computeAsciiLayers(
  mode: AsciiFieldMode,
  cols: number,
  rows: number,
  t: number,
  accentRate = 0.018,
): { base: string; dense: string; accent: string } {
  const safeCols = Math.max(1, Math.min(MAX_COLS, cols));
  const safeRows = Math.max(1, Math.min(MAX_ROWS, rows));
  const baseRows = new Array<string>(safeRows);
  const denseRows = new Array<string>(safeRows);
  const accentRows = new Array<string>(safeRows);
  const accentThreshold = accentRate * 4;
  const tBucket = Math.floor(t * 2);

  for (let y = 0; y < safeRows; y++) {
    let bLine = '';
    let dLine = '';
    let aLine = '';

    for (let x = 0; x < safeCols; x++) {
      const val = fieldValue(mode, x, y, safeCols, safeRows, t);
      const idx = Math.min(RAMP_LEN - 1, Math.max(0, Math.floor(val * RAMP_LEN)));
      const ch = RAMP[idx];

      if (val > 0.8 && hash(x + tBucket, y) < accentThreshold) {
        bLine += ' ';
        dLine += ' ';
        aLine += ch;
      } else if (val > 0.62) {
        bLine += ' ';
        dLine += ch;
        aLine += ' ';
      } else {
        bLine += ch;
        dLine += ' ';
        aLine += ' ';
      }
    }

    baseRows[y] = bLine;
    denseRows[y] = dLine;
    accentRows[y] = aLine;
  }

  return {
    base: baseRows.join('\n'),
    dense: denseRows.join('\n'),
    accent: accentRows.join('\n'),
  };
}

const MASK_CLASS: Record<AsciiFieldMask, string> = {
  hero: 'bragi-ascii-mask-hero',
  bottom: 'bragi-ascii-mask-bottom',
  radial: 'bragi-ascii-mask-radial',
  none: '',
};

/**
 * Bragi's signature 3-layer Geist Mono ASCII atmosphere field (DESIGN.md §5).
 * - Renders strictly via three stacked <pre> layers (single textContent write per layer per frame).
 * - Throttled to ~12 fps via rAF; static single frame when reduced-motion or speed === 0.
 * - Pauses automatically when hidden, minimized, or sent to the system tray.
 */
export function AsciiField({
  mode,
  speed = 1,
  accent = 0.018,
  mask = 'hero',
  className,
}: AsciiFieldProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const probeRef = useRef<HTMLSpanElement>(null);
  const baseRef = useRef<HTMLPreElement>(null);
  const denseRef = useRef<HTMLPreElement>(null);
  const accentRef = useRef<HTMLPreElement>(null);

  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    const measureCellW = () => {
      const probe = probeRef.current;
      if (!probe) return CELL_W;
      const w = probe.getBoundingClientRect().width;
      return w > 20 ? w / 10 : CELL_W;
    };

    const computeGrid = (width: number, height: number) => {
      const cellW = measureCellW();
      return {
        nextCols: Math.max(1, Math.ceil(width / cellW) + 2),
        nextRows: Math.max(1, Math.ceil(height / CELL_H)),
      };
    };

    let { nextCols: cols, nextRows: rows } = computeGrid(
      container.clientWidth,
      container.clientHeight,
    );
    let t = 0;
    let rafId = 0;
    let lastDraw = 0;
    let windowPaused = false;
    let inView = true;
    let disposed = false;

    const motionQuery =
      typeof window !== 'undefined' && typeof window.matchMedia === 'function'
        ? window.matchMedia('(prefers-reduced-motion: reduce)')
        : null;
    let reducedMotion = motionQuery?.matches ?? false;

    const draw = () => {
      const { base, dense, accent: acc } = computeAsciiLayers(mode, cols, rows, t, accent);
      if (baseRef.current) baseRef.current.textContent = base;
      if (denseRef.current) denseRef.current.textContent = dense;
      if (accentRef.current) accentRef.current.textContent = acc;
    };

    const shouldAnimate = () =>
      !disposed && !reducedMotion && speed > 0 && !document.hidden && !windowPaused && inView;

    const stopLoop = () => {
      if (rafId !== 0) {
        cancelAnimationFrame(rafId);
        rafId = 0;
      }
    };

    const tick = (now: number) => {
      if (!shouldAnimate()) {
        rafId = 0;
        return;
      }
      if (now - lastDraw >= FRAME_INTERVAL_MS) {
        lastDraw = now;
        t += 0.06 * speed;
        draw();
      }
      rafId = requestAnimationFrame(tick);
    };

    const syncLoop = () => {
      if (shouldAnimate()) {
        if (rafId === 0) {
          lastDraw = performance.now();
          rafId = requestAnimationFrame(tick);
        }
      } else {
        stopLoop();
      }
    };

    // Always render an immediate frame (guarantees crisp static frame under reduced motion)
    draw();
    syncLoop();

    const refreshSize = (width: number, height: number) => {
      const { nextCols, nextRows } = computeGrid(width, height);
      if (nextCols !== cols || nextRows !== rows) {
        cols = nextCols;
        rows = nextRows;
        draw();
      }
    };

    const ro = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry) return;
      refreshSize(entry.contentRect.width, entry.contentRect.height);
    });
    ro.observe(container);

    let io: IntersectionObserver | null = null;
    if (typeof IntersectionObserver !== 'undefined') {
      io = new IntersectionObserver((entries) => {
        const entry = entries[0];
        if (!entry) return;
        const nextInView = entry.isIntersecting;
        if (nextInView !== inView) {
          inView = nextInView;
          syncLoop();
        }
      });
      io.observe(container);
    }

    // Re-measure once Geist Mono webfont finishes loading so wide displays never show a right gap
    if (typeof document !== 'undefined' && document.fonts?.ready) {
      void document.fonts.ready.then(() => {
        if (!disposed && containerRef.current) {
          refreshSize(containerRef.current.clientWidth, containerRef.current.clientHeight);
        }
      });
    }

    const onVisibility = () => syncLoop();
    document.addEventListener('visibilitychange', onVisibility);

    const onMotionChange = (ev: MediaQueryListEvent) => {
      reducedMotion = ev.matches;
      if (reducedMotion) {
        stopLoop();
        draw();
      } else {
        syncLoop();
      }
    };
    motionQuery?.addEventListener('change', onMotionChange);

    // Pause cleanly when the Tauri desktop window is minimized or hidden to System Tray
    const unlisteners: Array<() => void> = [];
    const checkWindowVisibility = async () => {
      try {
        const win = getCurrentWindow();
        const [visible, minimized] = await Promise.all([win.isVisible(), win.isMinimized()]);
        windowPaused = !visible || minimized;
        syncLoop();
      } catch {
        // Ignore outside Tauri runtime
      }
    };

    try {
      const win = getCurrentWindow();
      void win
        .onResized(() => {
          void checkWindowVisibility();
        })
        .then((fn) => {
          if (disposed) fn();
          else unlisteners.push(fn);
        })
        .catch(() => {});
      void win
        .onFocusChanged(() => {
          void checkWindowVisibility();
        })
        .then((fn) => {
          if (disposed) fn();
          else unlisteners.push(fn);
        })
        .catch(() => {});
    } catch {
      // Ignore outside Tauri runtime
    }

    return () => {
      disposed = true;
      stopLoop();
      ro.disconnect();
      io?.disconnect();
      document.removeEventListener('visibilitychange', onVisibility);
      motionQuery?.removeEventListener('change', onMotionChange);
      for (const fn of unlisteners) {
        try {
          fn();
        } catch {
          // ignore cleanup errors
        }
      }
    };
  }, [mode, speed, accent]);

  const layerClass =
    'absolute inset-0 m-0 p-0 font-mono text-[12px] leading-[14px] whitespace-pre overflow-hidden pointer-events-none select-none';

  return (
    <div
      ref={containerRef}
      aria-hidden="true"
      data-ascii-field="true"
      className={clsx(
        'absolute inset-0 pointer-events-none select-none overflow-hidden',
        MASK_CLASS[mask],
        className,
      )}
    >
      <span
        ref={probeRef}
        aria-hidden="true"
        className="invisible absolute top-0 left-0 font-mono text-[12px] leading-[14px] whitespace-pre pointer-events-none select-none"
      >
        MMMMMMMMMM
      </span>
      <pre ref={baseRef} className={clsx(layerClass, 'text-ascii-ink')} />
      <pre ref={denseRef} className={clsx(layerClass, 'text-ascii-ink-strong')} />
      <pre ref={accentRef} className={clsx(layerClass, 'text-ascii-accent')} />
    </div>
  );
}
AsciiField.displayName = 'AsciiField';
