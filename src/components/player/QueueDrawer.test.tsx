// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useAppStore } from '@/stores/appStore';
import { QueueDrawer } from '@/components/player/QueueDrawer';
import type { TrackItem } from '@/types/bragi';

const makeTrack = (idx: number): TrackItem => ({
  video_id: `queueVid00${idx}`,
  title: `Queue Song ${idx}`,
  artist: `Artist ${idx}`,
  album: null,
  duration_secs: 180,
  thumbnail_url: '',
});

describe('QueueDrawer', () => {
  const scrollIntoViewMock = vi.fn();
  const originalClientHeight = Object.getOwnPropertyDescriptor(
    HTMLElement.prototype,
    'clientHeight',
  );

  beforeEach(() => {
    scrollIntoViewMock.mockReset();
    HTMLElement.prototype.scrollIntoView = scrollIntoViewMock;

    const queue = [makeTrack(1), makeTrack(2), makeTrack(3)];
    useAppStore.setState({
      queueOpen: true,
      player: {
        ...useAppStore.getState().player,
        current_track: queue[1],
        queue,
        queue_index: 1,
        is_playing: true,
      },
    });
  });

  afterEach(() => {
    cleanup();
    if (originalClientHeight) {
      Object.defineProperty(HTMLElement.prototype, 'clientHeight', originalClientHeight);
    } else {
      delete (HTMLElement.prototype as { clientHeight?: number }).clientHeight;
    }
  });

  it('scrolls to active track once on open, never yanks on radio append, and jumps on button click', () => {
    render(<QueueDrawer />);

    expect(scrollIntoViewMock).toHaveBeenCalledTimes(1);

    // Appending newly discovered tracks must NOT yank scroll back to Now Playing
    act(() => {
      const current = useAppStore.getState().player;
      useAppStore.setState({
        player: {
          ...current,
          queue: [...current.queue, makeTrack(4), makeTrack(5)],
        },
      });
    });

    expect(scrollIntoViewMock).toHaveBeenCalledTimes(1);

    // Explicit header button jumps smoothly to Now Playing
    const jumpBtn = screen.getByRole('button', { name: /jump to now playing/i });
    fireEvent.click(jumpBtn);
    expect(scrollIntoViewMock).toHaveBeenCalledTimes(2);
  });

  it('falls back to direct rendering for large queues when viewport clientHeight is 0', () => {
    const queue = Array.from({ length: 200 }, (_, i) => makeTrack(i));
    useAppStore.setState({
      queueOpen: true,
      player: {
        ...useAppStore.getState().player,
        current_track: queue[120],
        queue,
        queue_index: 120,
        is_playing: true,
      },
    });

    render(<QueueDrawer />);

    expect(screen.getByText('Queue Song 0')).toBeTruthy();
    expect(screen.getByText('Queue Song 199')).toBeTruthy();
    expect(scrollIntoViewMock).toHaveBeenCalledTimes(1);

    const jumpBtn = screen.getByRole('button', { name: /jump to now playing/i });
    fireEvent.click(jumpBtn);
    expect(scrollIntoViewMock).toHaveBeenCalledTimes(2);
  });

  it('windows large queues (> 80) when clientHeight > 0 and jumps to now playing via scrollTop', () => {
    Object.defineProperty(HTMLElement.prototype, 'clientHeight', {
      configurable: true,
      get() {
        return 560;
      },
    });

    const queue = Array.from({ length: 200 }, (_, i) => makeTrack(i));
    useAppStore.setState({
      queueOpen: true,
      player: {
        ...useAppStore.getState().player,
        current_track: queue[120],
        queue,
        queue_index: 120,
        is_playing: true,
      },
    });

    const { container } = render(<QueueDrawer />);
    const aside = screen.getByRole('complementary', { name: /up next queue/i });
    const listEl = aside.querySelector('div.overflow-y-auto') as HTMLDivElement;
    expect(listEl).toBeTruthy();

    // Positioned centered around index 120 on open: 120 * 56 - 560 / 2 = 6440
    expect(listEl.scrollTop).toBe(6440);
    expect(scrollIntoViewMock).not.toHaveBeenCalled();

    // Only a bounded window around index 120 is mounted
    expect(screen.getByText('Queue Song 120')).toBeTruthy();
    expect(screen.queryByText('Queue Song 0')).toBeNull();
    expect(screen.queryByText('Queue Song 199')).toBeNull();
    expect(container.querySelector('[data-queue-spacer="top"]')).toBeTruthy();
    expect(container.querySelector('[data-queue-spacer="bottom"]')).toBeTruthy();

    // Scroll to top -> window moves to top rows and unmounts row 120
    listEl.scrollTop = 0;
    fireEvent.scroll(listEl);

    expect(screen.getByText('Queue Song 0')).toBeTruthy();
    expect(screen.queryByText('Queue Song 120')).toBeNull();

    // Radio append while scrolled must NOT yank scroll back to active track
    act(() => {
      const current = useAppStore.getState().player;
      useAppStore.setState({
        player: {
          ...current,
          queue: [...current.queue, makeTrack(200), makeTrack(201)],
        },
      });
    });
    expect(listEl.scrollTop).toBe(0);
    expect(screen.getByText('Queue Song 0')).toBeTruthy();

    // Jump to now playing restores scrollTop and mounts active row 120
    const jumpBtn = screen.getByRole('button', { name: /jump to now playing/i });
    fireEvent.click(jumpBtn);
    expect(listEl.scrollTop).toBe(6440);
    expect(screen.getByText('Queue Song 120')).toBeTruthy();
  });

  it('syncs scrollTop when queue crosses > 80 after scrolling in non-windowed mode', () => {
    Object.defineProperty(HTMLElement.prototype, 'clientHeight', {
      configurable: true,
      get() {
        return 560;
      },
    });

    const initialQueue = Array.from({ length: 75 }, (_, i) => makeTrack(i));
    useAppStore.setState({
      queueOpen: true,
      player: {
        ...useAppStore.getState().player,
        current_track: initialQueue[0],
        queue: initialQueue,
        queue_index: 0,
        is_playing: true,
      },
    });

    render(<QueueDrawer />);
    const aside = screen.getByRole('complementary', { name: /up next queue/i });
    const listEl = aside.querySelector('div.overflow-y-auto') as HTMLDivElement;
    expect(listEl).toBeTruthy();

    // User scrolls down near the bottom while queue.length <= 80
    listEl.scrollTop = 3800;
    fireEvent.scroll(listEl);

    // Auto-radio appends tracks, crossing VIRTUALIZE_THRESHOLD (75 -> 100)
    act(() => {
      const current = useAppStore.getState().player;
      const appended = Array.from({ length: 25 }, (_, i) => makeTrack(75 + i));
      useAppStore.setState({
        player: {
          ...current,
          queue: [...current.queue, ...appended],
        },
      });
    });

    // Window immediately renders around el.scrollTop (3800 / 56 ≈ index 67), not stuck at index 0
    expect(listEl.scrollTop).toBe(3800);
    expect(screen.getByText('Queue Song 67')).toBeTruthy();
    expect(screen.getByText('Queue Song 74')).toBeTruthy();
    expect(screen.queryByText('Queue Song 0')).toBeNull();
  });

  it('reorders queue via drag-and-drop, button controls, and clears upcoming songs', () => {
    const reorderSpy = vi.fn(async () => {});
    const removeSpy = vi.fn(async () => {});
    const clearSpy = vi.fn(async () => {});
    const origReorder = useAppStore.getState().reorderQueue;
    const origRemove = useAppStore.getState().removeFromQueue;
    const origClear = useAppStore.getState().clearUpcomingQueue;

    useAppStore.setState({
      reorderQueue: reorderSpy,
      removeFromQueue: removeSpy,
      clearUpcomingQueue: clearSpy,
    });

    try {
      const { container } = render(<QueueDrawer />);
      const draggableItems = Array.from(
        container.querySelectorAll('[draggable="true"]'),
      ) as HTMLElement[];
      expect(draggableItems).toHaveLength(3);

      // Mock geometry on row 2 (Queue Song 3) so clientY in bottom half drops 'after'
      draggableItems[2].getBoundingClientRect = () =>
        ({ top: 100, height: 50, bottom: 150, left: 0, right: 300, width: 300, x: 0, y: 100, toJSON: () => ({}) }) as DOMRect;

      const dataMap = new Map<string, string>();
      const dataTransfer = {
        effectAllowed: 'none',
        dropEffect: 'none',
        setData: (type: string, val: string) => {
          dataMap.set(type, val);
        },
        getData: (type: string) => dataMap.get(type) ?? '',
      };

      fireEvent.dragStart(draggableItems[0], { dataTransfer });
      fireEvent.dragOver(draggableItems[2], { clientY: 140, dataTransfer });
      fireEvent.drop(draggableItems[2], { clientY: 140, dataTransfer });
      fireEvent.dragEnd(draggableItems[0]);

      expect(reorderSpy).toHaveBeenCalledWith(0, 2);

      // Row keyboard move (Alt+ArrowDown / Alt+ArrowUp), remove, and clear actions
      fireEvent.keyDown(draggableItems[0], { key: 'ArrowDown', altKey: true });
      expect(reorderSpy).toHaveBeenCalledWith(0, 1);

      fireEvent.keyDown(draggableItems[2], { key: 'ArrowUp', altKey: true });
      expect(reorderSpy).toHaveBeenCalledWith(2, 1);

      fireEvent.click(screen.getAllByRole('button', { name: 'Remove from queue' })[0]);
      expect(removeSpy).toHaveBeenCalledWith(0);

      fireEvent.click(screen.getByRole('button', { name: 'Clear' }));
      expect(clearSpy).toHaveBeenCalledTimes(1);
    } finally {
      useAppStore.setState({
        reorderQueue: origReorder,
        removeFromQueue: origRemove,
        clearUpcomingQueue: origClear,
      });
    }
  });

  it('triggers auto-discover radio near bottom once while in-flight and respects config toggle', async () => {
    let resolveRadio!: () => void;
    const loadMoreSpy = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveRadio = resolve;
        }),
    );
    const origLoadMore = useAppStore.getState().loadMoreRadio;
    const origConfig = useAppStore.getState().config;

    useAppStore.setState({
      loadMoreRadio: loadMoreSpy,
      config: {
        general: {
          minimize_to_tray: false,
          close_to_tray: false,
          start_at_login: false,
          resume_last_session: true,
          auto_discover_radio: true,
        },
        appearance: { theme: 'skald-dark' },
        equalizer: {
          enabled: false,
          bypass: false,
          pro_mode: false,
          preamp_db: 0,
          limiter_enabled: true,
          auto_preamp: false,
          active_preset: 'Flat',
          bands: [],
          custom_presets: [],
        },
        precise_volume: {
          enabled: true,
          step_percent: 2,
          exponential_curve: true,
          arrows_shortcut: true,
          global_volume_up: '',
          global_volume_down: '',
          saved_volume: 65,
        },
        quality_changer: {
          preference: 'auto',
          codec_preference: 'auto',
          yt_dlp_fallback: true,
          yt_dlp_path: '',
        },
        sponsorblock: {
          enabled: true,
          api_url: 'https://sponsor.ajay.app',
          categories: ['sponsor'],
          show_skip_toast: true,
        },
        synced_lyrics: {
          enabled: true,
          preferred_provider: 'lrclib',
          show_time_codes: false,
          show_inexact: true,
          ambient_backdrop: false,
          show_romanization: true,
        },
        discord: {
          enabled: false,
          auto_reconnect: true,
          hide_duration_left: false,
          activity_timeout_enabled: true,
          clear_on_pause_timeout_secs: 600,
          status_display_type: 'title',
          show_listen_button: true,
        },
        do_not_track: {
          enabled: true,
          send_dnt_headers: true,
          strip_tracking_params: true,
          use_sponsorblock_hash_prefix: true,
        },
      },
    });

    try {
      render(<QueueDrawer />);
      const aside = screen.getByRole('complementary', { name: /up next queue/i });
      const listEl = aside.querySelector('div.overflow-y-auto') as HTMLDivElement;

      Object.defineProperty(listEl, 'scrollHeight', { configurable: true, get: () => 1000 });
      Object.defineProperty(listEl, 'clientHeight', { configurable: true, get: () => 400 });
      listEl.scrollTop = 500; // distanceFromBottom = 100 <= 140

      fireEvent.scroll(listEl);
      expect(loadMoreSpy).toHaveBeenCalledTimes(1);
      expect(screen.getByText('Loading similar songs...')).toBeTruthy();

      // Second scroll while in-flight must not start a duplicate request
      fireEvent.scroll(listEl);
      expect(loadMoreSpy).toHaveBeenCalledTimes(1);

      await act(async () => {
        resolveRadio();
      });
      expect(screen.queryByText('Loading similar songs...')).toBeNull();

      // Disabled auto_discover_radio suppresses subsequent scroll fetches
      act(() => {
        const cfg = useAppStore.getState().config!;
        useAppStore.setState({
          config: { ...cfg, general: { ...cfg.general, auto_discover_radio: false } },
        });
      });
      fireEvent.scroll(listEl);
      expect(loadMoreSpy).toHaveBeenCalledTimes(1);
    } finally {
      useAppStore.setState({ loadMoreRadio: origLoadMore, config: origConfig });
    }
  });

  it('renders empty state and closes drawer on Close queue button', () => {
    useAppStore.setState({
      queueOpen: true,
      player: { ...useAppStore.getState().player, current_track: null, queue: [], queue_index: 0 },
    });
    render(<QueueDrawer />);

    expect(screen.getByText(/queue is empty/i)).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Close queue' }));
    expect(useAppStore.getState().queueOpen).toBe(false);
  });
});
