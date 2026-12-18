import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { t } from '@/i18n';
import type {
  AppInfo,
  AudioPeaks,
  EpisodePayload,
  ImportedAsset,
  JobProgressEvent,
  RenderAllSummary,
  RenderSummary,
  ShortsRenderSummary,
  Storyboard,
  TranscriptAnalysis,
  ValidationReport,
  WhisperModelSize,
  WhisperStatus,
} from '@/types/storyboard';

export const JOB_PROGRESS_EVENT = 'job-progress';

export interface PickMediaFilesOptions {
  title?: string;
  multiple?: boolean;
  kind?: 'all' | 'video' | 'image' | 'audio';
}

export interface AnalyzeVoiceoverParams {
  episodeDir: string;
  model?: WhisperModelSize;
  language?: string;
  minPauseSec?: number;
}

export interface RenderMainVideoParams {
  episodeDir: string;
  useNvenc?: boolean;
  noCache?: boolean;
  burnSubtitles?: boolean;
}

export interface RenderShortsParams {
  episodeDir: string;
  useNvenc?: boolean;
  onlyName?: string | null;
}

export interface RenderAllParams {
  episodeDir: string;
  useNvenc?: boolean;
  noCache?: boolean;
  burnSubtitles?: boolean;
}

const VIDEO_EXTENSIONS = ['mp4', 'mov', 'mkv', 'webm', 'm4v'];
const IMAGE_EXTENSIONS = ['png', 'jpg', 'jpeg', 'webp'];
const AUDIO_EXTENSIONS = ['mp3', 'wav', 'm4a', 'aac', 'flac', 'ogg'];

/**
 * Returns `true` when running inside the Tauri 2 desktop WebView.
 */
export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

function assertTauriRuntime(): void {
  if (!isTauriRuntime()) {
    throw new Error(t('errors.tauriRequired'));
  }
}

/**
 * Normalizes an unknown error thrown by Tauri IPC or JS into a user-readable message.
 */
export function formatIpcError(err: unknown): string {
  if (typeof err === 'string' && err.trim().length > 0) {
    return err.trim();
  }
  if (err instanceof Error && err.message.trim().length > 0) {
    return err.message.trim();
  }
  if (typeof err === 'object' && err !== null && 'message' in err) {
    const maybeMessage = (err as { message: unknown }).message;
    if (typeof maybeMessage === 'string' && maybeMessage.trim().length > 0) {
      return maybeMessage.trim();
    }
  }
  return t('errors.unknownError');
}

function isUrlScheme(value: string): boolean {
  return /^(?:https?|asset|blob|data):/i.test(value);
}

function isAbsoluteFsPath(value: string): boolean {
  return /^[a-zA-Z]:[\\/]/.test(value) || value.startsWith('\\\\') || value.startsWith('/');
}

/**
 * Resolves a storyboard-relative path against `episodeDir`, returning absolute paths untouched.
 */
