import { describe, expect, it, vi } from 'vitest';
import {
  DRIFT_RESYNC_SECS,
  END_CLAMP_EPSILON_SECS,
  PRELOAD_LEAD_SECS,
  SEEK_COOLDOWN_MS,
  StoryforgePlaybackEngine,
  computeTargetClipTime,
  type VideoSlotViewState,
} from '@/services/storyforgePlayback';
import type { ClipSegment, ImageSegment, SegmentSpan } from '@/types/storyboard';

interface MockVideoHandle {
  el: HTMLVideoElement;
  seekCalls: number[];
  loadCount: number;
  playCount: number;
  pauseCount: number;
  setSeeking: (v: boolean) => void;
  setReadyState: (v: number) => void;
  setDuration: (v: number) => void;
  setRawCurrentTime: (v: number) => void;
  setError: (code: number, message?: string) => void;
}

function createMockVideo(): MockVideoHandle {
  const seekCalls: number[] = [];
  let loadCount = 0;
  let playCount = 0;
  let pauseCount = 0;
  let currentTimeValue = 0;
  let seekingValue = false;
  let readyStateValue = 4;
  let durationValue = 10;
  let pausedValue = true;
  let srcValue = '';
  let errorValue: { code: number; message: string } | null = null;

  const mock = {
    get currentTime() {
      return currentTimeValue;
    },
    set currentTime(val: number) {
      seekCalls.push(val);
      currentTimeValue = val;
    },
    get seeking() {
      return seekingValue;
    },
    get readyState() {
      return readyStateValue;
    },
    get duration() {
      return durationValue;
    },
    get paused() {
      return pausedValue;
    },
    get src() {
      return srcValue;
    },
    set src(val: string) {
      srcValue = val;
    },
    get error() {
      return errorValue;
    },
    playbackRate: 1,
    muted: false,
    volume: 1,
    loop: false,
    load: vi.fn(() => {
      loadCount += 1;
    }),
    play: vi.fn(() => {
      playCount += 1;
      pausedValue = false;
      return Promise.resolve();
    }),
    pause: vi.fn(() => {
      pauseCount += 1;
      pausedValue = true;
    }),
  };

  return {
    el: mock as unknown as HTMLVideoElement,
    seekCalls,
    get loadCount() {
      return loadCount;
    },
    get playCount() {
      return playCount;
    },
    get pauseCount() {
      return pauseCount;
    },
    setSeeking(v: boolean) {
      seekingValue = v;
    },
    setReadyState(v: number) {
      readyStateValue = v;
    },
    setDuration(v: number) {
      durationValue = v;
    },
    setRawCurrentTime(v: number) {
      currentTimeValue = v;
    },
    setError(code: number, message = '') {
      errorValue = { code, message };
    },
  };
}

function makeClip(overrides: Partial<ClipSegment> = {}): ClipSegment {
  return {
    id: 'clip-1',
    type: 'clip',
    path: 'assets/clip1.mp4',
    in_sec: 0,
    out_sec: null,
    duration_sec: 5,
    speed: 1,
    loop: false,
    mute: true,
    audio_gain_db: 0,
    label: 'Clip 1',
    ...overrides,
  };
}

function makeImage(overrides: Partial<ImageSegment> = {}): ImageSegment {
  return {
    id: 'img-1',
    type: 'image',
    path: 'assets/img1.png',
    duration_sec: 4,
    zoom: 'in',
    label: 'Image 1',
    ...overrides,
  };
}

function makeSpan(
  index: number,
  startSec: number,
  durationSec: number,
  segment: ClipSegment | ImageSegment,
): SegmentSpan {
  return {
    index,
    segment,
    startSec,
    endSec: startSec + durationSec,
    durationSec,
  };
}

