import { beforeEach, describe, expect, it } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import { computeActiveSubtitleChunk, useStoryforgeStore } from '@/stores/storyforgeStore';
import {
  computeTimelineSpans,
  createDefaultStoryboard,
  resolveSegmentDuration,
  type ClipSegment,
  type ImageSegment,
  type TranscriptAnalysis,
} from '@/types/storyboard';

function makeTranscript(): TranscriptAnalysis {
  return {
    voiceover_path: 'assets/voiceover.mp3',
    duration_sec: 20,
    language: 'en',
    model: 'base',
    srt_path: 'transcript.srt',
    ass_path: 'transcript.ass',
    chapter_pauses: [
      {
        start_sec: 6.0,
        end_sec: 8.0,
        duration_sec: 2.0,
        suggested_anchor_sec: 7.0,
      },
    ],
    segments: [
      {
        id: 0,
        startSecs: 0.5,
        endSecs: 5.5,
        text: 'Rome fell in four seventy six AD',
        excluded: false,
        words: [
          { text: 'Rome', startSecs: 0.5, endSecs: 1.1, isFiller: false },
          { text: 'fell', startSecs: 1.1, endSecs: 1.7, isFiller: false },
          { text: 'in', startSecs: 1.7, endSecs: 2.2, isFiller: false },
          { text: 'four', startSecs: 2.3, endSecs: 3.0, isFiller: false },
          { text: 'seventy', startSecs: 3.0, endSecs: 3.9, isFiller: false },
          { text: 'six', startSecs: 3.9, endSecs: 4.7, isFiller: false },
          { text: 'AD', startSecs: 4.7, endSecs: 5.5, isFiller: false },
        ],
      },
      {
        id: 1,
        startSecs: 8.5,
        endSecs: 11.0,
        text: 'Excluded line',
        excluded: true,
        words: [],
      },
    ],
  };
}

describe('storyboard duration & spans helpers', () => {
  it('resolves clip slow-motion, explicit duration, and image durations accurately', () => {
    const slowClip: ClipSegment = {
      id: 'seg-001',
      type: 'clip',
      path: 'assets/flow.mp4',
      in_sec: 1.0,
      out_sec: 6.0,
      duration_sec: null,
      speed: 0.5,
      loop: false,
      mute: true,
      audio_gain_db: 0,
      label: 'Slow Clip',
    };
    const explicitClip: ClipSegment = {
      ...slowClip,
      id: 'seg-002',
      duration_sec: 7.5,
      loop: true,
    };
    const still: ImageSegment = {
      id: 'seg-003',
      type: 'image',
      path: 'assets/still.png',
      duration_sec: 4.5,
      zoom: 'in',
      label: 'Still',
    };

    expect(resolveSegmentDuration(slowClip)).toBeCloseTo(10.0, 5);
    expect(resolveSegmentDuration(explicitClip)).toBeCloseTo(7.5, 5);
    expect(resolveSegmentDuration(still)).toBeCloseTo(4.5, 5);

    const spans = computeTimelineSpans([slowClip, explicitClip, still]);
    expect(spans).toHaveLength(3);
    expect(spans[0]).toMatchObject({ startSec: 0, endSec: 10, durationSec: 10 });
    expect(spans[1]).toMatchObject({ startSec: 10, endSec: 17.5, durationSec: 7.5 });
    expect(spans[2]).toMatchObject({ startSec: 17.5, endSec: 22, durationSec: 4.5 });
  });
});

