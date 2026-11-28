import { describe, expect, it } from 'vitest';
import { formatTime } from '@/lib/tauri';

describe('formatTime', () => {
  it('formats zero, negative, non-finite, minute, and hour-plus durations', () => {
    expect(formatTime(0)).toBe('0:00');
    expect(formatTime(-5)).toBe('0:00');
    expect(formatTime(Number.NaN)).toBe('0:00');
    expect(formatTime(Number.POSITIVE_INFINITY)).toBe('0:00');
    expect(formatTime(65)).toBe('1:05');
    expect(formatTime(3661)).toBe('61:01');
  });
});
