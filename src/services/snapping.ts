import type { ChapterPause, SegmentSpan, ShortSpec } from '@/types/storyboard';

export type SnapTargetKind = 'playhead' | 'segment' | 'pause' | 'short' | 'origin';

export interface SnapTarget {
  timeSec: number;
  kind: SnapTargetKind;
  label?: string;
}

export interface SnapResult {
  snappedSec: number;
  snapped: boolean;
  target: SnapTarget | null;
}

export interface CollectSnapTargetsParams {
  spans: readonly SegmentSpan[];
  playheadSec: number;
  chapterPauses: readonly ChapterPause[];
  shorts: readonly ShortSpec[];
  excludeSegmentId?: string;
  excludeShortIndex?: number;
}

/**
 * Collects magnetic timeline snap points from origin, playhead, segment cuts,
 * Whisper chapter pauses, and 9:16 Shorts boundaries.
 */
export function collectSnapTargets(params: CollectSnapTargetsParams): SnapTarget[] {
  const targets: SnapTarget[] = [{ timeSec: 0, kind: 'origin' }];

  if (Number.isFinite(params.playheadSec) && params.playheadSec >= 0) {
    targets.push({ timeSec: params.playheadSec, kind: 'playhead' });
  }

  for (const span of params.spans) {
    if (params.excludeSegmentId && span.segment.id === params.excludeSegmentId) {
      continue;
    }
    if (Number.isFinite(span.startSec) && span.startSec >= 0) {
      targets.push({ timeSec: span.startSec, kind: 'segment', label: span.segment.id });
    }
    if (Number.isFinite(span.endSec) && span.endSec >= 0) {
      targets.push({ timeSec: span.endSec, kind: 'segment', label: span.segment.id });
    }
  }

  for (const pause of params.chapterPauses) {
    if (Number.isFinite(pause.suggested_anchor_sec) && pause.suggested_anchor_sec >= 0) {
      targets.push({ timeSec: pause.suggested_anchor_sec, kind: 'pause' });
    }
  }

  for (let idx = 0; idx < params.shorts.length; idx += 1) {
    if (params.excludeShortIndex === idx) {
      continue;
    }
    const short = params.shorts[idx];
    if (!short) {
      continue;
    }
    if (Number.isFinite(short.start_sec) && short.start_sec >= 0) {
      targets.push({ timeSec: short.start_sec, kind: 'short', label: short.name });
    }
    if (Number.isFinite(short.end_sec) && short.end_sec >= 0) {
      targets.push({ timeSec: short.end_sec, kind: 'short', label: short.name });
    }
  }

  return targets;
}

/**
 * Snaps `rawSec` to the nearest target within `thresholdPx` screen pixels at `pixelsPerSec`.
 * Passing `disabled = true` (e.g. while `Alt` is held) bypasses snapping entirely.
 */
export function applySnap(
  rawSec: number,
  targets: readonly SnapTarget[],
  pixelsPerSec: number,
  thresholdPx = 10,
  disabled = false,
): SnapResult {
  const safeRaw = Number.isFinite(rawSec) ? Math.max(0, rawSec) : 0;
  if (disabled || targets.length === 0 || !Number.isFinite(pixelsPerSec) || pixelsPerSec <= 0) {
    return { snappedSec: safeRaw, snapped: false, target: null };
  }

  const thresholdSec = Math.max(0, thresholdPx) / pixelsPerSec;
  let bestTarget: SnapTarget | null = null;
  let bestDist = thresholdSec + 1e-9;

  for (const target of targets) {
    if (!Number.isFinite(target.timeSec)) {
      continue;
    }
    const dist = Math.abs(target.timeSec - safeRaw);
    if (dist <= bestDist) {
      bestDist = dist;
      bestTarget = target;
    }
  }

  if (!bestTarget) {
    return { snappedSec: safeRaw, snapped: false, target: null };
  }

  return {
    snappedSec: Math.max(0, bestTarget.timeSec),
    snapped: true,
    target: bestTarget,
  };
}