export function resolveEpisodePath(episodeDir: string, relOrAbsPath: string): string {
  const trimmed = relOrAbsPath.trim();
  if (trimmed.length === 0) {
    return '';
  }
  if (isUrlScheme(trimmed) || isAbsoluteFsPath(trimmed)) {
    return trimmed;
  }

  const cleanBase = episodeDir.trim().replace(/[\\/]+$/, '');
  const cleanRel = trimmed.replace(/^\.[\\/]/, '').replace(/^[\\/]+/, '');
  if (cleanBase.length === 0) {
    return cleanRel;
  }

  const sep = cleanBase.includes('\\') ? '\\' : '/';
  const normalizedRel = sep === '\\' ? cleanRel.replace(/\//g, '\\') : cleanRel.replace(/\\/g, '/');
  return `${cleanBase}${sep}${normalizedRel}`;
}

/**
 * Converts a relative or absolute episode asset path into a WebView-safe Tauri asset URL.
 * Returns `''` in non-Tauri browser preview mode unless the path is already a URL.
 */
export function toAssetUrl(episodeDir: string, relOrAbsPath: string): string {
  const trimmed = relOrAbsPath.trim();
  if (trimmed.length === 0) {
    return '';
  }
  if (isUrlScheme(trimmed)) {
    return trimmed;
  }
  if (!isTauriRuntime()) {
    return '';
  }
  const resolved = resolveEpisodePath(episodeDir, trimmed);
  if (resolved.length === 0) {
    return '';
  }
  return convertFileSrc(resolved);
}

/**
 * Opens a native folder picker dialog via `@tauri-apps/plugin-dialog`.
 */
export async function pickDirectory(title?: string): Promise<string | null> {
  assertTauriRuntime();
  const selected = await openDialog({
    directory: true,
    multiple: false,
    title,
  });

  if (typeof selected === 'string' && selected.trim().length > 0) {
    return selected;
  }
  return null;
}

/**
 * Opens a native media file picker dialog for video, image, and/or audio files.
 */
export async function pickMediaFiles(options?: PickMediaFilesOptions): Promise<string[]> {
  assertTauriRuntime();
  const kind = options?.kind ?? 'all';
  const filters =
    kind === 'video'
      ? [{ name: 'Video', extensions: VIDEO_EXTENSIONS }]
      : kind === 'image'
        ? [{ name: 'Image', extensions: IMAGE_EXTENSIONS }]
        : kind === 'audio'
          ? [{ name: 'Audio', extensions: AUDIO_EXTENSIONS }]
          : [
              {
                name: 'Media',
                extensions: [...VIDEO_EXTENSIONS, ...IMAGE_EXTENSIONS, ...AUDIO_EXTENSIONS],
              },
              { name: 'Video', extensions: VIDEO_EXTENSIONS },
              { name: 'Image', extensions: IMAGE_EXTENSIONS },
              { name: 'Audio', extensions: AUDIO_EXTENSIONS },
            ];

  const selected = await openDialog({
    directory: false,
    multiple: options?.multiple ?? true,
    title: options?.title,
    filters,
  });

  if (Array.isArray(selected)) {
    return selected.filter(
      (entry): entry is string => typeof entry === 'string' && entry.trim().length > 0,
    );
  }
  if (typeof selected === 'string' && selected.trim().length > 0) {
    return [selected];
  }
  return [];
}

/**
 * Subscribes to backend `job-progress` events. Returns a no-op unlisten function outside Tauri.
 */
export async function listenJobProgress(
  cb: (event: JobProgressEvent) => void,
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  return listen<JobProgressEvent>(JOB_PROGRESS_EVENT, (event) => {
    cb(event.payload);
  });
}

export async function getAppInfo(): Promise<AppInfo> {
  assertTauriRuntime();
  return invoke<AppInfo>('get_app_info');
}

export async function getWhisperStatus(): Promise<WhisperStatus> {
  assertTauriRuntime();
  return invoke<WhisperStatus>('get_whisper_status');
}

export async function downloadWhisperModel(model: WhisperModelSize): Promise<WhisperStatus> {
  assertTauriRuntime();
  return invoke<WhisperStatus>('download_whisper_model', { model });
}

export async function initEpisode(dirPath: string, title?: string): Promise<EpisodePayload> {
  assertTauriRuntime();
  return invoke<EpisodePayload>('init_episode', {
    dirPath,
    title: title ?? null,
  });
}

export async function loadEpisode(dirPath: string): Promise<EpisodePayload> {
  assertTauriRuntime();
  return invoke<EpisodePayload>('load_episode', { dirPath });
}

export async function saveStoryboard(
  episodeDir: string,
  storyboard: Storyboard,
): Promise<ValidationReport> {
  assertTauriRuntime();
  return invoke<ValidationReport>('save_storyboard', {
    episodeDir,
    storyboard,
  });
}

export async function importMediaAssets(
  episodeDir: string,
  sourcePaths: string[],
): Promise<ImportedAsset[]> {
  assertTauriRuntime();
  return invoke<ImportedAsset[]>('import_media_assets', {
    episodeDir,
    sourcePaths,
  });
}

export async function getAudioPeaks(episodeDir: string, relativePath: string): Promise<AudioPeaks> {
  assertTauriRuntime();
  return invoke<AudioPeaks>('get_audio_peaks', {
    episodeDir,
    relativePath,
  });
}

export async function getAssetThumbnail(episodeDir: string, relativePath: string): Promise<string> {
  assertTauriRuntime();
  return invoke<string>('get_asset_thumbnail', {
    episodeDir,
    relativePath,
  });
}

export async function analyzeVoiceover(
  params: AnalyzeVoiceoverParams,
): Promise<TranscriptAnalysis> {
  assertTauriRuntime();
  return invoke<TranscriptAnalysis>('analyze_voiceover', {
    episodeDir: params.episodeDir,
    model: params.model ?? null,
    language: params.language ?? null,
    minPauseSec: params.minPauseSec ?? null,
  });
}

export async function validateStoryboard(episodeDir: string): Promise<ValidationReport> {
  assertTauriRuntime();
  return invoke<ValidationReport>('validate_storyboard', { episodeDir });
}

export async function renderMainVideo(params: RenderMainVideoParams): Promise<RenderSummary> {
  assertTauriRuntime();
  return invoke<RenderSummary>('render_main_video', {
    episodeDir: params.episodeDir,
    useNvenc: params.useNvenc ?? false,
    noCache: params.noCache ?? false,
    burnSubtitles: params.burnSubtitles ?? false,
  });
}

export async function renderShorts(params: RenderShortsParams): Promise<ShortsRenderSummary> {
  assertTauriRuntime();
  return invoke<ShortsRenderSummary>('render_shorts', {
    episodeDir: params.episodeDir,
    useNvenc: params.useNvenc ?? false,
    onlyName: params.onlyName ?? null,
  });
}

export async function renderAll(params: RenderAllParams): Promise<RenderAllSummary> {
  assertTauriRuntime();
  return invoke<RenderAllSummary>('render_all', {
    episodeDir: params.episodeDir,
    useNvenc: params.useNvenc ?? false,
    noCache: params.noCache ?? false,
    burnSubtitles: params.burnSubtitles ?? false,
  });
}

export async function cancelActiveJob(): Promise<boolean> {
  assertTauriRuntime();
  return invoke<boolean>('cancel_active_job');
}

export async function openPathInExplorer(path: string): Promise<void> {
  assertTauriRuntime();
  await invoke<void>('open_path_in_explorer', { path });
}
