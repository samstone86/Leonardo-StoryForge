import { dbToLinear } from '@/services/previewAudio';
import type { ClipSegment, SegmentSpan } from '@/types/storyboard';

export const PRELOAD_LEAD_SECS = 1.5;
export const DRIFT_RESYNC_SECS = 0.35;
export const SEEK_COOLDOWN_MS = 400;
export const REVERSE_SEEK_INTERVAL_MS = 50;
export const END_CLAMP_EPSILON_SECS = 0.04;

export interface VideoSlotViewState {
  activeSlot: 0 | 1;
  showVideo: boolean;
  errorMessage: string | null;
}

export interface VideoSyncParams {
  timelineSec: number;
  spans: readonly SegmentSpan[];
  activeSpan: SegmentSpan | null;
  resolveAssetUrl: (relativePath: string) => string;
  isPlaying: boolean;
  shuttleRate: number;
  audioMuted: boolean;
  forceSeek: boolean;
  nowMs?: number;
}

export interface StoryforgePlaybackCallbacks {
  onSlotChange?: (state: VideoSlotViewState) => void;
  onError?: (message: string | null) => void;
}

interface SlotState {
  src: string;
  segmentId: string | null;
  lastSeekPerfMs: number;
  pendingSeekSec: number | null;
  lastError: string | null;
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function createEmptySlotState(): SlotState {
  return {
    src: '',
    segmentId: null,
    lastSeekPerfMs: -Infinity,
    pendingSeekSec: null,
    lastError: null,
  };
}

function isAbortError(err: unknown): boolean {
  return (
    (typeof DOMException !== 'undefined' &&
      err instanceof DOMException &&
      err.name === 'AbortError') ||
    (typeof err === 'object' &&
      err !== null &&
      'name' in err &&
      (err as { name?: unknown }).name === 'AbortError')
  );
}

function formatMediaError(video: HTMLVideoElement): string {
  const err = video.error;
  if (!err) {
    return 'Unknown video playback error.';
  }
  const detail = err.message?.trim();
  switch (err.code) {
    case 1:
      return detail || 'Video loading aborted.';
    case 2:
      return detail || 'Network or file read error while loading video.';
    case 3:
      return detail || 'Video decode error (corrupt file or unsupported stream).';
    case 4:
      return detail || 'Unsupported video format or codec (e.g. 10-bit HEVC).';
    default:
      return detail || `Video error code ${err.code}.`;
  }
}

/**
 * Computes the target playback timestamp inside a video clip element for `timelineSec`.
 *
 * Respects `in_sec`, `out_sec`, `speed`, and `loop`, and clamps non-endless seeks to
 * `[0, max(0, videoDurationSec - 0.04)]` so HTML5 `<video>` never locks on `ended`.
 */
export function computeTargetClipTime(
  span: SegmentSpan,
  clip: ClipSegment,
  timelineSec: number,
  videoDurationSec: number | undefined,
): number {
  const speed = Number.isFinite(clip.speed) && clip.speed > 0 ? clip.speed : 1;
  const inSec = Number.isFinite(clip.in_sec) && clip.in_sec >= 0 ? clip.in_sec : 0;
  const elapsed = Math.max(0, timelineSec - span.startSec);

  const hasValidVideoDur =
    typeof videoDurationSec === 'number' &&
    Number.isFinite(videoDurationSec) &&
    videoDurationSec > 0;

  let clipSpan = 0;
  if (clip.out_sec !== null && Number.isFinite(clip.out_sec) && clip.out_sec > inSec) {
    clipSpan = clip.out_sec - inSec;
  } else if (hasValidVideoDur && videoDurationSec > inSec) {
    clipSpan = videoDurationSec - inSec;
  } else if (span.durationSec > 0) {
    clipSpan = span.durationSec * speed;
  }

  const rawOffset = elapsed * speed;
  let target: number;
  if (clip.loop && clipSpan > 0.01) {
    target = inSec + (rawOffset % clipSpan);
  } else if (clipSpan > 0.01) {
    target = inSec + Math.min(rawOffset, clipSpan);
  } else {
    target = inSec + rawOffset;
  }

  if (hasValidVideoDur && videoDurationSec > END_CLAMP_EPSILON_SECS) {
    return clamp(target, 0, videoDurationSec - END_CLAMP_EPSILON_SECS);
  }
  return Math.max(0, target);
}

/**
 * Dual-`<video>` ping-pong playback engine for Leonardo StoryForge.
 *
 * Eliminates the 60 Hz seek-storm (never sets `currentTime` while `video.seeking` is true,
 * enforces a 400 ms drift-resync cooldown during forward playback), keeps both `<video>`
 * elements permanently mounted to preserve WebView2 autoplay activation, preloads the next
 * clip 1.5 s ahead of cuts, and surfaces codec/load errors cleanly.
 */
export class StoryforgePlaybackEngine {
  private videos: [HTMLVideoElement | null, HTMLVideoElement | null] = [null, null];
  private slots: [SlotState, SlotState] = [createEmptySlotState(), createEmptySlotState()];
  private activeSlot: 0 | 1 = 0;
  private showVideo = false;
  private activeError: string | null = null;
  private lastParams: VideoSyncParams | null = null;
  private readonly callbacks: StoryforgePlaybackCallbacks;

