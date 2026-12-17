import type { DuckingConfig } from '@/types/storyboard';

const TIME_EPSILON = 1e-6;
const MIN_GAIN_DB = -96;
const MAX_GAIN_DB = 24;

export interface SpeechInterval {
  startSec: number;
  endSec: number;
}

export interface DuckingKeyframe {
  timeSec: number;
  gainDb: number;
  gainLinear: number;
}

export interface PreviewAudioTrackConfig {
  voiceoverUrl: string | null;
  voiceoverGainDb: number;
  musicUrl: string | null;
  musicEnabled: boolean;
  musicGainDb: number;
  musicFadeInSec: number;
  musicFadeOutSec: number;
  ducking: DuckingConfig;
  speechIntervals: readonly SpeechInterval[];
  totalDurationSec: number;
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function sanitizeNonNegative(value: number): number {
  return Number.isFinite(value) && value > 0 ? value : 0;
}

/**
 * Converts a decibel gain value to a linear Web Audio amplitude multiplier.
 * Values at or below `-96 dB` (or `-Infinity`) map to `0`.
 */
export function dbToLinear(db: number): number {
  if (db === -Infinity || (Number.isFinite(db) && db <= MIN_GAIN_DB)) {
    return 0;
  }
  if (!Number.isFinite(db)) {
    return 1;
  }
  const clamped = clamp(db, MIN_GAIN_DB, MAX_GAIN_DB);
  return Math.pow(10, clamped / 20);
}

/**
 * Computes deterministic speech-aware music ducking keyframes across `[0, totalDurationSec]`.
 *
 * Mirrors `leonardo_core::audio_mix::compute_music_ducking` so live Web Audio preview
 * matches the rendered FFmpeg audio mix.
 */
export function computeLiveDuckingKeyframes(
  speechIntervals: readonly SpeechInterval[],
  duckingConfig: DuckingConfig,
  totalDurationSec: number,
): DuckingKeyframe[] {
  if (!Number.isFinite(totalDurationSec) || totalDurationSec <= 0) {
    return [];
  }

  const flatFull: DuckingKeyframe[] = [
    { timeSec: 0, gainDb: 0, gainLinear: 1 },
    { timeSec: totalDurationSec, gainDb: 0, gainLinear: 1 },
  ];

  if (!duckingConfig.enabled || speechIntervals.length === 0) {
    return flatFull;
  }

  const leadIn = sanitizeNonNegative(duckingConfig.lead_in_sec);
  const tailOut = sanitizeNonNegative(duckingConfig.tail_out_sec);
  const gapBridge = sanitizeNonNegative(duckingConfig.min_gap_bridge_sec);
  const rampSec = sanitizeNonNegative(duckingConfig.ramp_sec);
  const duckDb = Number.isFinite(duckingConfig.duck_db)
    ? clamp(duckingConfig.duck_db, MIN_GAIN_DB, MAX_GAIN_DB)
    : -12;
  const duckLinear = dbToLinear(duckDb);

  const expanded: Array<{ start: number; end: number }> = [];
  for (const interval of speechIntervals) {
    if (
      !Number.isFinite(interval.startSec) ||
      !Number.isFinite(interval.endSec) ||
      interval.endSec <= interval.startSec + TIME_EPSILON
    ) {
      continue;
    }
    const start = clamp(interval.startSec - leadIn, 0, totalDurationSec);
    const end = clamp(interval.endSec + tailOut, 0, totalDurationSec);
    if (end > start + TIME_EPSILON) {
      expanded.push({ start, end });
    }
  }

  if (expanded.length === 0) {
    return flatFull;
  }

  expanded.sort((a, b) => a.start - b.start || a.end - b.end);

  const merged: Array<{ start: number; end: number }> = [];
  for (const region of expanded) {
    const prev = merged[merged.length - 1];
    if (prev && region.start <= prev.end + gapBridge + TIME_EPSILON) {
      prev.end = Math.max(prev.end, region.end);
    } else {
      merged.push({ start: region.start, end: region.end });
    }
  }

  const raw: DuckingKeyframe[] = [];
  const firstRegion = merged[0];
  if (firstRegion && firstRegion.start > TIME_EPSILON) {
    raw.push({ timeSec: 0, gainDb: 0, gainLinear: 1 });
  }

  for (const region of merged) {
    const regionDur = Math.max(0, region.end - region.start);
    const hasStartRamp = region.start > TIME_EPSILON;
    const hasEndRamp = region.end + TIME_EPSILON < totalDurationSec;
    const maxRamp = hasStartRamp && hasEndRamp ? regionDur * 0.5 : regionDur;
    const effRamp = Math.min(rampSec, maxRamp);

    if (hasStartRamp && effRamp > TIME_EPSILON) {
      raw.push({ timeSec: region.start, gainDb: 0, gainLinear: 1 });
      raw.push({
        timeSec: region.start + effRamp,
        gainDb: duckDb,
        gainLinear: duckLinear,
      });
    } else {
      raw.push({ timeSec: region.start, gainDb: duckDb, gainLinear: duckLinear });
    }

    if (hasEndRamp && effRamp > TIME_EPSILON) {
      raw.push({
        timeSec: region.end - effRamp,
        gainDb: duckDb,
        gainLinear: duckLinear,
      });
      raw.push({ timeSec: region.end, gainDb: 0, gainLinear: 1 });
    } else {
      raw.push({ timeSec: region.end, gainDb: duckDb, gainLinear: duckLinear });
    }
  }

  const lastRegion = merged[merged.length - 1];
  if (lastRegion && lastRegion.end + TIME_EPSILON < totalDurationSec) {
    raw.push({ timeSec: totalDurationSec, gainDb: 0, gainLinear: 1 });
  }

  raw.sort((a, b) => a.timeSec - b.timeSec);

  const deduped: DuckingKeyframe[] = [];
  for (const kf of raw) {
    const prev = deduped[deduped.length - 1];
    if (prev && Math.abs(prev.timeSec - kf.timeSec) <= TIME_EPSILON) {
      deduped[deduped.length - 1] = kf;
    } else {
      deduped.push(kf);
    }
  }

  return deduped;
}

/**
 * Evaluates linear ducking gain at `timeSec` via piecewise-linear interpolation
 * between surrounding [`DuckingKeyframe`] points (matching Web Audio `linearRampToValueAtTime`).
 */
export function evaluateDuckingGainLinear(
  keyframes: readonly DuckingKeyframe[],
  timeSec: number,
): number {
  const first = keyframes[0];
  if (!first) {
    return 1;
  }
  const last = keyframes[keyframes.length - 1];
  if (!last || keyframes.length === 1) {
    return first.gainLinear;
  }

  const safeTime = Number.isFinite(timeSec) ? timeSec : 0;
  if (safeTime <= first.timeSec) {
    return first.gainLinear;
  }
  if (safeTime >= last.timeSec) {
    return last.gainLinear;
  }

  for (let i = 0; i < keyframes.length - 1; i += 1) {
    const k0 = keyframes[i];
    const k1 = keyframes[i + 1];
    if (!k0 || !k1) {
      continue;
    }
    if (safeTime >= k0.timeSec && safeTime <= k1.timeSec) {
      const span = k1.timeSec - k0.timeSec;
      if (span <= TIME_EPSILON) {
        return k1.gainLinear;
      }
      const ratio = (safeTime - k0.timeSec) / span;
      return k0.gainLinear + (k1.gainLinear - k0.gainLinear) * ratio;
    }
  }

  return last.gainLinear;
}

/**
 * Real-time Web Audio engine for simultaneous Voiceover + seamlessly looped Background Music
 * with live `GainNode` speech-ducking ramps and fade-in/fade-out envelopes.
 */
export class PreviewAudioEngine {
  private audioContext: AudioContext | null = null;
  private readonly bufferCache = new Map<string, AudioBuffer>();
  private voiceoverBuffer: AudioBuffer | null = null;
  private musicBuffer: AudioBuffer | null = null;

