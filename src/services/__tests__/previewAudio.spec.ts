import { describe, expect, it } from 'vitest';
import {
  computeLiveDuckingKeyframes,
  dbToLinear,
  evaluateDuckingGainLinear,
} from '@/services/previewAudio';
import type { DuckingConfig } from '@/types/storyboard';

const BASE_DUCKING: DuckingConfig = {
  enabled: true,
  duck_db: -12,
  lead_in_sec: 0.25,
  tail_out_sec: 0.45,
  ramp_sec: 0.3,
  min_gap_bridge_sec: 1.2,
};

describe('previewAudio ducking math', () => {
  it('converts dB to linear gain accurately', () => {
    expect(dbToLinear(0)).toBeCloseTo(1, 6);
    expect(dbToLinear(-20)).toBeCloseTo(0.1, 6);
    expect(dbToLinear(-6)).toBeCloseTo(0.501187, 5);
    expect(dbToLinear(-12)).toBeCloseTo(0.251189, 5);
    expect(dbToLinear(-96)).toBe(0);
    expect(dbToLinear(-Infinity)).toBe(0);
    expect(dbToLinear(Number.NaN)).toBe(1);
  });

  it('returns flat 0 dB keyframes when ducking is disabled or no speech exists', () => {
    const disabled = computeLiveDuckingKeyframes(
      [{ startSec: 2, endSec: 5 }],
      { ...BASE_DUCKING, enabled: false },
      10,
    );
    expect(disabled).toEqual([
      { timeSec: 0, gainDb: 0, gainLinear: 1 },
      { timeSec: 10, gainDb: 0, gainLinear: 1 },
    ]);

    const silent = computeLiveDuckingKeyframes([], BASE_DUCKING, 10);
    expect(silent).toHaveLength(2);
    expect(evaluateDuckingGainLinear(silent, 4.5)).toBeCloseTo(1, 6);
  });

  it('builds lead-in, tail-out, and linear ramps for a single speech interval', () => {
    const keyframes = computeLiveDuckingKeyframes(
      [{ startSec: 3.0, endSec: 6.0 }],
      BASE_DUCKING,
      12.0,
    );
    const duckLinear = dbToLinear(-12);

    // Expanded region: [2.75, 6.45], ramp = 0.3 -> down [2.75..3.05], up [6.15..6.45]
    expect(evaluateDuckingGainLinear(keyframes, 0)).toBeCloseTo(1, 6);
    expect(evaluateDuckingGainLinear(keyframes, 2.75)).toBeCloseTo(1, 6);
    expect(evaluateDuckingGainLinear(keyframes, 2.9)).toBeCloseTo((1 + duckLinear) / 2, 5);
    expect(evaluateDuckingGainLinear(keyframes, 3.05)).toBeCloseTo(duckLinear, 6);
    expect(evaluateDuckingGainLinear(keyframes, 4.5)).toBeCloseTo(duckLinear, 6);
    expect(evaluateDuckingGainLinear(keyframes, 6.15)).toBeCloseTo(duckLinear, 6);
    expect(evaluateDuckingGainLinear(keyframes, 6.3)).toBeCloseTo((1 + duckLinear) / 2, 5);
    expect(evaluateDuckingGainLinear(keyframes, 6.45)).toBeCloseTo(1, 6);
    expect(evaluateDuckingGainLinear(keyframes, 12.0)).toBeCloseTo(1, 6);
  });

  it('bridges short speech gaps <= min_gap_bridge_sec without pumping', () => {
    // First expanded ends at 4.0 + 0.45 = 4.45; second expanded starts at 5.2 - 0.25 = 4.95
    // Gap is 0.50s <= 1.2s -> must stay ducked continuously across the gap
    const keyframes = computeLiveDuckingKeyframes(
      [
        { startSec: 2.0, endSec: 4.0 },
        { startSec: 5.2, endSec: 7.0 },
      ],
      BASE_DUCKING,
      12.0,
    );
    const duckLinear = dbToLinear(-12);
    expect(evaluateDuckingGainLinear(keyframes, 4.7)).toBeCloseTo(duckLinear, 6);
  });

  it('recovers to 0 dB between speech intervals separated by > min_gap_bridge_sec', () => {
    // First expanded ends at 2.45; second expanded starts at 6.75 -> gap 4.3s > 1.2s
    const keyframes = computeLiveDuckingKeyframes(
      [
        { startSec: 1.0, endSec: 2.0 },
        { startSec: 7.0, endSec: 8.5 },
      ],
      BASE_DUCKING,
      12.0,
    );
    const duckLinear = dbToLinear(-12);
    expect(evaluateDuckingGainLinear(keyframes, 1.5)).toBeCloseTo(duckLinear, 6);
    expect(evaluateDuckingGainLinear(keyframes, 4.5)).toBeCloseTo(1, 6);
    expect(evaluateDuckingGainLinear(keyframes, 7.5)).toBeCloseTo(duckLinear, 6);
  });

  it('handles speech starting at 0s and reaching the end without stray ramps', () => {
    const keyframes = computeLiveDuckingKeyframes([{ startSec: 0, endSec: 10 }], BASE_DUCKING, 10);
    const duckLinear = dbToLinear(-12);
    expect(evaluateDuckingGainLinear(keyframes, 0)).toBeCloseTo(duckLinear, 6);
    expect(evaluateDuckingGainLinear(keyframes, 5)).toBeCloseTo(duckLinear, 6);
    expect(evaluateDuckingGainLinear(keyframes, 10)).toBeCloseTo(duckLinear, 6);
  });
});