  constructor(callbacks: StoryforgePlaybackCallbacks = {}) {
    this.callbacks = callbacks;
  }

  attachVideos(videoA: HTMLVideoElement, videoB: HTMLVideoElement): void {
    this.videos = [videoA, videoB];
    this.emitSlotState();
  }

  getViewState(): VideoSlotViewState {
    return {
      activeSlot: this.activeSlot,
      showVideo: this.showVideo,
      errorMessage: this.activeError,
    };
  }

  clearError(): void {
    this.slots[this.activeSlot].lastError = null;
    if (this.activeError !== null) {
      this.activeError = null;
      this.callbacks.onError?.(null);
      this.emitSlotState();
    }
  }

  /**
   * Synchronously attempts to unlock autoplay on the active `<video>` during a user gesture
   * (Play button click or Spacebar press) so WebView2 permits seamless clip transitions.
   */
  unlockFromUserGesture(): void {
    const active = this.videos[this.activeSlot];
    if (!active || !this.showVideo || !this.slots[this.activeSlot].src) {
      return;
    }
    if (active.paused && active.readyState >= 2) {
      this.safePlay(active, this.activeSlot);
    }
  }

  /**
   * Synchronizes the two persistent `<video>` slots with the current timeline playhead.
   */
  sync(params: VideoSyncParams): void {
    this.lastParams = params;
    const nowMs = params.nowMs ?? performance.now();
    const activeSpan = params.activeSpan;
    const activeClip = activeSpan?.segment.type === 'clip' ? activeSpan.segment : null;
    const activeUrl = activeClip ? params.resolveAssetUrl(activeClip.path) : '';

    if (!activeSpan || !activeClip || activeUrl.length === 0) {
      this.pauseSlot(0);
      this.pauseSlot(1);
      this.setShowVideo(false, null);
      this.preloadNextClip(params, nowMs);
      return;
    }

    const inactiveSlot: 0 | 1 = this.activeSlot === 0 ? 1 : 0;
    const currentState = this.slots[this.activeSlot];
    const otherState = this.slots[inactiveSlot];

    // Swap immediately if the inactive slot already preloaded this clip URL.
    let swappedSlot = false;
    if (currentState.src !== activeUrl && otherState.src === activeUrl) {
      this.pauseSlot(this.activeSlot);
      this.activeSlot = inactiveSlot;
      swappedSlot = true;
    }

    const slotIdx = this.activeSlot;
    const video = this.videos[slotIdx];
    const state = this.slots[slotIdx];

    if (!video) {
      this.setShowVideo(false, null);
      return;
    }

    const switchedSrc = state.src !== activeUrl;
    if (switchedSrc) {
      this.loadUrlIntoSlot(slotIdx, activeUrl, activeClip.id);
    } else if (state.segmentId !== activeClip.id) {
      state.segmentId = activeClip.id;
    }

    // Ensure the inactive slot stays paused while not on screen.
    this.pauseSlot(slotIdx === 0 ? 1 : 0);

    const shuttleAbs = Math.max(0.1, Math.abs(params.shuttleRate));
    const baseSpeed =
      Number.isFinite(activeClip.speed) && activeClip.speed > 0 ? activeClip.speed : 1;
    const effectiveRate = clamp(baseSpeed * shuttleAbs, 0.1, 4);
    if (Math.abs(video.playbackRate - effectiveRate) > 0.005) {
      video.playbackRate = effectiveRate;
    }

    const shouldMute = activeClip.mute || params.audioMuted || params.shuttleRate !== 1;
    if (video.muted !== shouldMute) {
      video.muted = shouldMute;
    }

    const targetVolume = clamp(dbToLinear(activeClip.audio_gain_db), 0, 1);
    if (Math.abs(video.volume - targetVolume) > 0.01) {
      video.volume = targetVolume;
    }

    const shouldLoopNative = activeClip.loop && activeClip.out_sec === null;
    if (video.loop !== shouldLoopNative) {
      video.loop = shouldLoopNative;
    }

    const targetTime = computeTargetClipTime(
      activeSpan,
      activeClip,
      params.timelineSec,
      video.duration,
    );

    const isReverse = params.isPlaying && params.shuttleRate < 0;
    const isForwardPlaying = params.isPlaying && params.shuttleRate > 0;

    // Critical seek-storm guard: never overwrite `currentTime` while a seek is already in flight.
    if (!video.seeking) {
      if (video.readyState < 1) {
        state.pendingSeekSec = targetTime;
      } else if (params.forceSeek || switchedSrc) {
        this.performSeek(slotIdx, targetTime, nowMs);
      } else if (isReverse) {
        if (nowMs - state.lastSeekPerfMs >= REVERSE_SEEK_INTERVAL_MS) {
          this.performSeek(slotIdx, targetTime, nowMs);
        }
      } else if (isForwardPlaying) {
        const drift = Math.abs(video.currentTime - targetTime);
        const cooldownElapsed = nowMs - state.lastSeekPerfMs >= SEEK_COOLDOWN_MS;
        if (video.readyState >= 2 && drift > DRIFT_RESYNC_SECS && cooldownElapsed) {
          this.performSeek(slotIdx, targetTime, nowMs);
        }
      }
    } else if (params.forceSeek || switchedSrc) {
      // Remember the desired scrub destination to apply cleanly once the active seek settles.
      state.pendingSeekSec = targetTime;
    }

    if (isForwardPlaying) {
      if (video.paused && video.readyState >= 2) {
        this.safePlay(video, slotIdx);
      }
    } else if (!video.paused) {
      video.pause();
    }

    this.setShowVideo(true, state.lastError, swappedSlot);
    this.preloadNextClip(params, nowMs);
  }

