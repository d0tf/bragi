import { describe, expect, it } from 'vitest';
import { computeQueueDropIndex } from '@/lib/queue';

describe('computeQueueDropIndex', () => {
  it('adjusts index when dragging an upcoming track downward', () => {
    expect(
      computeQueueDropIndex({
        fromIdx: 1,
        targetIdx: 2,
        edge: 'after',
        queueIndex: 0,
        queueLength: 5,
      }),
    ).toBe(2);

    expect(
      computeQueueDropIndex({
        fromIdx: 1,
        targetIdx: 3,
        edge: 'after',
        queueIndex: 0,
        queueLength: 5,
      }),
    ).toBe(3);

    expect(
      computeQueueDropIndex({
        fromIdx: 1,
        targetIdx: 4,
        edge: 'before',
        queueIndex: 0,
        queueLength: 5,
      }),
    ).toBe(3);
  });

  it('computes target index when dragging an upcoming track upward', () => {
    expect(
      computeQueueDropIndex({
        fromIdx: 3,
        targetIdx: 1,
        edge: 'before',
        queueIndex: 0,
        queueLength: 5,
      }),
    ).toBe(1);

    expect(
      computeQueueDropIndex({
        fromIdx: 3,
        targetIdx: 1,
        edge: 'after',
        queueIndex: 0,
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
        queueIndex: 0,
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 2,
        targetIdx: 1,
        edge: 'after',
        queueIndex: 0,
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 2,
        targetIdx: 2,
        edge: 'before',
        queueIndex: 0,
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 2,
        targetIdx: 2,
        edge: 'after',
        queueIndex: 0,
        queueLength: 5,
      }),
    ).toBeNull();
  });

  it('clamps drops targeting active or past tracks strictly above queueIndex', () => {
    expect(
      computeQueueDropIndex({
        fromIdx: 4,
        targetIdx: 0,
        edge: 'before',
        queueIndex: 1,
        queueLength: 5,
      }),
    ).toBe(2);

    expect(
      computeQueueDropIndex({
        fromIdx: 4,
        targetIdx: 1,
        edge: 'before',
        queueIndex: 1,
        queueLength: 5,
      }),
    ).toBe(2);

    expect(
      computeQueueDropIndex({
        fromIdx: 2,
        targetIdx: 0,
        edge: 'before',
        queueIndex: 1,
        queueLength: 5,
      }),
    ).toBeNull();
  });

  it('rejects non-integer, out-of-bounds, and non-upcoming source indices', () => {
    expect(
      computeQueueDropIndex({
        fromIdx: Number.NaN,
        targetIdx: 2,
        edge: 'before',
        queueIndex: 0,
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 1.5,
        targetIdx: 2,
        edge: 'before',
        queueIndex: 0,
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 2,
        targetIdx: 1.5,
        edge: 'before',
        queueIndex: 0,
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 0,
        targetIdx: 2,
        edge: 'after',
        queueIndex: 0,
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 1,
        targetIdx: 3,
        edge: 'after',
        queueIndex: 2,
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 5,
        targetIdx: 2,
        edge: 'before',
        queueIndex: 0,
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 2,
        targetIdx: -1,
        edge: 'before',
        queueIndex: 0,
        queueLength: 5,
      }),
    ).toBeNull();

    expect(
      computeQueueDropIndex({
        fromIdx: 2,
        targetIdx: 5,
        edge: 'after',
        queueIndex: 0,
        queueLength: 5,
      }),
    ).toBeNull();
  });
});
