import { computed, ref } from 'vue';
import { defineStore } from 'pinia';
import type { UnlistenFn } from '@tauri-apps/api/event';
import { t } from '@/i18n';
import {
  analyzeVoiceover,
  cancelActiveJob,
  downloadWhisperModel,
  formatIpcError,
  getAppInfo,
  getAssetThumbnail,
  getAudioPeaks,
  getWhisperStatus,
  importMediaAssets,
  initEpisode,
  isTauriRuntime,
  listenJobProgress,
  loadEpisode,
  openPathInExplorer,
  pickDirectory,
  pickMediaFiles,
  renderAll,
  renderMainVideo,
  renderShorts,
  saveStoryboard,
  toAssetUrl,
  validateStoryboard,
} from '@/services/api';
import {
  computeTimelineSpans,
  type ActiveSubtitleChunk,
  type ActiveSubtitleWord,
  type AppInfo,
  type AudioPeaks,
  type ClipSegment,
  type EpisodePayload,
  type ImageSegment,
  type ImportedAsset,
  type InspectorTab,
  type JobProgressEvent,
  type PreviewAspect,
  type RenderSummary,
  type Segment,
  type SegmentSpan,
  type ShortSpec,
  type ShortsRenderSummary,
  type Storyboard,
  type SubtitleConfig,
  type SubtitleStyle,
  type TranscriptAnalysis,
  type TranscriptSegment,
  type ValidationReport,
  type WhisperModelSize,
  type WhisperStatus,
} from '@/types/storyboard';

const SUBTITLE_TIME_EPSILON = 1e-3;

function round2(value: number): number {
  return Math.round(value * 100) / 100;
}

function stripExtension(pathStr: string): string {
  const parts = pathStr.split(/[\\/]/);
  const basename = parts[parts.length - 1] ?? pathStr;
  const dotIdx = basename.lastIndexOf('.');
  return dotIdx > 0 ? basename.slice(0, dotIdx) : basename;
}

function nextUniqueSegmentId(segments: readonly Segment[]): string {
  let maxNum = 0;
  for (const seg of segments) {
    const match = /^seg-(\d+)$/.exec(seg.id);
    if (match?.[1]) {
      const parsed = Number.parseInt(match[1], 10);
      if (Number.isFinite(parsed) && parsed > maxNum) {
        maxNum = parsed;
      }
    }
  }
  const existing = new Set(segments.map((s) => s.id));
  let candidateNum = Math.max(maxNum + 1, segments.length + 1);
  let candidate = `seg-${String(candidateNum).padStart(3, '0')}`;
  while (existing.has(candidate)) {
    candidateNum += 1;
    candidate = `seg-${String(candidateNum).padStart(3, '0')}`;
  }
  return candidate;
}

function nextUniqueShortName(shorts: readonly ShortSpec[]): string {
  const existing = new Set(shorts.map((s) => s.name));
  let index = shorts.length + 1;
  let candidate = `short-${String(index).padStart(2, '0')}`;
  while (existing.has(candidate)) {
    index += 1;
    candidate = `short-${String(index).padStart(2, '0')}`;
  }
  return candidate;
}

function normalizeStoryboard(sb: Storyboard): Storyboard {
  return {
    ...sb,
    voiceover: {
      path: sb.voiceover.path ?? '',
      gain_db: sb.voiceover.gain_db ?? 0,
      transcript_path: sb.voiceover.transcript_path ?? null,
    },
    music: {
      ...sb.music,
      path: sb.music.path ?? '',
    },
    segments: sb.segments.map((seg) => ({
      ...seg,
      label: seg.label ?? '',
    })),
    shorts: sb.shorts.map((short) => ({
      ...short,
      subtitle_style: short.subtitle_style ?? null,
    })),
  };
}

function findActiveTranscriptSegment(
  segments: readonly TranscriptSegment[],
  currentTimeSec: number,
): TranscriptSegment | null {
  for (const seg of segments) {
    if (seg.excluded) {
      continue;
    }
    if (
      currentTimeSec >= seg.startSecs - SUBTITLE_TIME_EPSILON &&
      currentTimeSec <= seg.endSecs + SUBTITLE_TIME_EPSILON
    ) {
      return seg;
    }
  }
  return null;
}

/**
 * Pure helper computing the active live-preview subtitle chunk at `currentTimeSec`:
 * - `karaoke`: groups Whisper words into 2..4 word chunks and identifies `activeWordIndex`.
 * - `classic`: returns the active segment's clean text with `activeWordIndex = -1`.
 */