  /**
   * Called from `<video>` `@loadedmetadata`, `@loadeddata`, and `@canplay`.
   * Applies any pending initial seek without interrupting an in-flight seek.
   */
  handleMediaReady(slotIdx: 0 | 1, nowMs?: number): void {
    const video = this.videos[slotIdx];
    const state = this.slots[slotIdx];
    if (!video || !state.src) {
      return;
    }

    if (state.pendingSeekSec !== null && !video.seeking && video.readyState >= 1) {
      const target =
        Number.isFinite(video.duration) && video.duration > END_CLAMP_EPSILON_SECS
          ? clamp(state.pendingSeekSec, 0, video.duration - END_CLAMP_EPSILON_SECS)
          : Math.max(0, state.pendingSeekSec);
      state.pendingSeekSec = null;
      this.performSeek(slotIdx, target, nowMs ?? performance.now());
    }

    const params = this.lastParams;
    if (
      slotIdx === this.activeSlot &&
      this.showVideo &&
      params?.isPlaying &&
      params.shuttleRate > 0 &&
      video.paused &&
      video.readyState >= 2
    ) {
      this.safePlay(video, slotIdx);
    }
  }

  /**
   * Called from `<video>` `@seeked` to flush a queued scrub destination if one arrived mid-seek.
   */
  handleMediaSeeked(slotIdx: 0 | 1, nowMs?: number): void {
    const video = this.videos[slotIdx];
    const state = this.slots[slotIdx];
    if (!video || state.pendingSeekSec === null) {
      return;
    }
    const target = state.pendingSeekSec;
    state.pendingSeekSec = null;
    if (Math.abs(video.currentTime - target) > 0.05) {
      this.performSeek(slotIdx, target, nowMs ?? performance.now());
    }
  }

  /**
   * Called from `<video>` `@error` to surface codec/load failures instead of freezing silently.
   */
  handleMediaError(slotIdx: 0 | 1): void {
    const video = this.videos[slotIdx];
    if (!video || !this.slots[slotIdx].src) {
      return;
    }
    const msg = formatMediaError(video);
    this.slots[slotIdx].lastError = msg;
    console.warn(`[StoryforgePlaybackEngine] slot ${slotIdx} error:`, msg);
    if (slotIdx === this.activeSlot && this.showVideo) {
      this.activeError = msg;
      this.callbacks.onError?.(msg);
      this.emitSlotState();
    }
  }