describe('useStoryforgeStore', () => {
  beforeEach(() => {
    setActivePinia(createPinia());
  });

  it('adds, reorders, duplicates, and removes segments while keeping spans in sync', () => {
    const store = useStoryforgeStore();
    store.episodeDir = 'C:/episodes/rome';
    store.storyboard = createDefaultStoryboard('Rome 476');

    const seg1 = store.addSegmentFromAsset({
      relative_path: 'assets/intro.mp4',
      absolute_path: 'C:/episodes/rome/assets/intro.mp4',
      kind: 'video',
      duration_sec: 5,
      width: 1920,
      height: 1080,
    });
    const seg2 = store.addSegmentFromAsset({
      relative_path: 'assets/map.png',
      absolute_path: 'C:/episodes/rome/assets/map.png',
      kind: 'image',
      duration_sec: null,
      width: 1920,
      height: 1080,
    });

    expect(seg1?.id).toBe('seg-001');
    expect(seg2?.id).toBe('seg-002');
    expect(store.totalDurationSec).toBeCloseTo(11, 5);

    store.reorderSegments(0, 1);
    expect(store.storyboard.segments.map((s) => s.id)).toEqual(['seg-002', 'seg-001']);
    expect(store.segmentSpans[0]?.startSec).toBe(0);
    expect(store.segmentSpans[0]?.endSec).toBe(6);
    expect(store.segmentSpans[1]?.startSec).toBe(6);
    expect(store.segmentSpans[1]?.endSec).toBe(11);

    store.seekTo(7.5);
    expect(store.activeSegmentSpan?.segment.id).toBe('seg-001');

    const dup = store.duplicateSegment('seg-002');
    expect(dup?.id).toBe('seg-003');
    expect(store.storyboard.segments.map((s) => s.id)).toEqual(['seg-002', 'seg-003', 'seg-001']);

    store.removeSegment('seg-003');
    expect(store.storyboard.segments.map((s) => s.id)).toEqual(['seg-002', 'seg-001']);
  });

  it('creates, updates, and removes 9:16 Shorts with clamped playhead defaults', () => {
    const store = useStoryforgeStore();
    store.episodeDir = 'C:/episodes/rome';
    store.storyboard = createDefaultStoryboard('Rome 476');
    store.transcript = makeTranscript(); // 20s duration

    store.seekTo(4.0);
    const first = store.addShort();
    expect(first).toEqual({
      name: 'short-01',
      start_sec: 4,
      end_sec: 19,
      subtitle_style: null,
    });

    const second = store.addShort(10, 20);
    expect(second?.name).toBe('short-02');
    expect(store.storyboard.shorts).toHaveLength(2);

    store.updateShort(0, { name: 'hook-rome', subtitle_style: 'classic' });
    expect(store.storyboard.shorts[0]?.name).toBe('hook-rome');
    expect(store.storyboard.shorts[0]?.subtitle_style).toBe('classic');

    store.removeShort(0);
    expect(store.storyboard.shorts.map((s) => s.name)).toEqual(['short-02']);
  });

  it('computes karaoke 2-4 word active chunks and classic fallback subtitles accurately', () => {
    const store = useStoryforgeStore();
    store.episodeDir = 'C:/episodes/rome';
    store.storyboard = createDefaultStoryboard('Rome 476');
    store.transcript = makeTranscript();

    // Chunk 1: ["Rome", "fell", "in"] -> at 1.3s active word is "fell" (index 1)
    store.seekTo(1.3);
    const chunk1 = store.activeSubtitleChunk;
    expect(chunk1?.style).toBe('karaoke');
    expect(chunk1?.words.map((w) => w.text)).toEqual(['Rome', 'fell', 'in']);
    expect(chunk1?.activeWordIndex).toBe(1);
    expect(chunk1?.words[1]?.isActive).toBe(true);
    expect(chunk1?.words[0]?.isActive).toBe(false);

    // Chunk 2: ["four", "seventy", "six"] -> at 3.5s active word is "seventy" (index 1)
    store.seekTo(3.5);
    const chunk2 = store.activeSubtitleChunk;
    expect(chunk2?.words.map((w) => w.text)).toEqual(['four', 'seventy', 'six']);
    expect(chunk2?.activeWordIndex).toBe(1);

    // Chunk 3: ["AD"] -> at 5.0s active word is "AD" (index 0)
    store.seekTo(5.0);
    const chunk3 = store.activeSubtitleChunk;
    expect(chunk3?.words.map((w) => w.text)).toEqual(['AD']);
    expect(chunk3?.activeWordIndex).toBe(0);

    // Silence gap -> null
    store.seekTo(7.0);
    expect(store.activeSubtitleChunk).toBeNull();

    // Excluded segment -> null
    store.seekTo(9.5);
    expect(store.activeSubtitleChunk).toBeNull();

    // 9:16 Short subtitle_style override to classic
    store.addShort(0, 6);
    store.updateShort(0, { subtitle_style: 'classic' });
    store.previewAspect = '9:16';
    store.seekTo(1.3);
    const classicChunk = store.activeSubtitleChunk;
    expect(classicChunk?.style).toBe('classic');
    expect(classicChunk?.activeWordIndex).toBe(-1);
    expect(classicChunk?.text).toBe('Rome fell in four seventy six AD');

    // Direct pure helper check with words_per_chunk = 2
    const twoWordChunk = computeActiveSubtitleChunk(
      store.transcript,
      { ...store.storyboard.subtitles, style: 'karaoke', words_per_chunk: 2 },
      2.6,
    );
    expect(twoWordChunk?.words.map((w) => w.text)).toEqual(['in', 'four']);
    expect(twoWordChunk?.activeWordIndex).toBe(1);
  });
});