  private voiceoverSource: AudioBufferSourceNode | null = null;
  private voiceoverGain: GainNode | null = null;
  private musicSource: AudioBufferSourceNode | null = null;
  private musicGain: GainNode | null = null;

  private config: PreviewAudioTrackConfig | null = null;
  private duckingKeyframes: DuckingKeyframe[] = [];

  private playing = false;
  private muted = false;
  private playbackStartContextTime = 0;
  private playbackStartOffsetSec = 0;
  private pausedAtSec = 0;

  private ensureContext(): AudioContext | null {
    if (this.audioContext) {
      return this.audioContext;
    }
    if (typeof window === 'undefined') {
      return null;
    }
    const Ctor =
      window.AudioContext ??
      (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!Ctor) {
      return null;
    }
    this.audioContext = new Ctor();
    return this.audioContext;
  }

  private async decodeUrl(url: string): Promise<AudioBuffer | null> {
    const trimmed = url.trim();
    if (trimmed.length === 0) {
      return null;
    }
    const cached = this.bufferCache.get(trimmed);
    if (cached) {
      return cached;
    }
    const ctx = this.ensureContext();
    if (!ctx) {
      return null;
    }

    try {
      const response = await fetch(trimmed);
      if (!response.ok) {
        console.warn(`[previewAudio] Failed to fetch audio (${response.status}): ${trimmed}`);
        return null;
      }
      const arrayBuffer = await response.arrayBuffer();
      const decoded = await ctx.decodeAudioData(arrayBuffer);
      this.bufferCache.set(trimmed, decoded);
      return decoded;
    } catch (err) {
      console.warn(`[previewAudio] Failed to decode audio "${trimmed}":`, err);
      return null;
    }
  }