  dispose(): void {
    this.pauseSlot(0);
    this.pauseSlot(1);
    this.videos = [null, null];
    this.slots = [createEmptySlotState(), createEmptySlotState()];
    this.lastParams = null;
    this.showVideo = false;
    this.activeError = null;
  }

  private loadUrlIntoSlot(slotIdx: 0 | 1, url: string, segmentId: string): void {
    const video = this.videos[slotIdx];
    const state = this.slots[slotIdx];
    if (!video) {
      return;
    }
    state.src = url;
    state.segmentId = segmentId;
    state.lastSeekPerfMs = -Infinity;
    state.pendingSeekSec = null;
    state.lastError = null;

    video.src = url;
    if (typeof video.load === 'function') {
      video.load();
    }
  }

  private preloadNextClip(params: VideoSyncParams, nowMs: number): void {
    const inactiveIdx: 0 | 1 = this.activeSlot === 0 ? 1 : 0;
    const inactiveVideo = this.videos[inactiveIdx];
    if (!inactiveVideo) {
      return;
    }

    let nextClipSpan: SegmentSpan | null = null;
    for (const span of params.spans) {
      if (span.segment.type !== 'clip') {
        continue;
      }
      if (span.startSec > params.timelineSec + 0.001) {
        nextClipSpan = span;
        break;
      }
    }

    if (!nextClipSpan || nextClipSpan.startSec - params.timelineSec > PRELOAD_LEAD_SECS) {
      return;
    }

    const nextClip = nextClipSpan.segment as ClipSegment;
    const nextUrl = params.resolveAssetUrl(nextClip.path);
    if (!nextUrl) {
      return;
    }

    const inactiveState = this.slots[inactiveIdx];
    if (inactiveState.src !== nextUrl) {
      this.loadUrlIntoSlot(inactiveIdx, nextUrl, nextClip.id);
      inactiveState.pendingSeekSec = Math.max(0, nextClip.in_sec);
      inactiveVideo.pause();
      return;
    }

    if (!inactiveVideo.paused) {
      inactiveVideo.pause();
    }

    const targetIn = Math.max(0, nextClip.in_sec);
    if (
      !inactiveVideo.seeking &&
      inactiveVideo.readyState >= 1 &&
      Math.abs(inactiveVideo.currentTime - targetIn) > 0.1
    ) {
      this.performSeek(inactiveIdx, targetIn, nowMs);
    }
  }

  private performSeek(slotIdx: 0 | 1, targetSec: number, nowMs: number): void {
    const video = this.videos[slotIdx];
    if (!video) {
      return;
    }
    const state = this.slots[slotIdx];
    const safeTarget = Number.isFinite(targetSec) ? Math.max(0, targetSec) : 0;
    state.lastSeekPerfMs = nowMs;
    try {
      video.currentTime = safeTarget;
    } catch (err) {
      console.warn(`[StoryforgePlaybackEngine] slot ${slotIdx} seek error:`, err);
    }
  }

  private safePlay(video: HTMLVideoElement, slotIdx: 0 | 1): void {
    const maybePromise = video.play();
    if (maybePromise && typeof maybePromise.catch === 'function') {
      maybePromise.catch((err: unknown) => {
        if (isAbortError(err)) {
          return;
        }
        const detail =
          err instanceof Error && err.message.trim().length > 0
            ? err.message.trim()
            : 'Playback blocked by WebView.';
        this.slots[slotIdx].lastError = detail;
        if (slotIdx === this.activeSlot && this.showVideo) {
          this.activeError = detail;
          this.callbacks.onError?.(detail);
          this.emitSlotState();
        }
      });
    }
  }

  private pauseSlot(slotIdx: 0 | 1): void {
    const video = this.videos[slotIdx];
    if (video && !video.paused) {
      video.pause();
    }
  }

  private setShowVideo(show: boolean, error: string | null, forceEmit = false): void {
    const changed = this.showVideo !== show || this.activeError !== error;
    this.showVideo = show;
    this.activeError = error;
    if (changed) {
      this.callbacks.onError?.(error);
      this.emitSlotState();
    } else if (forceEmit) {
      this.emitSlotState();
    }
  }

  private emitSlotState(): void {
    this.callbacks.onSlotChange?.(this.getViewState());
  }
}
