export type QueueDropEdge = 'before' | 'after';

/**
 * Compute the target insertion index for dragging any queue item (`0 <= fromIdx < queueLength`)
 * onto `targetIdx` at `edge` ('before' | 'after'). Returns `null` when the move is invalid or a no-op.
 */
export function computeQueueDropIndex(params: {
  fromIdx: number;
  targetIdx: number;
  edge: QueueDropEdge;
  queueLength: number;
}): number | null {
  const { fromIdx, targetIdx, edge, queueLength } = params;
  if (
    !Number.isInteger(fromIdx) ||
    !Number.isInteger(targetIdx) ||
    !Number.isInteger(queueLength) ||
    queueLength < 2 ||
    fromIdx < 0 ||
    fromIdx >= queueLength ||
    targetIdx < 0 ||
    targetIdx >= queueLength
  ) {
    return null;
  }

  const rawTarget = edge === 'after' ? targetIdx + 1 : targetIdx;
  const adjusted = fromIdx < rawTarget ? rawTarget - 1 : rawTarget;
  const toIdx = Math.max(0, Math.min(queueLength - 1, adjusted));

  return toIdx === fromIdx ? null : toIdx;
}