  private recomputeKeyframes(): void {
    if (!this.config) {
      this.duckingKeyframes = [];
      return;
    }
    const totalDur = this.resolveEffectiveDurationSec();
    this.duckingKeyframes = computeLiveDuckingKeyframes(
      this.config.speechIntervals,
      this.config.ducking,
      totalDur,
    );
  }

  private resolveEffectiveDurationSec(): number {
    const configured = this.config?.totalDurationSec ?? 0;
    const voDur = this.voiceoverBuffer?.duration ?? 0;
    return Math.max(configured, voDur);
  }

  private computeMusicEnvelopeGain(timeSec: number, totalDur: number): number {
    if (!this.config || !this.config.musicEnabled || this.muted) {
      return 0;
    }
    const baseLinear = dbToLinear(this.config.musicGainDb);
    const duckLinear = evaluateDuckingGainLinear(this.duckingKeyframes, timeSec);
    const fadeIn = sanitizeNonNegative(this.config.musicFadeInSec);
    const fadeOut = sanitizeNonNegative(this.config.musicFadeOutSec);

    const fadeInFactor =
      fadeIn > TIME_EPSILON && timeSec < fadeIn ? clamp(timeSec / fadeIn, 0, 1) : 1;
    const fadeOutStart = Math.max(0, totalDur - fadeOut);
    const fadeOutFactor =
      fadeOut > TIME_EPSILON && timeSec > fadeOutStart
        ? clamp((totalDur - timeSec) / fadeOut, 0, 1)
        : 1;

    return baseLinear * duckLinear * Math.min(fadeInFactor, fadeOutFactor);
  }

  private stopActiveNodes(): void {
    if (this.voiceoverSource) {
      try {
        this.voiceoverSource.stop();
        this.voiceoverSource.disconnect();
      } catch {
        // Ignore already-stopped AudioBufferSourceNode errors.
      }
      this.voiceoverSource = null;
    }
    if (this.voiceoverGain) {
      this.voiceoverGain.disconnect();
      this.voiceoverGain = null;
    }
    if (this.musicSource) {
      try {
        this.musicSource.stop();
        this.musicSource.disconnect();
      } catch {
        // Ignore already-stopped AudioBufferSourceNode errors.
      }
      this.musicSource = null;
    }
    if (this.musicGain) {
      this.musicGain.disconnect();
      this.musicGain = null;
    }
  }

