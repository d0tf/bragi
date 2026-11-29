import { describe, expect, it } from 'vitest';
import { computeQueueDropIndex } from '@/lib/queue';

describe('computeQueueDropIndex', () => {
  it('adjusts index when dragging a track downward', () => {
    expect(
      computeQueueDropIndex({
        fromIdx: 1,
        targetIdx: 2,
        edge: 'after',
        queueLength: 5,
      }),
    ).toBe(2);

    expect(
      computeQueueDropIndex({
        fromIdx: 0,
        targetIdx: 3,
        edge: 'after',
        queueLength: 5,
      }),
    ).toBe(3);

    expect(
      computeQueueDropIndex({
        fromIdx: 1,
        targetIdx: 4,
        edge: 'before',
        queueLength: 5,
      }),
    ).toBe(3);
  });

  it('computes target index when dragging a track upward across the full queue', () => {
    expect(
      computeQueueDropIndex({
        fromIdx: 3,
        targetIdx: 1,
        edge: 'before',
        queueLength: 5,
      }),
    ).toBe(1);

    expect(
      computeQueueDropIndex({
        fromIdx: 3,
        targetIdx: 0,
        edge: 'before',
        queueLength: 5,
      }),
    ).toBe(0);

    expect(
      computeQueueDropIndex({
        fromIdx: 3,
        targetIdx: 1,
        edge: 'after',
        queueLength: 5,
      }),
    ).toBe(2);
  });

  it('returns null for adjacent no-op drops and self drops', () => {
    expect(
      computeQueueDropIndex({
        fromIdx: 1,
        targetIdx: 2,
        edge: 'before',
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 2,
        targetIdx: 1,
        edge: 'after',
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 2,
        targetIdx: 2,
        edge: 'before',
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 2,
        targetIdx: 2,
        edge: 'after',
        queueLength: 5,
      }),
    ).toBeNull();
  });

  it('rejects non-integer, short-queue, and out-of-bounds indices', () => {
    expect(
      computeQueueDropIndex({
        fromIdx: Number.NaN,
        targetIdx: 2,
        edge: 'before',
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 1.5,
        targetIdx: 2,
        edge: 'before',
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 2,
        targetIdx: 1.5,
        edge: 'before',
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 0,
        targetIdx: 0,
        edge: 'after',
        queueLength: 1,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: -1,
        targetIdx: 2,
        edge: 'before',
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 5,
        targetIdx: 2,
        edge: 'before',
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 2,
        targetIdx: -1,
        edge: 'before',
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 2,
        targetIdx: 5,
        edge: 'after',
        queueLength: 5,
      }),
    ).toBeNull();
  });
});
