import { describe, expect, it } from 'vitest';
import { applySnap, collectSnapTargets } from '@/services/snapping';
import type { ChapterPause, SegmentSpan, ShortSpec } from '@/types/storyboard';

const sampleSpans: SegmentSpan[] = [
  {
    index: 0,
    startSec: 0,
    endSec: 5,
    durationSec: 5,
    segment: {
      id: 'seg-001',
      type: 'clip',
      path: 'assets/a.mp4',
      in_sec: 0,
      out_sec: 5,
      duration_sec: 5,
      speed: 1,
      loop: false,
      mute: true,
      audio_gain_db: 0,
      label: 'A',
    },
  },
  {
    index: 1,
    startSec: 5,
    endSec: 12,
    durationSec: 7,
    segment: {
      id: 'seg-002',
      type: 'image',
      path: 'assets/b.png',
      duration_sec: 7,
      zoom: 'in',
      label: 'B',
    },
  },
];

const samplePauses: ChapterPause[] = [
  { start_sec: 8.1, end_sec: 9.7, duration_sec: 1.6, suggested_anchor_sec: 8.9 },
];

const sampleShorts: ShortSpec[] = [
  { name: 'short-01', start_sec: 3.0, end_sec: 10.5, subtitle_style: null },
];

describe('snapping', () => {
  it('snaps to segment cuts, playhead, Whisper chapter pauses, and short edges', () => {
    const targets = collectSnapTargets({
      spans: sampleSpans,
      playheadSec: 6.25,
      chapterPauses: samplePauses,
      shorts: sampleShorts,
    });

    // At 40 px/s, 10 px threshold = 0.25 s.
    expect(applySnap(4.85, targets, 40, 10).snappedSec).toBe(5);
    expect(applySnap(6.35, targets, 40, 10).target?.kind).toBe('playhead');
    expect(applySnap(9.05, targets, 40, 10).snappedSec).toBe(8.9);
    expect(applySnap(10.6, targets, 40, 10).target?.kind).toBe('short');

    // Beyond threshold does not snap.
    const miss = applySnap(7.5, targets, 40, 10);
    expect(miss.snapped).toBe(false);
    expect(miss.snappedSec).toBe(7.5);
  });

  it('respects excludeSegmentId, excludeShortIndex, and Alt bypass', () => {
    const targets = collectSnapTargets({
      spans: sampleSpans,
      playheadSec: 20,
      chapterPauses: samplePauses,
      shorts: sampleShorts,
      excludeSegmentId: 'seg-002',
      excludeShortIndex: 0,
    });

    expect(applySnap(11.95, targets, 40, 10).snapped).toBe(false);
    expect(applySnap(10.48, targets, 40, 10).snapped).toBe(false);

    // Pause target still snaps when enabled, bypassed when disabled=true (Alt key).
    expect(applySnap(8.95, targets, 40, 10, false).snapped).toBe(true);
    const bypassed = applySnap(8.95, targets, 40, 10, true);
    expect(bypassed.snapped).toBe(false);
    expect(bypassed.snappedSec).toBe(8.95);
  });
});
