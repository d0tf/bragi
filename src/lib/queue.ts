export type QueueDropEdge = 'before' | 'after';

/**
 * Compute the target insertion index for dragging an upcoming queue item (`fromIdx > queueIndex`)
 * onto `targetIdx` at `edge` ('before' | 'after'). Returns `null` when the move is invalid or a no-op.
 */
export function computeQueueDropIndex(params: {
  fromIdx: number;
  targetIdx: number;
  edge: QueueDropEdge;
  queueIndex: number;
  queueLength: number;
}): number | null {
  const { fromIdx, targetIdx, edge, queueIndex, queueLength } = params;
  if (
    !Number.isInteger(fromIdx) ||
    !Number.isInteger(targetIdx) ||
    fromIdx <= queueIndex ||
    fromIdx >= queueLength ||
    targetIdx < 0 ||
    targetIdx >= queueLength
  ) {
    return null;
  }

  const rawTarget = edge === 'after' ? targetIdx + 1 : targetIdx;
  const adjusted = fromIdx < rawTarget ? rawTarget - 1 : rawTarget;
  const minUpcoming = queueIndex + 1;
  const maxUpcoming = queueLength - 1;
  const toIdx = Math.max(minUpcoming, Math.min(maxUpcoming, adjusted));

  return toIdx === fromIdx ? null : toIdx;
}