describe('computeTargetClipTime', () => {
  it('applies speed multiplier and clamps non-loop clip to duration - 0.04', () => {
    const clip = makeClip({ speed: 0.5, loop: false, in_sec: 1, out_sec: null });
    const span = makeSpan(0, 0, 12, clip);

    expect(computeTargetClipTime(span, clip, 4, 10)).toBeCloseTo(3, 5);
    expect(computeTargetClipTime(span, clip, 30, 6)).toBeCloseTo(6 - END_CLAMP_EPSILON_SECS, 5);
  });

  it('wraps looped clips cleanly within [in_sec, out_sec]', () => {
    const clip = makeClip({ speed: 1, loop: true, in_sec: 2, out_sec: 6 });
    const span = makeSpan(0, 0, 20, clip);

    expect(computeTargetClipTime(span, clip, 0, 10)).toBeCloseTo(2, 5);
    expect(computeTargetClipTime(span, clip, 3.5, 10)).toBeCloseTo(5.5, 5);
    expect(computeTargetClipTime(span, clip, 5, 10)).toBeCloseTo(3, 5);
  });
});

describe('StoryforgePlaybackEngine', () => {
  it('never triggers a seek storm while video.seeking is true', () => {
    const videoA = createMockVideo();
    const videoB = createMockVideo();
    const engine = new StoryforgePlaybackEngine();
    engine.attachVideos(videoA.el, videoB.el);

    const clip = makeClip();
    const spans = [makeSpan(0, 0, 10, clip)];
    const resolveAssetUrl = (p: string) => `asset:///${p}`;

    // Initial load triggers 1 seek.
    engine.sync({
      timelineSec: 0,
      spans,
      activeSpan: spans[0]!,
      resolveAssetUrl,
      isPlaying: true,
      shuttleRate: 1,
      audioMuted: false,
      forceSeek: true,
      nowMs: 1000,
    });
    expect(videoA.seekCalls.length).toBe(1);

    // Simulate seek still in flight while 60 RAF ticks advance timelineSec past drift threshold.
    videoA.setSeeking(true);
    for (let frame = 1; frame <= 60; frame += 1) {
      engine.sync({
        timelineSec: frame * 0.05,
        spans,
        activeSpan: spans[0]!,
        resolveAssetUrl,
        isPlaying: true,
        shuttleRate: 1,
        audioMuted: false,
        forceSeek: false,
        nowMs: 1000 + frame * 16,
      });
    }

    expect(videoA.seekCalls.length).toBe(1);
  });

  it('enforces the 400 ms drift-resync cooldown during forward playback', () => {
    const videoA = createMockVideo();
    const videoB = createMockVideo();
    const engine = new StoryforgePlaybackEngine();
    engine.attachVideos(videoA.el, videoB.el);

    const clip = makeClip();
    const spans = [makeSpan(0, 0, 10, clip)];
    const resolveAssetUrl = (p: string) => `asset:///${p}`;

    engine.sync({
      timelineSec: 1.0,
      spans,
      activeSpan: spans[0]!,
      resolveAssetUrl,
      isPlaying: true,
      shuttleRate: 1,
      audioMuted: false,
      forceSeek: true,
      nowMs: 1000,
    });
    expect(videoA.seekCalls.length).toBe(1);

    // Huge drift, but cooldown has not elapsed yet.
    videoA.setRawCurrentTime(0);
    engine.sync({
      timelineSec: 1.0 + DRIFT_RESYNC_SECS + 0.5,
      spans,
      activeSpan: spans[0]!,
      resolveAssetUrl,
      isPlaying: true,
      shuttleRate: 1,
      audioMuted: false,
      forceSeek: false,
      nowMs: 1000 + SEEK_COOLDOWN_MS - 50,
    });
    expect(videoA.seekCalls.length).toBe(1);

    // After cooldown expires, resync triggers once.
    engine.sync({
      timelineSec: 1.0 + DRIFT_RESYNC_SECS + 0.5,
      spans,
      activeSpan: spans[0]!,
      resolveAssetUrl,
      isPlaying: true,
      shuttleRate: 1,
      audioMuted: false,
      forceSeek: false,
      nowMs: 1000 + SEEK_COOLDOWN_MS + 10,
    });
    expect(videoA.seekCalls.length).toBe(2);
  });

  it('preloads next clip 1.5 s ahead and swaps slots without reloading', () => {
    const videoA = createMockVideo();
    const videoB = createMockVideo();
    const slotChanges: VideoSlotViewState[] = [];
    const engine = new StoryforgePlaybackEngine({
      onSlotChange: (s) => slotChanges.push(s),
    });
    engine.attachVideos(videoA.el, videoB.el);

    const clip1 = makeClip({ id: 'c1', path: 'assets/c1.mp4', duration_sec: 5 });
    const clip2 = makeClip({ id: 'c2', path: 'assets/c2.mp4', duration_sec: 5, in_sec: 0.5 });
    const spans = [makeSpan(0, 0, 5, clip1), makeSpan(1, 5, 5, clip2)];
    const resolveAssetUrl = (p: string) => `asset:///${p}`;

    // Early inside clip 1: slot B stays unloaded.
    engine.sync({
      timelineSec: 1,
      spans,
      activeSpan: spans[0]!,
      resolveAssetUrl,
      isPlaying: true,
      shuttleRate: 1,
      audioMuted: false,
      forceSeek: true,
      nowMs: 100,
    });
    expect(videoA.loadCount).toBe(1);
    expect(videoB.loadCount).toBe(0);

    // Within preload window of clip 2: slot B preloads clip 2.
    engine.sync({
      timelineSec: 5 - PRELOAD_LEAD_SECS + 0.2,
      spans,
      activeSpan: spans[0]!,
      resolveAssetUrl,
      isPlaying: true,
      shuttleRate: 1,
      audioMuted: false,
      forceSeek: false,
      nowMs: 600,
    });
    expect(videoB.el.src).toBe('asset:///assets/c2.mp4');
    expect(videoB.loadCount).toBe(1);

    // Crossing the cut swaps directly to slot 1 without calling load() again on slot B.
    engine.sync({
      timelineSec: 5.05,
      spans,
      activeSpan: spans[1]!,
      resolveAssetUrl,
      isPlaying: true,
      shuttleRate: 1,
      audioMuted: false,
      forceSeek: false,
      nowMs: 1200,
    });
    expect(engine.getViewState().activeSlot).toBe(1);
    expect(videoB.loadCount).toBe(1);
    expect(slotChanges.some((s) => s.activeSlot === 1 && s.showVideo)).toBe(true);
  });

  it('hides video during image segments and surfaces media error messages', () => {
    const videoA = createMockVideo();
    const videoB = createMockVideo();
    const errors: Array<string | null> = [];
    const engine = new StoryforgePlaybackEngine({
      onError: (msg) => errors.push(msg),
    });
    engine.attachVideos(videoA.el, videoB.el);

    const clip = makeClip({ id: 'c1', path: 'assets/c1.mp4', duration_sec: 4 });
    const img = makeImage({ id: 'i1', duration_sec: 4 });
    const spans = [makeSpan(0, 0, 4, clip), makeSpan(1, 4, 4, img)];
    const resolveAssetUrl = (p: string) => `asset:///${p}`;

    engine.sync({
      timelineSec: 0,
      spans,
      activeSpan: spans[0]!,
      resolveAssetUrl,
      isPlaying: true,
      shuttleRate: 1,
      audioMuted: false,
      forceSeek: true,
      nowMs: 100,
    });
    expect(engine.getViewState().showVideo).toBe(true);

    // Trigger codec error on active slot.
    videoA.setError(4, 'Unsupported HEVC codec');
    engine.handleMediaError(0);
    expect(engine.getViewState().errorMessage).toBe('Unsupported HEVC codec');
    expect(errors).toContain('Unsupported HEVC codec');

    // Switch to image segment: hides video and pauses active slot.
    engine.sync({
      timelineSec: 5,
      spans,
      activeSpan: spans[1]!,
      resolveAssetUrl,
      isPlaying: true,
      shuttleRate: 1,
      audioMuted: false,
      forceSeek: false,
      nowMs: 500,
    });
    expect(engine.getViewState().showVideo).toBe(false);
    expect(videoA.el.paused).toBe(true);
  });
});