  private scheduleMusicAutomation(
    gainNode: GainNode,
    ctxNow: number,
    fromSec: number,
    totalDur: number,
  ): void {
    gainNode.gain.cancelScheduledValues(ctxNow);
    const initialGain = this.computeMusicEnvelopeGain(fromSec, totalDur);
    gainNode.gain.setValueAtTime(initialGain, ctxNow);

    if (!this.config || !this.config.musicEnabled || this.muted) {
      return;
    }

    const fadeIn = sanitizeNonNegative(this.config.musicFadeInSec);
    const fadeOut = sanitizeNonNegative(this.config.musicFadeOutSec);
    const fadeOutStart = Math.max(0, totalDur - fadeOut);

    const sampleTimes: number[] = [];
    for (const kf of this.duckingKeyframes) {
      if (kf.timeSec > fromSec + TIME_EPSILON && kf.timeSec <= totalDur + TIME_EPSILON) {
        sampleTimes.push(Math.min(kf.timeSec, totalDur));
      }
    }
    if (fadeIn > fromSec + TIME_EPSILON && fadeIn < totalDur) {
      sampleTimes.push(fadeIn);
    }
    if (
      fadeOut > TIME_EPSILON &&
      fadeOutStart > fromSec + TIME_EPSILON &&
      fadeOutStart < totalDur
    ) {
      sampleTimes.push(fadeOutStart);
    }
    if (totalDur > fromSec + TIME_EPSILON) {
      sampleTimes.push(totalDur);
    }

    sampleTimes.sort((a, b) => a - b);

    let lastScheduled = fromSec;
    for (const targetSec of sampleTimes) {
      if (targetSec <= lastScheduled + TIME_EPSILON) {
        continue;
      }
      const targetContextTime = ctxNow + (targetSec - fromSec);
      const targetGain = this.computeMusicEnvelopeGain(targetSec, totalDur);
      gainNode.gain.linearRampToValueAtTime(targetGain, targetContextTime);
      lastScheduled = targetSec;
    }
  }

  /**
   * Loads and decodes (with URL caching) Voiceover and Background Music buffers and
   * prepares the live ducking automation envelope.
   */
  async loadTracks(config: PreviewAudioTrackConfig): Promise<void> {
    this.config = { ...config };

    const [voBuffer, musicBuffer] = await Promise.all([
      config.voiceoverUrl ? this.decodeUrl(config.voiceoverUrl) : Promise.resolve(null),
      config.musicUrl ? this.decodeUrl(config.musicUrl) : Promise.resolve(null),
    ]);

    this.voiceoverBuffer = voBuffer;
    this.musicBuffer = musicBuffer;
    this.recomputeKeyframes();

    if (this.playing) {
      const resumeSec = this.getCurrentTimeSec();
      await this.play(resumeSec);
    }
  }

  /**
   * Updates mix gains, fade parameters, or ducking rules without re-decoding buffers.
   */
  updateMixConfig(
    patch: Partial<Omit<PreviewAudioTrackConfig, 'voiceoverUrl' | 'musicUrl'>>,
  ): void {
    if (!this.config) {
      return;
    }
    this.config = { ...this.config, ...patch };
    this.recomputeKeyframes();

    if (this.playing && this.audioContext) {
      const now = this.audioContext.currentTime;
      const currentSec = this.getCurrentTimeSec();
      const totalDur = this.resolveEffectiveDurationSec();
      if (this.voiceoverGain) {
        const voGain = this.muted ? 0 : dbToLinear(this.config.voiceoverGainDb);
        this.voiceoverGain.gain.setValueAtTime(voGain, now);
      }
      if (this.musicGain) {
        this.scheduleMusicAutomation(this.musicGain, now, currentSec, totalDur);
      }
    }
  }