export function computeActiveSubtitleChunk(
  transcript: TranscriptAnalysis | null,
  subtitleConfig: SubtitleConfig | null,
  currentTimeSec: number,
  styleOverride?: SubtitleStyle | null,
): ActiveSubtitleChunk | null {
  if (!transcript || transcript.segments.length === 0 || !Number.isFinite(currentTimeSec)) {
    return null;
  }

  const activeSeg = findActiveTranscriptSegment(transcript.segments, currentTimeSec);
  if (!activeSeg) {
    return null;
  }

  const style: SubtitleStyle = styleOverride ?? subtitleConfig?.style ?? 'karaoke';
  const configuredChunkSize = subtitleConfig?.words_per_chunk ?? 3;
  const wordsPerChunk = Math.max(2, Math.min(4, Math.round(configuredChunkSize)));

  if (style === 'classic' || activeSeg.words.length === 0) {
    const cleanText = activeSeg.text.trim();
    if (cleanText.length === 0) {
      return null;
    }
    const words: ActiveSubtitleWord[] = activeSeg.words.map((w) => ({
      text: w.text.trim(),
      startSecs: w.startSecs,
      endSecs: w.endSecs,
      isActive: false,
    }));
    return {
      style,
      text: cleanText,
      words,
      activeWordIndex: -1,
      startSecs: activeSeg.startSecs,
      endSecs: activeSeg.endSecs,
    };
  }

  const chunks: Array<typeof activeSeg.words> = [];
  for (let i = 0; i < activeSeg.words.length; i += wordsPerChunk) {
    chunks.push(activeSeg.words.slice(i, i + wordsPerChunk));
  }

  let selectedChunk = chunks[0];
  for (const chunk of chunks) {
    const firstWord = chunk[0];
    const lastWord = chunk[chunk.length - 1];
    if (!firstWord || !lastWord) {
      continue;
    }
    if (
      currentTimeSec >= firstWord.startSecs - SUBTITLE_TIME_EPSILON &&
      currentTimeSec <= lastWord.endSecs + SUBTITLE_TIME_EPSILON
    ) {
      selectedChunk = chunk;
      break;
    }
    if (currentTimeSec >= firstWord.startSecs) {
      selectedChunk = chunk;
    }
  }

  if (!selectedChunk || selectedChunk.length === 0) {
    return null;
  }

  let activeWordIndex = 0;
  for (let i = 0; i < selectedChunk.length; i += 1) {
    const word = selectedChunk[i];
    if (!word) {
      continue;
    }
    if (
      currentTimeSec >= word.startSecs - SUBTITLE_TIME_EPSILON &&
      currentTimeSec <= word.endSecs + SUBTITLE_TIME_EPSILON
    ) {
      activeWordIndex = i;
      break;
    }
    if (currentTimeSec >= word.startSecs) {
      activeWordIndex = i;
    }
  }

  const words: ActiveSubtitleWord[] = selectedChunk.map((w, idx) => ({
    text: w.text.trim(),
    startSecs: w.startSecs,
    endSecs: w.endSecs,
    isActive: idx === activeWordIndex,
  }));

  const chunkFirst = selectedChunk[0];
  const chunkLast = selectedChunk[selectedChunk.length - 1];

  return {
    style: 'karaoke',
    text: words.map((w) => w.text).join(' '),
    words,
    activeWordIndex,
    startSecs: chunkFirst?.startSecs ?? activeSeg.startSecs,
    endSecs: chunkLast?.endSecs ?? activeSeg.endSecs,
  };
}

