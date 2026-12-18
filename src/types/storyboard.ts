/**
 * Shared TypeScript contract for Leonardo StoryForge.
 *
 * All StoryForge domain payloads mirror `storyforge-core` and `src-tauri` verbatim
 * (`snake_case`), while `TranscriptWord` and `TranscriptSegment` mirror `leonardo-core`
 * (`camelCase`).
 */

export interface Resolution {
  width: number;
  height: number;
}

export interface VoiceoverConfig {
  path: string;
  gain_db: number;
  transcript_path: string | null;
}

export interface DuckingConfig {
  enabled: boolean;
  duck_db: number;
  lead_in_sec: number;
  tail_out_sec: number;
  ramp_sec: number;
  min_gap_bridge_sec: number;
}

export interface MusicConfig {
  path: string;
  enabled: boolean;
  gain_db: number;
  fade_in_sec: number;
  fade_out_sec: number;
  crossfade_sec: number;
  ducking: DuckingConfig;
}

export type SubtitleStyle = 'karaoke' | 'classic';

export interface SubtitleConfig {
  style: SubtitleStyle;
  words_per_chunk: number;
  font_name: string;
  font_size: number;
  primary_color: string;
  highlight_color: string;
  outline_color: string;
  outline_width: number;
  margin_bottom: number;
  burn_in_16x9: boolean;
}

export type KenBurnsZoom = 'in' | 'out' | 'none';

export interface ClipSegment {
  id: string;
  type: 'clip';
  path: string;
  in_sec: number;
  out_sec: number | null;
  duration_sec: number | null;
  speed: number;
  loop: boolean;
  mute: boolean;
  audio_gain_db: number;
  label: string;
}

export interface ImageSegment {
  id: string;
  type: 'image';
  path: string;
  duration_sec: number;
  zoom: KenBurnsZoom;
  label: string;
}

export type Segment = ClipSegment | ImageSegment;

export interface ShortSpec {
  name: string;
  start_sec: number;
  end_sec: number;
  subtitle_style: SubtitleStyle | null;
}

export interface Storyboard {
  schema_version: number;
  title: string;
  fps: number;
  resolution: Resolution;
  auto_fit_last: boolean;
  voiceover: VoiceoverConfig;
  music: MusicConfig;
  subtitles: SubtitleConfig;
  segments: Segment[];
  shorts: ShortSpec[];
}

/** Word-level Whisper timestamp from `leonardo-core` (camelCase JSON). */
export interface TranscriptWord {
  text: string;
  startSecs: number;
  endSecs: number;
  isFiller: boolean;
}

/** Timed Whisper speech segment from `leonardo-core` (camelCase JSON). */
export interface TranscriptSegment {
  id: number;
  startSecs: number;
  endSecs: number;
  text: string;
  words: TranscriptWord[];
  excluded: boolean;
}

export interface ChapterPause {
  start_sec: number;
  end_sec: number;
  duration_sec: number;
  suggested_anchor_sec: number;
}

export interface TranscriptAnalysis {
  voiceover_path: string;
  duration_sec: number;
  language: string;
  model: string;
  srt_path: string;
  ass_path: string;
  chapter_pauses: ChapterPause[];
  segments: TranscriptSegment[];
}

export type ValidationSeverity = 'error' | 'warning';

export interface ValidationIssue {
  code: string;
  severity: ValidationSeverity;
  message: string;
  field: string | null;
}

export interface ValidationReport {
  valid: boolean;
  voiceover_sec: number | null;
  segments_total_sec: number;
  delta_sec: number | null;
  issues: ValidationIssue[];
}

export interface AppInfo {
  version: string;
  ffmpeg_license_notice: string;
  sidecar_available: boolean;
  available_encoders: string[];
  nvenc_available: boolean;
}

export type WhisperModelSize = 'tiny' | 'base' | 'small';

export interface WhisperStatus {
  binary_available: boolean;
  binary_path: string | null;
  installed_models: WhisperModelSize[];
  models_dir: string;
}

export type ImportedAssetKind = 'video' | 'image' | 'audio';

export interface ImportedAsset {
  relative_path: string;
  absolute_path: string;
  kind: ImportedAssetKind;
  duration_sec: number | null;
  width: number | null;
  height: number | null;
}

/** Compact peak-amplitude waveform envelope from `leonardo-core` (camelCase JSON). */
export interface AudioPeaks {
  sampleRateHz: number;
  peaksPerSec: number;
  durationSecs: number;
  values: number[];
}

export interface EpisodePayload {
  episode_dir: string;
  storyboard_path: string;
  storyboard: Storyboard;
  transcript: TranscriptAnalysis | null;
  validation: ValidationReport;
}

export interface RenderSummary {
  output_path: string;
  srt_path: string | null;
  encoder_used: string;
  duration_secs: number;
  segments_rendered: number;
  segments_cached: number;
}