  /**
   * Starts synchronized Voiceover + seamlessly looped Background Music playback from `fromSec`.
   */
  async play(fromSec: number): Promise<void> {
    const safeFrom = Number.isFinite(fromSec) && fromSec > 0 ? fromSec : 0;
    this.stopActiveNodes();

    const ctx = this.ensureContext();
    if (!ctx) {
      this.pausedAtSec = safeFrom;
      this.playing = false;
      return;
    }

    if (ctx.state === 'suspended') {
      await ctx.resume();
    }

    const totalDur = this.resolveEffectiveDurationSec();
    const clampedFrom = totalDur > 0 ? Math.min(safeFrom, totalDur) : safeFrom;
    const remainingSec = totalDur > 0 ? Math.max(0, totalDur - clampedFrom) : 0;
    const now = ctx.currentTime;

    if (this.voiceoverBuffer && clampedFrom < this.voiceoverBuffer.duration) {
      const voSource = ctx.createBufferSource();
      voSource.buffer = this.voiceoverBuffer;
      const voGain = ctx.createGain();
      const voLinear = this.muted || !this.config ? 0 : dbToLinear(this.config.voiceoverGainDb);
      voGain.gain.setValueAtTime(voLinear, now);
      voSource.connect(voGain);
      voGain.connect(ctx.destination);
      voSource.start(now, clampedFrom);
      this.voiceoverSource = voSource;
      this.voiceoverGain = voGain;
    }

    if (
      this.musicBuffer &&
      this.musicBuffer.duration > TIME_EPSILON &&
      this.config?.musicEnabled &&
      remainingSec > TIME_EPSILON
    ) {
      const musicSource = ctx.createBufferSource();
      musicSource.buffer = this.musicBuffer;
      musicSource.loop = true;
      musicSource.loopStart = 0;
      musicSource.loopEnd = this.musicBuffer.duration;

      const musicGain = ctx.createGain();
      this.scheduleMusicAutomation(musicGain, now, clampedFrom, totalDur);

      musicSource.connect(musicGain);
      musicGain.connect(ctx.destination);

      const loopOffset = clampedFrom % this.musicBuffer.duration;
      musicSource.start(now, loopOffset, remainingSec);
      this.musicSource = musicSource;
      this.musicGain = musicGain;
    }

    this.playbackStartContextTime = now;
    this.playbackStartOffsetSec = clampedFrom;
    this.pausedAtSec = clampedFrom;
    this.playing = true;
  }

  pause(): void {
    if (this.playing) {
      this.pausedAtSec = this.getCurrentTimeSec();
    }
    this.stopActiveNodes();
    this.playing = false;
  }

  stop(): void {
    this.stopActiveNodes();
    this.playing = false;
    this.pausedAtSec = 0;
    this.playbackStartOffsetSec = 0;
  }

  setMuted(muted: boolean): void {
    this.muted = muted;
    if (this.playing && this.audioContext && this.config) {
      const now = this.audioContext.currentTime;
      const currentSec = this.getCurrentTimeSec();
      const totalDur = this.resolveEffectiveDurationSec();
      if (this.voiceoverGain) {
        this.voiceoverGain.gain.setValueAtTime(
          muted ? 0 : dbToLinear(this.config.voiceoverGainDb),
          now,
        );
      }
      if (this.musicGain) {
        this.scheduleMusicAutomation(this.musicGain, now, currentSec, totalDur);
      }
    }
  }

  getCurrentTimeSec(): number {
    if (!this.playing || !this.audioContext) {
      return this.pausedAtSec;
    }
    const elapsed = Math.max(0, this.audioContext.currentTime - this.playbackStartContextTime);
    const raw = this.playbackStartOffsetSec + elapsed;
    const totalDur = this.resolveEffectiveDurationSec();
    return totalDur > 0 ? Math.min(raw, totalDur) : raw;
  }

  isPlaying(): boolean {
    return this.playing;
  }

  getDuckingKeyframes(): readonly DuckingKeyframe[] {
    return this.duckingKeyframes;
  }

  dispose(): void {
    this.stop();
    this.bufferCache.clear();
    this.voiceoverBuffer = null;
    this.musicBuffer = null;
    this.config = null;
    this.duckingKeyframes = [];
    if (this.audioContext) {
      void this.audioContext.close().catch(() => {
        // Ignore close errors when AudioContext is already closed.
      });
      this.audioContext = null;
    }
  }
}