export const useStoryforgeStore = defineStore('storyforge', () => {
  // Environment & runtime state
  const appInfo = ref<AppInfo | null>(null);
  const whisperStatus = ref<WhisperStatus | null>(null);

  // Active episode state
  const episodeDir = ref<string | null>(null);
  const storyboardPath = ref<string | null>(null);
  const storyboard = ref<Storyboard | null>(null);
  const transcript = ref<TranscriptAnalysis | null>(null);
  const validation = ref<ValidationReport | null>(null);
  const isDirty = ref<boolean>(false);

  // Selection & transport state
  const selectedSegmentId = ref<string | null>(null);
  const selectedShortName = ref<string | null>(null);
  const currentTimeSec = ref<number>(0);
  const isPlaying = ref<boolean>(false);
  const shuttleRate = ref<number>(1);
  const previewAspect = ref<PreviewAspect>('16:9');

  // Cached waveforms and segment thumbnails (keyed by storyboard-relative path)
  const audioPeaksByPath = ref<Record<string, AudioPeaks>>({});
  const thumbnailsByPath = ref<Record<string, string>>({});
  const inFlightPeaks = new Set<string>();
  const inFlightThumbs = new Set<string>();
  let autoSaveTimer: ReturnType<typeof setTimeout> | null = null;

  // Render & UI options
  const useNvenc = ref<boolean>(false);
  const noCache = ref<boolean>(false);
  const isBusy = ref<boolean>(false);
  const busyLabel = ref<string>('');
  const progress = ref<JobProgressEvent | null>(null);
  const errorMessage = ref<string | null>(null);
  const statusMessage = ref<string | null>(null);
  const lastRenderSummary = ref<RenderSummary | null>(null);
  const lastShortsSummary = ref<ShortsRenderSummary | null>(null);
  const transcriptDrawerOpen = ref<boolean>(false);
  const inspectorTab = ref<InspectorTab>('segment');
  const whisperModalOpen = ref<boolean>(false);

  let unlistenProgress: UnlistenFn | null = null;

  // Computed getters
  const hasEpisode = computed<boolean>(
    () => episodeDir.value !== null && storyboard.value !== null,
  );

  const segmentSpans = computed<SegmentSpan[]>(() => {
    if (!storyboard.value) {
      return [];
    }
    return computeTimelineSpans(storyboard.value.segments);
  });

  const totalDurationSec = computed<number>(() => {
    const spans = segmentSpans.value;
    const lastSpan = spans[spans.length - 1];
    const segmentsTotal = lastSpan ? lastSpan.endSec : 0;
    const transcriptDur = transcript.value?.duration_sec ?? 0;
    const validationVoDur = validation.value?.voiceover_sec ?? 0;
    return Math.max(segmentsTotal, transcriptDur, validationVoDur);
  });

  const activeSegmentSpan = computed<SegmentSpan | null>(() => {
    const spans = segmentSpans.value;
    if (spans.length === 0) {
      return null;
    }
    const time = currentTimeSec.value;
    for (const span of spans) {
      if (time >= span.startSec && time < span.endSec) {
        return span;
      }
    }
    const last = spans[spans.length - 1];
    if (last && time >= last.startSec) {
      return last;
    }
    return spans[0] ?? null;
  });

  const selectedSegment = computed<Segment | null>(() => {
    if (!storyboard.value || !selectedSegmentId.value) {
      return null;
    }
    return storyboard.value.segments.find((s) => s.id === selectedSegmentId.value) ?? null;
  });

  const activeSubtitleChunk = computed<ActiveSubtitleChunk | null>(() => {
    if (!storyboard.value) {
      return null;
    }
    let styleOverride: SubtitleStyle | null = null;
    if (previewAspect.value === '9:16') {
      const selectedShort = selectedShortName.value
        ? storyboard.value.shorts.find((s) => s.name === selectedShortName.value)
        : null;
      const matchingShort =
        selectedShort &&
        currentTimeSec.value >= selectedShort.start_sec &&
        currentTimeSec.value <= selectedShort.end_sec
          ? selectedShort
          : storyboard.value.shorts.find(
              (s) => currentTimeSec.value >= s.start_sec && currentTimeSec.value <= s.end_sec,
            );
      if (matchingShort?.subtitle_style) {
        styleOverride = matchingShort.subtitle_style;
      }
    }
    return computeActiveSubtitleChunk(
      transcript.value,
      storyboard.value.subtitles,
      currentTimeSec.value,
      styleOverride,
    );
  });

  function applyEpisodePayload(payload: EpisodePayload): void {
    episodeDir.value = payload.episode_dir;
    storyboardPath.value = payload.storyboard_path;
    storyboard.value = normalizeStoryboard(payload.storyboard);
    transcript.value = payload.transcript;
    validation.value = payload.validation;
    isDirty.value = false;
    isPlaying.value = false;
    shuttleRate.value = 1;
    currentTimeSec.value = 0;
    lastRenderSummary.value = null;
    lastShortsSummary.value = null;
    audioPeaksByPath.value = {};
    thumbnailsByPath.value = {};
    inFlightPeaks.clear();
    inFlightThumbs.clear();
    if (autoSaveTimer !== null) {
      clearTimeout(autoSaveTimer);
      autoSaveTimer = null;
    }

    const firstSegment = storyboard.value.segments[0];
    selectedSegmentId.value = firstSegment ? firstSegment.id : null;
    const firstShort = storyboard.value.shorts[0];
    selectedShortName.value = firstShort ? firstShort.name : null;
  }

  function clearError(): void {
    errorMessage.value = null;
  }

  function clearStatus(): void {
    statusMessage.value = null;
  }

  function setPlaying(playing: boolean): void {
    isPlaying.value = playing;
    if (!playing) {
      shuttleRate.value = 1;
    }
  }

  function shuttleBackward(): void {
    if (!isPlaying.value || shuttleRate.value > 0) {
      shuttleRate.value = -1;
      isPlaying.value = true;
    } else if (shuttleRate.value > -2) {
      shuttleRate.value = -2;
    }
  }

  function shuttleStop(): void {
    shuttleRate.value = 1;
    isPlaying.value = false;
  }

  function shuttleForward(): void {
    if (!isPlaying.value || shuttleRate.value < 0) {
      shuttleRate.value = 1;
      isPlaying.value = true;
    } else if (shuttleRate.value < 2) {
      shuttleRate.value = 2;
    }
  }

  function stepToAdjacentCut(direction: -1 | 1): void {
    const epsilon = 0.05;
    const points = new Set<number>([0]);
    for (const span of segmentSpans.value) {
      points.add(round2(span.startSec));
      points.add(round2(span.endSec));
    }
    for (const pause of transcript.value?.chapter_pauses ?? []) {
      points.add(round2(pause.suggested_anchor_sec));
    }
    if (totalDurationSec.value > 0) {
      points.add(round2(totalDurationSec.value));
    }
    const sorted = Array.from(points).sort((a, b) => a - b);
    const now = currentTimeSec.value;
    if (direction < 0) {
      let target = 0;
      for (const pt of sorted) {
        if (pt < now - epsilon) {
          target = pt;
        } else {
          break;
        }
      }
      seekTo(target);
    } else {
      for (const pt of sorted) {
        if (pt > now + epsilon) {
          seekTo(pt);
          return;
        }
      }
      if (totalDurationSec.value > 0) {
        seekTo(totalDurationSec.value);
      }
    }
  }

  function scheduleAutoSave(delayMs = 450): void {
    if (!isTauriRuntime() || !episodeDir.value || !storyboard.value) {
      return;
    }
    if (autoSaveTimer !== null) {
      clearTimeout(autoSaveTimer);
    }
    autoSaveTimer = setTimeout(() => {
      autoSaveTimer = null;
      if (isDirty.value && episodeDir.value && storyboard.value) {
        void saveCurrentStoryboard();
      }
    }, delayMs);
  }

  function trimSegmentDuration(id: string, newDurationSec: number): void {
    if (!Number.isFinite(newDurationSec)) {
      return;
    }
    const clamped = round2(Math.max(0.25, newDurationSec));
    updateSegment(id, { duration_sec: clamped });
  }

  function resizeShortRange(index: number, startSec: number, endSec: number): void {
    if (!Number.isFinite(startSec) || !Number.isFinite(endSec)) {
      return;
    }
    const safeStart = round2(Math.max(0, startSec));
    const safeEnd = round2(Math.max(safeStart + 0.5, endSec));
    updateShort(index, { start_sec: safeStart, end_sec: safeEnd });
  }

  async function loadAudioPeaks(relativePath: string): Promise<AudioPeaks | null> {
    const trimmed = relativePath.trim();
    if (!isTauriRuntime() || !episodeDir.value || trimmed.length === 0) {
      return null;
    }
    const existing = audioPeaksByPath.value[trimmed];
    if (existing) {
      return existing;
    }
    if (inFlightPeaks.has(trimmed)) {
      return null;
    }

    const activeDir = episodeDir.value;
    inFlightPeaks.add(trimmed);
    try {
      const peaks = await getAudioPeaks(activeDir, trimmed);
      if (episodeDir.value === activeDir) {
        audioPeaksByPath.value = {
          ...audioPeaksByPath.value,
          [trimmed]: peaks,
        };
      }
      return peaks;
    } catch (err) {
      console.warn(`[store] Failed to load audio peaks for "${trimmed}":`, err);
      return null;
    } finally {
      inFlightPeaks.delete(trimmed);
    }
  }

  async function loadAssetThumbnail(relativePath: string): Promise<string | null> {
    const trimmed = relativePath.trim();
    if (!isTauriRuntime() || !episodeDir.value || trimmed.length === 0) {
      return null;
    }
    const existing = thumbnailsByPath.value[trimmed];
    if (existing) {
      return existing;
    }
    if (inFlightThumbs.has(trimmed)) {
      return null;
    }

    const activeDir = episodeDir.value;
    inFlightThumbs.add(trimmed);
    try {
      const thumbPath = await getAssetThumbnail(activeDir, trimmed);
      const url = toAssetUrl(activeDir, thumbPath);
      if (url.length > 0 && episodeDir.value === activeDir) {
        thumbnailsByPath.value = {
          ...thumbnailsByPath.value,
          [trimmed]: url,
        };
      }
      return url.length > 0 ? url : null;
    } catch (err) {
      console.warn(`[store] Failed to load thumbnail for "${trimmed}":`, err);
      return null;
    } finally {
      inFlightThumbs.delete(trimmed);
    }
  }

  function seekTo(sec: number): void {
    const maxDur = totalDurationSec.value;
    const safeSec = Number.isFinite(sec) ? sec : 0;
    if (maxDur > 0) {
      currentTimeSec.value = Math.min(maxDur, Math.max(0, safeSec));
    } else {
      currentTimeSec.value = Math.max(0, safeSec);
    }
  }

  async function bootstrap(): Promise<void> {
    if (!isTauriRuntime()) {
      return;
    }

    try {
      if (!unlistenProgress) {
        unlistenProgress = await listenJobProgress((ev) => {
          progress.value = ev;
        });
      }
      const [info, whisper] = await Promise.all([getAppInfo(), getWhisperStatus()]);
      appInfo.value = info;
      whisperStatus.value = whisper;
      useNvenc.value = info.nvenc_available;
    } catch (err) {
      errorMessage.value = formatIpcError(err);
    }
  }

  async function initNewEpisode(dirPath?: string, title?: string): Promise<boolean> {
    clearError();
    try {
      const targetDir = dirPath ?? (await pickDirectory(t('app.selectFolder')));
      if (!targetDir) {
        return false;
      }
      const payload = await initEpisode(targetDir, title);
      applyEpisodePayload(payload);
      statusMessage.value = t('status.episodeCreated', { title: payload.storyboard.title });
      return true;
    } catch (err) {
      errorMessage.value = t('errors.initFailed', { detail: formatIpcError(err) });
      return false;
    }
  }

  async function openEpisode(dirPath?: string): Promise<boolean> {
    clearError();
    try {
      const targetDir = dirPath ?? (await pickDirectory(t('toolbar.openFolder')));
      if (!targetDir) {
        return false;
      }
      const payload = await loadEpisode(targetDir);
      applyEpisodePayload(payload);
      statusMessage.value = t('status.episodeLoaded', { title: payload.storyboard.title });
      return true;
    } catch (err) {
      errorMessage.value = t('errors.loadFailed', { detail: formatIpcError(err) });
      return false;
    }
  }

  async function saveCurrentStoryboard(): Promise<boolean> {
    if (!episodeDir.value || !storyboard.value) {
      errorMessage.value = t('errors.noEpisodeOpen');
      return false;
    }
    clearError();
    try {
      const report = await saveStoryboard(episodeDir.value, storyboard.value);
      validation.value = report;
      isDirty.value = false;
      statusMessage.value = t('status.storyboardSaved');
      return true;
    } catch (err) {
      errorMessage.value = t('errors.saveFailed', { detail: formatIpcError(err) });
      return false;
    }
  }

  function addSegmentFromAsset(asset: ImportedAsset): Segment | null {
    if (!storyboard.value) {
      return null;
    }
    if (asset.kind === 'audio') {
      return null;
    }

    const id = nextUniqueSegmentId(storyboard.value.segments);
    const label = stripExtension(asset.relative_path);

    let segment: Segment;
    if (asset.kind === 'video') {
      const durationSec =
        asset.duration_sec !== null && asset.duration_sec > 0 ? round2(asset.duration_sec) : 5;
      segment = {
        id,
        type: 'clip',
        path: asset.relative_path,
        in_sec: 0,
        out_sec:
          asset.duration_sec !== null && asset.duration_sec > 0 ? round2(asset.duration_sec) : null,
        duration_sec: durationSec,
        speed: 1,
        loop: false,
        mute: true,
        audio_gain_db: 0,
        label,
      };
    } else {
      segment = {
        id,
        type: 'image',
        path: asset.relative_path,
        duration_sec: 6,
        zoom: 'in',
        label,
      };
    }

    storyboard.value.segments.push(segment);
    selectedSegmentId.value = segment.id;
    isDirty.value = true;
    return segment;
  }

  async function importAssets(paths?: string[]): Promise<ImportedAsset[]> {
    if (!episodeDir.value || !storyboard.value) {
      errorMessage.value = t('errors.noEpisodeOpen');
      return [];
    }
    clearError();

    try {
      const sourcePaths = paths ?? (await pickMediaFiles({ multiple: true, kind: 'all' }));
      if (sourcePaths.length === 0) {
        return [];
      }

      isBusy.value = true;
      busyLabel.value = t('status.busyImporting');
      const imported = await importMediaAssets(episodeDir.value, sourcePaths);

      for (const asset of imported) {
        if (asset.kind === 'audio') {
          if (storyboard.value.voiceover.path.trim().length === 0) {
            storyboard.value.voiceover.path = asset.relative_path;
            isDirty.value = true;
          } else if (storyboard.value.music.path.trim().length === 0) {
            storyboard.value.music.path = asset.relative_path;
            storyboard.value.music.enabled = true;
            isDirty.value = true;
          }
        } else {
          addSegmentFromAsset(asset);
        }
      }

      if (imported.length > 0 && isTauriRuntime()) {
        const report = await saveStoryboard(episodeDir.value, storyboard.value);
        validation.value = report;
        isDirty.value = false;
      }

      statusMessage.value = t('status.assetsImported', { count: imported.length });
      return imported;
    } catch (err) {
      errorMessage.value = t('errors.importFailed', { detail: formatIpcError(err) });
      return [];
    } finally {
      isBusy.value = false;
      busyLabel.value = '';
    }
  }

  function updateSegment(id: string, patch: Partial<ClipSegment> | Partial<ImageSegment>): void {
    if (!storyboard.value) {
      return;
    }
    const idx = storyboard.value.segments.findIndex((seg) => seg.id === id);
    if (idx === -1) {
      return;
    }
    const current = storyboard.value.segments[idx];
    if (!current) {
      return;
    }
    if (current.type === 'clip') {
      const clipPatch = patch as Partial<ClipSegment>;
      storyboard.value.segments[idx] = {
        ...current,
        ...clipPatch,
        type: 'clip',
      };
    } else {
      const imagePatch = patch as Partial<ImageSegment>;
      storyboard.value.segments[idx] = {
        ...current,
        ...imagePatch,
        type: 'image',
      };
    }
    isDirty.value = true;
  }

  function removeSegment(id: string): void {
    if (!storyboard.value) {
      return;
    }
    const idx = storyboard.value.segments.findIndex((seg) => seg.id === id);
    if (idx === -1) {
      return;
    }
    storyboard.value.segments.splice(idx, 1);
    if (selectedSegmentId.value === id) {
      const replacement =
        storyboard.value.segments[idx] ?? storyboard.value.segments[idx - 1] ?? null;
      selectedSegmentId.value = replacement ? replacement.id : null;
    }
    isDirty.value = true;
  }

  function duplicateSegment(id: string): Segment | null {
    if (!storyboard.value) {
      return null;
    }
    const idx = storyboard.value.segments.findIndex((seg) => seg.id === id);
    if (idx === -1) {
      return null;
    }
    const source = storyboard.value.segments[idx];
    if (!source) {
      return null;
    }
    const newId = nextUniqueSegmentId(storyboard.value.segments);
    const clonedLabel = source.label.trim().length > 0 ? `${source.label} (Copy)` : newId;
    const clone: Segment = {
      ...source,
      id: newId,
      label: clonedLabel,
    };
    storyboard.value.segments.splice(idx + 1, 0, clone);
    selectedSegmentId.value = clone.id;
    isDirty.value = true;
    return clone;
  }

  function reorderSegments(fromIdx: number, toIdx: number): void {
    if (!storyboard.value) {
      return;
    }
    const list = storyboard.value.segments;
    if (
      fromIdx === toIdx ||
      fromIdx < 0 ||
      toIdx < 0 ||
      fromIdx >= list.length ||
      toIdx >= list.length
    ) {
      return;
    }
    const [moved] = list.splice(fromIdx, 1);
    if (!moved) {
      return;
    }
    list.splice(toIdx, 0, moved);
    isDirty.value = true;
  }

  function addShort(startSec?: number, endSec?: number): ShortSpec | null {
    if (!storyboard.value) {
      return null;
    }
    const maxDur = totalDurationSec.value;
    const rawStart =
      startSec !== undefined && Number.isFinite(startSec) ? startSec : currentTimeSec.value;
    const start = Math.max(0, maxDur > 0 ? Math.min(rawStart, Math.max(0, maxDur - 1)) : rawStart);
    const defaultEnd = maxDur > start ? Math.min(start + 15, maxDur) : start + 15;
    const rawEnd = endSec !== undefined && Number.isFinite(endSec) ? endSec : defaultEnd;
    const end = rawEnd > start ? rawEnd : start + 15;

    const spec: ShortSpec = {
      name: nextUniqueShortName(storyboard.value.shorts),
      start_sec: round2(start),
      end_sec: round2(end),
      subtitle_style: null,
    };
    storyboard.value.shorts.push(spec);
    selectedShortName.value = spec.name;
    isDirty.value = true;
    return spec;
  }

  function updateShort(index: number, patch: Partial<ShortSpec>): void {
    if (!storyboard.value) {
      return;
    }
    const current = storyboard.value.shorts[index];
    if (!current) {
      return;
    }
    const oldName = current.name;
    const updated: ShortSpec = {
      ...current,
      ...patch,
    };
    storyboard.value.shorts[index] = updated;
    if (selectedShortName.value === oldName) {
      selectedShortName.value = updated.name;
    }
    isDirty.value = true;
  }

  function removeShort(index: number): void {
    if (!storyboard.value) {
      return;
    }
    const current = storyboard.value.shorts[index];
    if (!current) {
      return;
    }
    storyboard.value.shorts.splice(index, 1);
    if (selectedShortName.value === current.name) {
      const replacement =
        storyboard.value.shorts[index] ?? storyboard.value.shorts[index - 1] ?? null;
      selectedShortName.value = replacement ? replacement.name : null;
    }
    isDirty.value = true;
  }

  async function runValidate(): Promise<ValidationReport | null> {
    if (!episodeDir.value) {
      errorMessage.value = t('errors.noEpisodeOpen');
      return null;
    }
    clearError();
    try {
      if (isDirty.value && storyboard.value) {
        await saveStoryboard(episodeDir.value, storyboard.value);
        isDirty.value = false;
      }
      const report = await validateStoryboard(episodeDir.value);
      validation.value = report;
      statusMessage.value = report.valid
        ? t('status.validationPassed')
        : t('status.validationFailed', { count: report.issues.length });
      return report;
    } catch (err) {
      errorMessage.value = t('errors.validateFailed', { detail: formatIpcError(err) });
      return null;
    }
  }

  async function runAnalyze(
    model: WhisperModelSize = 'base',
    language = 'auto',
    minPauseSec = 1.2,
  ): Promise<TranscriptAnalysis | null> {
    if (!episodeDir.value || !storyboard.value) {
      errorMessage.value = t('errors.noEpisodeOpen');
      return null;
    }
    clearError();
    isBusy.value = true;
    busyLabel.value = t('status.busyAnalyzing');
    progress.value = null;

    try {
      if (isDirty.value) {
        await saveStoryboard(episodeDir.value, storyboard.value);
        isDirty.value = false;
      }
      const analysis = await analyzeVoiceover({
        episodeDir: episodeDir.value,
        model,
        language,
        minPauseSec,
      });
      transcript.value = analysis;
      if (storyboard.value.voiceover.transcript_path === null) {
        storyboard.value.voiceover.transcript_path = 'transcript.json';
      }
      validation.value = await validateStoryboard(episodeDir.value);
      statusMessage.value = t('status.analyzeComplete', {
        segments: analysis.segments.length,
        pauses: analysis.chapter_pauses.length,
      });
      return analysis;
    } catch (err) {
      errorMessage.value = t('errors.analyzeFailed', { detail: formatIpcError(err) });
      return null;
    } finally {
      isBusy.value = false;
      busyLabel.value = '';
    }
  }

  async function runRenderMain(options?: {
    burnSubtitles?: boolean;
  }): Promise<RenderSummary | null> {
    if (!episodeDir.value || !storyboard.value) {
      errorMessage.value = t('errors.noEpisodeOpen');
      return null;
    }
    clearError();
    isBusy.value = true;
    busyLabel.value = t('status.busyRenderingMain');
    progress.value = null;

    try {
      if (isDirty.value) {
        await saveStoryboard(episodeDir.value, storyboard.value);
        isDirty.value = false;
      }
      const summary = await renderMainVideo({
        episodeDir: episodeDir.value,
        useNvenc: useNvenc.value,
        noCache: noCache.value,
        burnSubtitles: options?.burnSubtitles ?? storyboard.value.subtitles.burn_in_16x9,
      });
      lastRenderSummary.value = summary;
      statusMessage.value = t('status.renderMainComplete', {
        encoder: summary.encoder_used,
        rendered: summary.segments_rendered,
        cached: summary.segments_cached,
      });
      return summary;
    } catch (err) {
      errorMessage.value = t('errors.renderFailed', { detail: formatIpcError(err) });
      return null;
    } finally {
      isBusy.value = false;
      busyLabel.value = '';
    }
  }

  async function runRenderShorts(onlyName?: string): Promise<ShortsRenderSummary | null> {
    if (!episodeDir.value || !storyboard.value) {
      errorMessage.value = t('errors.noEpisodeOpen');
      return null;
    }
    clearError();
    isBusy.value = true;
    busyLabel.value = t('status.busyRenderingShorts');
    progress.value = null;

    try {
      if (isDirty.value) {
        await saveStoryboard(episodeDir.value, storyboard.value);
        isDirty.value = false;
      }
      const summary = await renderShorts({
        episodeDir: episodeDir.value,
        useNvenc: useNvenc.value,
        onlyName: onlyName ?? null,
      });
      lastShortsSummary.value = summary;
      statusMessage.value = t('status.renderShortsComplete', { count: summary.outputs.length });
      return summary;
    } catch (err) {
      errorMessage.value = t('errors.renderFailed', { detail: formatIpcError(err) });
      return null;
    } finally {
      isBusy.value = false;
      busyLabel.value = '';
    }
  }

  async function runRenderAll(options?: { burnSubtitles?: boolean }): Promise<boolean> {
    if (!episodeDir.value || !storyboard.value) {
      errorMessage.value = t('errors.noEpisodeOpen');
      return false;
    }
    clearError();
    isBusy.value = true;
    busyLabel.value = t('status.busyRenderingAll');
    progress.value = null;

    try {
      if (isDirty.value) {
        await saveStoryboard(episodeDir.value, storyboard.value);
        isDirty.value = false;
      }
      const summary = await renderAll({
        episodeDir: episodeDir.value,
        useNvenc: useNvenc.value,
        noCache: noCache.value,
        burnSubtitles: options?.burnSubtitles ?? storyboard.value.subtitles.burn_in_16x9,
      });
      lastRenderSummary.value = summary.main_video;
      lastShortsSummary.value = summary.shorts;
      statusMessage.value = t('status.renderAllComplete', {
        count: summary.shorts.outputs.length,
      });
      return true;
    } catch (err) {
      errorMessage.value = t('errors.renderFailed', { detail: formatIpcError(err) });
      return false;
    } finally {
      isBusy.value = false;
      busyLabel.value = '';
    }
  }

  async function cancelJob(): Promise<void> {
    try {
      await cancelActiveJob();
      statusMessage.value = t('status.cancelRequested');
    } catch (err) {
      errorMessage.value = formatIpcError(err);
    }
  }

  async function downloadModel(size: WhisperModelSize): Promise<boolean> {
    clearError();
    isBusy.value = true;
    busyLabel.value = t('status.busyDownloadingModel', { model: size });
    progress.value = null;
    try {
      const updated = await downloadWhisperModel(size);
      whisperStatus.value = updated;
      statusMessage.value = t('status.modelDownloaded', { model: size });
      return true;
    } catch (err) {
      errorMessage.value = t('errors.downloadFailed', { detail: formatIpcError(err) });
      return false;
    } finally {
      isBusy.value = false;
      busyLabel.value = '';
    }
  }

  async function openPath(targetPath: string): Promise<void> {
    try {
      await openPathInExplorer(targetPath);
    } catch (err) {
      errorMessage.value = formatIpcError(err);
    }
  }

  return {
    // State
    appInfo,
    whisperStatus,
    episodeDir,
    storyboardPath,
    storyboard,
    transcript,
    validation,
    isDirty,
    selectedSegmentId,
    selectedShortName,
    currentTimeSec,
    isPlaying,
    shuttleRate,
    previewAspect,
    audioPeaksByPath,
    thumbnailsByPath,
    useNvenc,
    noCache,
    isBusy,
    busyLabel,
    progress,
    errorMessage,
    statusMessage,
    lastRenderSummary,
    lastShortsSummary,
    transcriptDrawerOpen,
    inspectorTab,
    whisperModalOpen,

    // Computed
    hasEpisode,
    segmentSpans,
    totalDurationSec,
    activeSegmentSpan,
    selectedSegment,
    activeSubtitleChunk,

    // Actions
    bootstrap,
    initNewEpisode,
    openEpisode,
    saveCurrentStoryboard,
    importAssets,
    addSegmentFromAsset,
    updateSegment,
    trimSegmentDuration,
    removeSegment,
    duplicateSegment,
    reorderSegments,
    addShort,
    updateShort,
    resizeShortRange,
    removeShort,
    loadAudioPeaks,
    loadAssetThumbnail,
    scheduleAutoSave,
    runAnalyze,
    runValidate,
    runRenderMain,
    runRenderShorts,
    runRenderAll,
    cancelJob,
    downloadModel,
    seekTo,
    setPlaying,
    shuttleBackward,
    shuttleStop,
    shuttleForward,
    stepToAdjacentCut,
    clearError,
    clearStatus,
    openPath,
  };
});