export interface ShortOutput {
  name: string;
  output_path: string;
  encoder_used: string;
  duration_secs: number;
}

export interface ShortsRenderSummary {
  outputs: ShortOutput[];
}

export interface RenderAllSummary {
  main_video: RenderSummary;
  shorts: ShortsRenderSummary;
}

export interface JobProgressEvent {
  job_type: string;
  phase: string;
  percent: number;
  current_step: number;
  total_steps: number;
  current_item: string | null;
  cancelled: boolean;
}

export interface SegmentSpan {
  index: number;
  segment: Segment;
  startSec: number;
  endSec: number;
  durationSec: number;
}

export interface ActiveSubtitleWord {
  text: string;
  startSecs: number;
  endSecs: number;
  isActive: boolean;
}

export interface ActiveSubtitleChunk {
  style: SubtitleStyle;
  text: string;
  words: ActiveSubtitleWord[];
  activeWordIndex: number;
  startSecs: number;
  endSecs: number;
}

export type PreviewAspect = '16:9' | '9:16';
export type InspectorTab = 'segment' | 'audio' | 'shorts' | 'validation';

/**
 * Resolves the effective timeline duration (in seconds) of a single storyboard segment.
 *
 * - `image`: uses `duration_sec` (clamped >= 0).
 * - `clip`: uses explicit `duration_sec` when set and positive; otherwise computes
 *   `(out_sec - in_sec) / speed`, optionally falling back to a probed clip duration.
 */
export function resolveSegmentDuration(segment: Segment, fallbackClipDurationSec?: number): number {
  if (segment.type === 'image') {
    return Number.isFinite(segment.duration_sec) && segment.duration_sec > 0
      ? segment.duration_sec
      : 0;
  }

  if (
    segment.duration_sec !== null &&
    Number.isFinite(segment.duration_sec) &&
    segment.duration_sec > 0
  ) {
    return segment.duration_sec;
  }

  const speed = Number.isFinite(segment.speed) && segment.speed > 0 ? segment.speed : 1;
  const inSec = Number.isFinite(segment.in_sec) && segment.in_sec >= 0 ? segment.in_sec : 0;
  const effectiveOut =
    segment.out_sec !== null && Number.isFinite(segment.out_sec)
      ? segment.out_sec
      : fallbackClipDurationSec !== undefined && Number.isFinite(fallbackClipDurationSec)
        ? fallbackClipDurationSec
        : null;

  if (effectiveOut !== null && effectiveOut > inSec) {
    return (effectiveOut - inSec) / speed;
  }

  return 0;
}

/**
 * Computes sequential timeline spans (`[startSec, endSec)`) for an ordered list of segments.
 */
export function computeTimelineSpans(segments: readonly Segment[]): SegmentSpan[] {
  const spans: SegmentSpan[] = [];
  let cursor = 0;

  for (let index = 0; index < segments.length; index += 1) {
    const segment = segments[index];
    if (!segment) {
      continue;
    }
    const durationSec = resolveSegmentDuration(segment);
    const startSec = cursor;
    const endSec = startSec + durationSec;
    spans.push({
      index,
      segment,
      startSec,
      endSec,
      durationSec,
    });
    cursor = endSec;
  }

  return spans;
}

/**
 * Formats seconds as `MM:SS.d` for studio transport and timeline displays.
 */
export function formatTimecode(seconds: number): string {
  const safe = Number.isFinite(seconds) && seconds > 0 ? seconds : 0;
  const totalTenths = Math.round(safe * 10);
  const tenths = totalTenths % 10;
  const totalWholeSecs = Math.floor(totalTenths / 10);
  const mins = Math.floor(totalWholeSecs / 60);
  const secs = totalWholeSecs % 60;
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}.${tenths}`;
}

/**
 * Creates a clean default storyboard matching the `AGENTS.md` schema defaults.
 */
export function createDefaultStoryboard(title = 'Untitled Episode'): Storyboard {
  return {
    schema_version: 1,
    title,
    fps: 30,
    resolution: { width: 1920, height: 1080 },
    auto_fit_last: false,
    voiceover: {
      path: '',
      gain_db: 0,
      transcript_path: null,
    },
    music: {
      path: '',
      enabled: false,
      gain_db: -14,
      fade_in_sec: 1.5,
      fade_out_sec: 2.5,
      crossfade_sec: 2.0,
      ducking: {
        enabled: true,
        duck_db: -12,
        lead_in_sec: 0.25,
        tail_out_sec: 0.45,
        ramp_sec: 0.3,
        min_gap_bridge_sec: 1.2,
      },
    },
    subtitles: {
      style: 'karaoke',
      words_per_chunk: 3,
      font_name: 'Montserrat',
      font_size: 72,
      primary_color: '#FFFFFF',
      highlight_color: '#FACC15',
      outline_color: '#000000',
      outline_width: 4,
      margin_bottom: 320,
      burn_in_16x9: false,
    },
    segments: [],
    shorts: [],
  };
}
