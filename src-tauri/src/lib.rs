//! Thin Tauri 2 desktop shell for Leonardo StoryForge.
//!
//! All storyboard, transcription, validation, and strictly-LGPL rendering logic lives in
//! `storyforge-core` and `leonardo-core`. This crate manages desktop lifecycle, structured
//! file logging, sidecar resolution, Whisper model downloads, cancellation state, progress
//! events, and IPC commands matching `src/services/api.ts` and `src/types/storyboard.ts`.

pub mod sidecar;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use std::time::UNIX_EPOCH;

use leonardo_core::encoder::{probe_available_encoders, LgplVideoEncoder};
use leonardo_core::models::{AnalysisCacheKey, WhisperModelSize};
use leonardo_core::peaks::{get_or_compute_audio_peaks_with_tools, AudioPeaks};
use leonardo_core::probe::{probe_audio_duration_with_tools, probe_media_with_tools};
use leonardo_core::thumbnails::{find_existing_thumbnails, generate_thumbnails_with_tools};
use leonardo_core::whisper_setup::download_whisper_model_with_progress;
use leonardo_core::MediaError;
use serde::{Deserialize, Serialize};
use storyforge_core::{
    analyze_voiceover as core_analyze_voiceover, init_episode as core_init_episode,
    load_storyboard, load_transcript_analysis, render_main_video as core_render_main_video,
    render_shorts as core_render_shorts, resolve_storyboard_path, resolve_whisper_model,
    save_storyboard as core_save_storyboard, storyboard_base_dir,
    validate_storyboard as core_validate_storyboard, validate_storyboard_loaded, JobProgressUpdate,
    RenderMainOptions, RenderShortsOptions, RenderSummary, ShortsRenderSummary, Storyboard,
    StoryforgeError, TranscriptAnalysis, ValidationReport,
};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;
use tracing::{error, info, warn};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{fmt, EnvFilter};

/// Event name emitted to the frontend for long-running background jobs.
pub const JOB_PROGRESS_EVENT: &str = "job-progress";

/// Default ISO language code passed to Whisper when omitted by the frontend.
const DEFAULT_WHISPER_LANGUAGE: &str = "auto";

/// Default chapter pause threshold in seconds when omitted by the frontend.
const DEFAULT_MIN_PAUSE_SEC: f64 = 1.5;

/// Holds the non-blocking file logger guard for the lifetime of the application.
struct LogGuard(#[allow(dead_code)] Option<WorkerGuard>);

/// Shared application state managed by Tauri.
pub struct AppState {
    /// Cooperative cancellation flag checked by long-running jobs.
    pub cancel_flag: Arc<AtomicBool>,
    /// Indicates whether a cancellable background job is currently running.
    active_job: Arc<AtomicBool>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            cancel_flag: Arc::new(AtomicBool::new(false)),
            active_job: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl AppState {
    /// Signals cooperative cancellation to the currently running job.
    /// Returns `true` if an active job was running when cancellation was requested.
    pub fn request_cancel(&self) -> bool {
        self.cancel_flag.store(true, Ordering::SeqCst);
        self.active_job.load(Ordering::SeqCst)
    }

    /// Resets the cancellation flag and returns a scoped guard marking a job as active.
    fn start_job(&self) -> (Arc<AtomicBool>, ActiveJobGuard) {
        self.cancel_flag.store(false, Ordering::SeqCst);
        self.active_job.store(true, Ordering::SeqCst);
        (
            Arc::clone(&self.cancel_flag),
            ActiveJobGuard {
                flag: Arc::clone(&self.active_job),
            },
        )
    }
}

/// RAII guard clearing [`AppState::active_job`] when a background command finishes.
struct ActiveJobGuard {
    flag: Arc<AtomicBool>,
}

impl Drop for ActiveJobGuard {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::SeqCst);
    }
}

/// Application metadata and strictly-LGPL encoder capabilities returned to the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppInfo {
    pub version: String,
    pub ffmpeg_license_notice: String,
    pub sidecar_available: bool,
    pub available_encoders: Vec<String>,
    pub nvenc_available: bool,
}

/// Availability status of local `whisper.cpp` CLI and downloaded GGML models.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhisperStatus {
    pub binary_available: bool,
    pub binary_path: Option<String>,
    pub installed_models: Vec<WhisperModelSize>,
    pub models_dir: String,
}

/// Media classification for an asset imported into `<episode_dir>/assets/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportedAssetKind {
    Video,
    Image,
    Audio,
}

/// Metadata returned for each imported media asset.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportedAsset {
    pub relative_path: String,
    pub absolute_path: String,
    pub kind: ImportedAssetKind,
    pub duration_sec: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// Complete episode payload returned by `init_episode` and `load_episode`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpisodePayload {
    pub episode_dir: String,
    pub storyboard_path: String,
    pub storyboard: Storyboard,
    pub transcript: Option<TranscriptAnalysis>,
    pub validation: ValidationReport,
}

/// Combined output summary returned by `render_all`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenderAllSummary {
    pub main_video: RenderSummary,
    pub shorts: ShortsRenderSummary,
}

/// Emits a [`JobProgressUpdate`] on the `"job-progress"` Tauri event channel without panicking.
pub fn emit_job_progress(app: &AppHandle, event: &JobProgressUpdate) {
    if let Err(err) = app.emit(JOB_PROGRESS_EVENT, event) {
        warn!(error = %err, "Failed to emit job-progress event");
    }
}

/// Initializes structured `tracing` logging to `<app_data_dir>/logs/app.log` (daily rotation)
/// and `stderr`. Returns the non-blocking writer guard when file logging is active.
fn init_logging(app: &AppHandle) -> Option<WorkerGuard> {
    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new(
            "info,leonardo_storyforge_lib=debug,storyforge_core=debug,leonardo_core=info",
        )
    });

    let stderr_layer = fmt::layer().with_writer(std::io::stderr).with_target(true);

    let file_setup = app.path().app_data_dir().ok().and_then(|data_dir| {
        let log_dir = data_dir.join("logs");
        if let Err(err) = fs::create_dir_all(&log_dir) {
            eprintln!(
                "Warning: could not create log directory {}: {err}",
                log_dir.display()
            );
            return None;
        }
        let file_appender = tracing_appender::rolling::daily(&log_dir, "app.log");
        let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);
        Some((non_blocking, guard))
    });

    match file_setup {
        Some((non_blocking, guard)) => {
            let file_layer = fmt::layer()
                .with_ansi(false)
                .with_target(true)
                .with_writer(non_blocking);

            let _ = tracing_subscriber::registry()
                .with(env_filter)
                .with(stderr_layer)
                .with(file_layer)
                .try_init();

            Some(guard)
        }
        None => {
            let _ = tracing_subscriber::registry()
                .with(env_filter)
                .with(stderr_layer)
                .try_init();

            None
        }
    }
}

/// Resolves an episode directory or direct `storyboard.json` file path into
/// `(episode_dir, storyboard_path)`.
fn resolve_episode_and_storyboard_paths(raw: &str) -> Result<(PathBuf, PathBuf), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Episode directory or storyboard path must not be empty.".to_string());
    }

    let path = PathBuf::from(trimmed);
    let is_json_file = path.is_file()
        || path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));

    if is_json_file {
        let base_dir = storyboard_base_dir(&path);
        Ok((base_dir, path))
    } else {
        let storyboard_path = path.join("storyboard.json");
        Ok((path, storyboard_path))
    }
}

/// Formats a [`StoryforgeError`] into a clear, human-readable message for the desktop UI.
fn format_storyforge_error(err: StoryforgeError) -> String {
    match err {
        StoryforgeError::ValidationFailed { report } => {
            let details: Vec<String> = report
                .issues
                .iter()
                .filter(|issue| issue.severity == "error")
                .take(3)
                .map(|issue| format!("[{}] {}", issue.code, issue.message))
                .collect();
            if details.is_empty() {
                "Storyboard validation failed.".to_string()
            } else {
                format!("Storyboard validation failed: {}", details.join("; "))
            }
        }
        other => other.to_string(),
    }
}

/// Loads `transcript.json` referenced by `storyboard.voiceover.transcript_path` when present.
fn load_optional_episode_transcript(
    storyboard: &Storyboard,
    episode_dir: &Path,
) -> Option<TranscriptAnalysis> {
    let raw = storyboard
        .voiceover
        .transcript_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("transcript.json");

    let transcript_path = resolve_storyboard_path(episode_dir, raw);
    if !transcript_path.is_file() {
        return None;
    }

    match load_transcript_analysis(&transcript_path) {
        Ok(parsed) => Some(parsed),
        Err(err) => {
            warn!(
                path = %transcript_path.display(),
                error = %err,
                "Could not parse existing transcript.json; ignoring"
            );
            None
        }
    }
}

/// Classifies a media file path into [`ImportedAssetKind`] based on its file extension.
fn classify_asset_kind(path: &Path) -> Option<ImportedAssetKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "mov" | "mkv" | "webm" | "m4v" | "avi" | "mts" | "m2ts" => {
            Some(ImportedAssetKind::Video)
        }
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tif" | "tiff" => Some(ImportedAssetKind::Image),
        "mp3" | "wav" | "m4a" | "aac" | "flac" | "ogg" | "opus" => Some(ImportedAssetKind::Audio),
        _ => None,
    }
}

/// Checks whether `candidate` already resides inside `assets_dir` (canonicalizing when possible).
fn is_inside_dir(candidate: &Path, dir: &Path) -> bool {
    if let (Ok(canon_file), Ok(canon_dir)) = (fs::canonicalize(candidate), fs::canonicalize(dir)) {
        return canon_file.starts_with(&canon_dir);
    }
    candidate.starts_with(dir)
}

/// Computes a non-colliding destination file path inside `assets_dir` for `file_name`.
fn unique_destination_path(assets_dir: &Path, file_name: &str) -> PathBuf {
    let initial = assets_dir.join(file_name);
    if !initial.exists() {
        return initial;
    }

    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("asset");
    let ext = path.extension().and_then(|e| e.to_str());

    for idx in 1..=9999u32 {
        let candidate_name = match ext {
            Some(e) if !e.is_empty() => format!("{stem}_{idx}.{e}"),
            _ => format!("{stem}_{idx}"),
        };
        let candidate = assets_dir.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }

    assets_dir.join(format!(
        "{stem}_{}.{}",
        std::process::id(),
        ext.unwrap_or("bin")
    ))
}

/// Computes a forward-slash relative path from `episode_dir` to `target_path` for `storyboard.json`.
fn normalize_relative_asset_path(episode_dir: &Path, target_path: &Path) -> String {
    let rel = if let (Ok(canon_ep), Ok(canon_target)) =
        (fs::canonicalize(episode_dir), fs::canonicalize(target_path))
    {
        canon_target
            .strip_prefix(&canon_ep)
            .map(Path::to_path_buf)
            .ok()
    } else {
        None
    }
    .or_else(|| {
        target_path
            .strip_prefix(episode_dir)
            .map(Path::to_path_buf)
            .ok()
    })
    .unwrap_or_else(|| target_path.to_path_buf());

    rel.to_string_lossy().replace('\\', "/")
}

/// Builds a [`WhisperStatus`] snapshot from sidecar resolution and model search directories.
fn build_whisper_status(app: &AppHandle) -> Result<WhisperStatus, String> {
    let binary = sidecar::resolve_whisper(app);
    let models_dir = sidecar::whisper_models_dir(app)?;
    let installed_models = sidecar::list_installed_whisper_models(app);

    Ok(WhisperStatus {
        binary_available: binary.is_some(),
        binary_path: binary.map(|p| p.display().to_string()),
        installed_models,
        models_dir: models_dir.display().to_string(),
    })
}

/// Returns application version, FFmpeg LGPL notice, sidecar status, and strictly-LGPL encoders.
#[tauri::command]
async fn get_app_info(app: AppHandle) -> Result<AppInfo, String> {
    let version = app.package_info().version.to_string();
    let app_handle = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let sidecar_available = sidecar::check_sidecars_available(&app_handle);
        let discovered_encoders = match sidecar::resolve_ffmpeg(&app_handle) {
            Some(ffmpeg_path) => match probe_available_encoders(&ffmpeg_path) {
                Ok(list) => list,
                Err(err) => {
                    warn!(error = %err, "Failed to probe available LGPL FFmpeg encoders");
                    Vec::new()
                }
            },
            None => Vec::new(),
        };

        let nvenc_available = discovered_encoders.contains(&LgplVideoEncoder::H264Nvenc);
        let available_encoders = discovered_encoders
            .into_iter()
            .map(|enc| enc.ffmpeg_name().to_string())
            .collect();

        Ok(AppInfo {
            version,
            ffmpeg_license_notice: sidecar::FFMPEG_LGPL_NOTICE.to_string(),
            sidecar_available,
            available_encoders,
            nvenc_available,
        })
    })
    .await
    .map_err(|err| format!("Failed to query application info: {err}"))?
}

/// Returns availability of the local `whisper.cpp` CLI and installed GGML models.
#[tauri::command]
async fn get_whisper_status(app: AppHandle) -> Result<WhisperStatus, String> {
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || build_whisper_status(&app_handle))
        .await
        .map_err(|err| format!("Failed to query Whisper status: {err}"))?
}

/// Downloads a Whisper GGML model file via `leonardo-core`'s `curl` helper into
/// `<app_data_dir>/whisper-models` with atomic commit, live `job-progress` updates, and
/// cooperative cancellation.
#[tauri::command]
async fn download_whisper_model(
    app: AppHandle,
    state: State<'_, AppState>,
    model: WhisperModelSize,
) -> Result<WhisperStatus, String> {
    let models_dir = sidecar::whisper_models_dir(&app)?;
    let file_name = model.file_name().to_string();

    let (cancel_flag, _job_guard) = state.start_job();
    let app_handle = app.clone();

    emit_job_progress(
        &app,
        &JobProgressUpdate {
            job_type: "whisper-model".to_string(),
            phase: "downloading".to_string(),
            percent: 0.0,
            current_step: 0,
            total_steps: 1,
            current_item: Some(file_name.clone()),
            cancelled: false,
        },
    );

    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let mut last_pct: f32 = 0.0;
        let result = download_whisper_model_with_progress(
            model,
            &models_dir,
            true,
            &cancel_flag,
            |progress| {
                last_pct = progress.percent;
                let is_done = progress.percent >= 100.0;
                emit_job_progress(
                    &app_handle,
                    &JobProgressUpdate {
                        job_type: "whisper-model".to_string(),
                        phase: if is_done {
                            "done".to_string()
                        } else {
                            "downloading".to_string()
                        },
                        percent: progress.percent,
                        current_step: usize::from(is_done),
                        total_steps: 1,
                        current_item: Some(file_name.clone()),
                        cancelled: false,
                    },
                );
            },
        );

        match result {
            Ok(_) => Ok(()),
            Err(MediaError::Cancelled) => {
                emit_job_progress(
                    &app_handle,
                    &JobProgressUpdate {
                        job_type: "whisper-model".to_string(),
                        phase: "cancelled".to_string(),
                        percent: last_pct,
                        current_step: 0,
                        total_steps: 1,
                        current_item: Some(file_name.clone()),
                        cancelled: true,
                    },
                );
                Err("Whisper model download was cancelled.".to_string())
            }
            Err(err) => {
                error!(error = %err, ?model, "Failed to download Whisper GGML model");
                Err(format!("Download of '{file_name}' failed: {err}"))
            }
        }
    })
    .await
    .map_err(|err| {
        error!(error = %err, "Background download_whisper_model task failed");
        format!("Model download task failed unexpectedly: {err}")
    })??;

    info!(?model, "Downloaded Whisper GGML model");
    let app_for_status = app.clone();
    tauri::async_runtime::spawn_blocking(move || build_whisper_status(&app_for_status))
        .await
        .map_err(|err| format!("Failed to refresh Whisper status: {err}"))?
}

/// Initializes a new episode directory with `assets/`, `build/`, `output/`, and a starter
/// `storyboard.json`, then validates and returns the [`EpisodePayload`].
#[tauri::command]
async fn init_episode(
    app: AppHandle,
    dir_path: String,
    title: Option<String>,
) -> Result<EpisodePayload, String> {
    let trimmed_dir = dir_path.trim().to_string();
    if trimmed_dir.is_empty() {
        return Err("Episode directory path must not be empty.".to_string());
    }

    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = PathBuf::from(&trimmed_dir);
        let res = core_init_episode(&dir, title.as_deref()).map_err(|err| {
            error!(error = %err, dir = %dir.display(), "Failed to initialize episode");
            format_storyforge_error(err)
        })?;

        let tools = sidecar::resolve_tool_paths(&app_handle);
        let validation =
            validate_storyboard_loaded(Some(&tools), &res.storyboard, &res.episode_dir);
        let transcript = load_optional_episode_transcript(&res.storyboard, &res.episode_dir);

        info!(
            title = %res.storyboard.title,
            dir = %res.episode_dir.display(),
            "Initialized episode"
        );

        Ok(EpisodePayload {
            episode_dir: res.episode_dir.to_string_lossy().into_owned(),
            storyboard_path: res.storyboard_path.to_string_lossy().into_owned(),
            storyboard: res.storyboard,
            transcript,
            validation,
        })
    })
    .await
    .map_err(|err| format!("Failed to initialize episode: {err}"))?
}

/// Loads an existing episode from an episode directory or direct `storyboard.json` path,
/// optionally loads `transcript.json`, runs validation, and returns the [`EpisodePayload`].
#[tauri::command]
async fn load_episode(app: AppHandle, dir_path: String) -> Result<EpisodePayload, String> {
    let (episode_dir, storyboard_path) = resolve_episode_and_storyboard_paths(&dir_path)?;
    let app_handle = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        if !storyboard_path.is_file() {
            return Err(format!(
                "Storyboard file not found at '{}'.",
                storyboard_path.display()
            ));
        }

        let storyboard = load_storyboard(&storyboard_path).map_err(|err| {
            error!(error = %err, path = %storyboard_path.display(), "Failed to load storyboard");
            format_storyforge_error(err)
        })?;

        let transcript = load_optional_episode_transcript(&storyboard, &episode_dir);
        let tools = sidecar::resolve_tool_paths(&app_handle);
        let validation = validate_storyboard_loaded(Some(&tools), &storyboard, &episode_dir);

        info!(
            title = %storyboard.title,
            dir = %episode_dir.display(),
            valid = validation.valid,
            "Loaded episode"
        );

        Ok(EpisodePayload {
            episode_dir: episode_dir.to_string_lossy().into_owned(),
            storyboard_path: storyboard_path.to_string_lossy().into_owned(),
            storyboard,
            transcript,
            validation,
        })
    })
    .await
    .map_err(|err| format!("Failed to load episode: {err}"))?
}

/// Atomically writes `storyboard.json` inside `episode_dir` and returns the fresh validation report.
#[tauri::command]
async fn save_storyboard(
    app: AppHandle,
    episode_dir: String,
    storyboard: Storyboard,
) -> Result<ValidationReport, String> {
    let (base_dir, storyboard_path) = resolve_episode_and_storyboard_paths(&episode_dir)?;
    let app_handle = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        core_save_storyboard(&storyboard_path, &storyboard).map_err(|err| {
            error!(error = %err, path = %storyboard_path.display(), "Failed to save storyboard");
            format_storyforge_error(err)
        })?;

        let tools = sidecar::resolve_tool_paths(&app_handle);
        let report = validate_storyboard_loaded(Some(&tools), &storyboard, &base_dir);

        info!(
            path = %storyboard_path.display(),
            valid = report.valid,
            "Saved storyboard"
        );

        Ok(report)
    })
    .await
    .map_err(|err| format!("Failed to save storyboard: {err}"))?
}

/// Copies media files into `<episode_dir>/assets/` (avoiding filename collisions unless already
/// located inside `assets/`), probes duration/dimensions via `leonardo-core`, and classifies
/// each file as `video`, `image`, or `audio`.
#[tauri::command]
async fn import_media_assets(
    app: AppHandle,
    episode_dir: String,
    source_paths: Vec<String>,
) -> Result<Vec<ImportedAsset>, String> {
    let (base_dir, _) = resolve_episode_and_storyboard_paths(&episode_dir)?;
    let app_handle = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let assets_dir = base_dir.join("assets");
        fs::create_dir_all(&assets_dir).map_err(|err| {
            format!(
                "Could not create assets directory '{}': {err}",
                assets_dir.display()
            )
        })?;

        let tools = sidecar::resolve_tool_paths(&app_handle);
        let has_ffprobe = tools.ffprobe.is_some();
        let mut imported = Vec::new();

        for raw_source in source_paths {
            let trimmed = raw_source.trim();
            if trimmed.is_empty() {
                continue;
            }
            let src_path = PathBuf::from(trimmed);
            if !src_path.is_file() {
                return Err(format!("Media file not found: '{}'.", src_path.display()));
            }

            let kind = classify_asset_kind(&src_path).ok_or_else(|| {
                format!(
                    "Unsupported media file type for '{}'. Supported formats: video, image, audio.",
                    src_path.display()
                )
            })?;

            let dest_path = if is_inside_dir(&src_path, &assets_dir) {
                src_path.clone()
            } else {
                let file_name = src_path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or_else(|| {
                        format!(
                            "Media file '{}' has an invalid filename.",
                            src_path.display()
                        )
                    })?;
                let target = unique_destination_path(&assets_dir, file_name);
                fs::copy(&src_path, &target).map_err(|err| {
                    format!(
                        "Failed to copy '{}' to '{}': {err}",
                        src_path.display(),
                        target.display()
                    )
                })?;
                target
            };

            let (duration_sec, width, height) = if has_ffprobe {
                match kind {
                    ImportedAssetKind::Video => match probe_media_with_tools(&tools, &dest_path) {
                        Ok(meta) => (
                            (meta.duration_secs.is_finite() && meta.duration_secs > 0.0)
                                .then_some(meta.duration_secs),
                            (meta.width > 0).then_some(meta.width),
                            (meta.height > 0).then_some(meta.height),
                        ),
                        Err(err) => {
                            warn!(
                                path = %dest_path.display(),
                                error = %err,
                                "Failed to probe imported video asset"
                            );
                            (None, None, None)
                        }
                    },
                    ImportedAssetKind::Image => match probe_media_with_tools(&tools, &dest_path) {
                        Ok(meta) => (
                            None,
                            (meta.width > 0).then_some(meta.width),
                            (meta.height > 0).then_some(meta.height),
                        ),
                        Err(err) => {
                            warn!(
                                path = %dest_path.display(),
                                error = %err,
                                "Failed to probe imported image asset"
                            );
                            (None, None, None)
                        }
                    },
                    ImportedAssetKind::Audio => {
                        match probe_audio_duration_with_tools(&tools, &dest_path) {
                            Ok(dur) if dur.is_finite() && dur > 0.0 => (Some(dur), None, None),
                            Ok(_) => (None, None, None),
                            Err(err) => {
                                warn!(
                                    path = %dest_path.display(),
                                    error = %err,
                                    "Failed to probe imported audio asset"
                                );
                                (None, None, None)
                            }
                        }
                    }
                }
            } else {
                (None, None, None)
            };

            let relative_path = normalize_relative_asset_path(&base_dir, &dest_path);
            let absolute_path = dest_path.to_string_lossy().into_owned();

            imported.push(ImportedAsset {
                relative_path,
                absolute_path,
                kind,
                duration_sec,
                width,
                height,
            });
        }

        info!(
            dir = %base_dir.display(),
            count = imported.len(),
            "Imported media assets"
        );

        Ok(imported)
    })
    .await
    .map_err(|err| format!("Failed to import media assets: {err}"))?
}

/// Runs Whisper voiceover transcription, chapter pause detection, and `.srt`/`.ass` export.
#[tauri::command]
async fn analyze_voiceover(
    app: AppHandle,
    state: State<'_, AppState>,
    episode_dir: String,
    model: Option<String>,
    language: Option<String>,
    min_pause_sec: Option<f64>,
) -> Result<TranscriptAnalysis, String> {
    let (base_dir, storyboard_path) = resolve_episode_and_storyboard_paths(&episode_dir)?;
    let (cancel_flag, _job_guard) = state.start_job();
    let app_handle = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let mut storyboard = load_storyboard(&storyboard_path).map_err(format_storyforge_error)?;

        let voiceover_raw = storyboard.voiceover.path.trim();
        if voiceover_raw.is_empty() {
            return Err(
                "No voiceover audio file is configured in storyboard.json. Please assign a voiceover first."
                    .to_string(),
            );
        }
        let voiceover_abs = resolve_storyboard_path(&base_dir, voiceover_raw);
        if !voiceover_abs.is_file() {
            return Err(format!(
                "Voiceover file not found: '{}'.",
                voiceover_abs.display()
            ));
        }

        let transcript_rel = storyboard
            .voiceover
            .transcript_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("transcript.json")
            .to_string();
        let out_transcript_path = resolve_storyboard_path(&base_dir, &transcript_rel);

        let _ = sidecar::resolve_ffmpeg_binaries(&app_handle)?;
        let tools = sidecar::resolve_tool_paths(&app_handle);
        if tools.whisper_cli.is_none() {
            return Err(
                "Whisper CLI (whisper-cli / whisper-main) was not found. Please install whisper.cpp in the sidecar folder, <app_data_dir>/bin, or on your system PATH."
                    .to_string(),
            );
        }

        let extra_dirs = sidecar::whisper_model_search_dirs(&app_handle);
        let model_arg = model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let (model_path, model_size) =
            resolve_whisper_model(model_arg, &extra_dirs).map_err(format_storyforge_error)?;

        let effective_language = language
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_WHISPER_LANGUAGE)
            .to_string();
        let effective_min_pause = min_pause_sec
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(DEFAULT_MIN_PAUSE_SEC);

        let voiceover_label = voiceover_abs
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string);

        emit_job_progress(
            &app_handle,
            &JobProgressUpdate {
                job_type: "analyze".to_string(),
                phase: "transcribing".to_string(),
                percent: 10.0,
                current_step: 1,
                total_steps: 2,
                current_item: voiceover_label.clone(),
                cancelled: false,
            },
        );

        let analysis = core_analyze_voiceover(
            &tools,
            &voiceover_abs,
            &out_transcript_path,
            &model_path,
            model_size,
            &effective_language,
            effective_min_pause,
            &cancel_flag,
        )
        .map_err(|err| {
            let is_cancelled = err.is_cancelled();
            if is_cancelled {
                emit_job_progress(
                    &app_handle,
                    &JobProgressUpdate {
                        job_type: "analyze".to_string(),
                        phase: "cancelled".to_string(),
                        percent: 0.0,
                        current_step: 1,
                        total_steps: 2,
                        current_item: voiceover_label.clone(),
                        cancelled: true,
                    },
                );
            }
            format_storyforge_error(err)
        })?;

        if storyboard
            .voiceover
            .transcript_path
            .as_deref()
            .map(str::trim)
            .is_none_or(str::is_empty)
        {
            storyboard.voiceover.transcript_path = Some(transcript_rel);
            if let Err(err) = core_save_storyboard(&storyboard_path, &storyboard) {
                warn!(
                    error = %err,
                    path = %storyboard_path.display(),
                    "Transcript written, but updating storyboard.voiceover.transcript_path failed"
                );
            }
        }

        emit_job_progress(
            &app_handle,
            &JobProgressUpdate {
                job_type: "analyze".to_string(),
                phase: "done".to_string(),
                percent: 100.0,
                current_step: 2,
                total_steps: 2,
                current_item: voiceover_label,
                cancelled: false,
            },
        );

        info!(
            dir = %base_dir.display(),
            segments = analysis.segments.len(),
            pauses = analysis.chapter_pauses.len(),
            "Completed voiceover analysis"
        );

        Ok(analysis)
    })
    .await
    .map_err(|err| format!("Voiceover analysis task failed unexpectedly: {err}"))?
}

/// Validates `storyboard.json` inside `episode_dir` against schema, files, voiceover duration,
/// and Shorts bounds.
#[tauri::command]
async fn validate_storyboard(
    app: AppHandle,
    episode_dir: String,
) -> Result<ValidationReport, String> {
    let (_, storyboard_path) = resolve_episode_and_storyboard_paths(&episode_dir)?;
    let app_handle = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let tools = sidecar::resolve_tool_paths(&app_handle);
        core_validate_storyboard(Some(&tools), &storyboard_path).map_err(format_storyforge_error)
    })
    .await
    .map_err(|err| format!("Storyboard validation task failed unexpectedly: {err}"))?
}

/// Renders the main 16:9 episode video with segment hash caching, lossless concat, and audio mix.
#[tauri::command]
async fn render_main_video(
    app: AppHandle,
    state: State<'_, AppState>,
    episode_dir: String,
    use_nvenc: bool,
    no_cache: bool,
    burn_subtitles: bool,
) -> Result<RenderSummary, String> {
    let (_, storyboard_path) = resolve_episode_and_storyboard_paths(&episode_dir)?;
    let (cancel_flag, _job_guard) = state.start_job();
    let app_handle = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let _ = sidecar::resolve_ffmpeg_binaries(&app_handle)?;
        let tools = sidecar::resolve_tool_paths(&app_handle);
        let options = RenderMainOptions {
            use_nvenc,
            no_cache,
            burn_subtitles,
            output_override: None,
        };

        let summary = core_render_main_video(
            &tools,
            &storyboard_path,
            &options,
            &cancel_flag,
            |progress| emit_job_progress(&app_handle, &progress),
        )
        .map_err(|err| {
            error!(error = %err, path = %storyboard_path.display(), "Main 16:9 render failed");
            format_storyforge_error(err)
        })?;

        info!(
            output = %summary.output_path.display(),
            encoder = %summary.encoder_used,
            rendered = summary.segments_rendered,
            cached = summary.segments_cached,
            "Completed main 16:9 render"
        );

        Ok(summary)
    })
    .await
    .map_err(|err| format!("Main video render task failed unexpectedly: {err}"))?
}

/// Renders one or all native 9:16 YouTube Shorts defined in `storyboard.json`.
#[tauri::command]
async fn render_shorts(
    app: AppHandle,
    state: State<'_, AppState>,
    episode_dir: String,
    use_nvenc: bool,
    only_name: Option<String>,
) -> Result<ShortsRenderSummary, String> {
    let (_, storyboard_path) = resolve_episode_and_storyboard_paths(&episode_dir)?;
    let (cancel_flag, _job_guard) = state.start_job();
    let app_handle = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let _ = sidecar::resolve_ffmpeg_binaries(&app_handle)?;
        let tools = sidecar::resolve_tool_paths(&app_handle);
        let filtered_only = only_name
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty());

        let options = RenderShortsOptions {
            use_nvenc,
            only_name: filtered_only,
            out_dir_override: None,
        };

        let summary = core_render_shorts(
            &tools,
            &storyboard_path,
            &options,
            &cancel_flag,
            |progress| emit_job_progress(&app_handle, &progress),
        )
        .map_err(|err| {
            error!(error = %err, path = %storyboard_path.display(), "Shorts render failed");
            format_storyforge_error(err)
        })?;

        info!(
            count = summary.outputs.len(),
            path = %storyboard_path.display(),
            "Completed 9:16 Shorts render"
        );

        Ok(summary)
    })
    .await
    .map_err(|err| format!("Shorts render task failed unexpectedly: {err}"))?
}

/// Renders the main 16:9 video followed by all configured 9:16 Shorts with unified progress
/// reporting and cooperative cancellation.
#[tauri::command]
async fn render_all(
    app: AppHandle,
    state: State<'_, AppState>,
    episode_dir: String,
    use_nvenc: bool,
    no_cache: bool,
    burn_subtitles: bool,
) -> Result<RenderAllSummary, String> {
    let (_, storyboard_path) = resolve_episode_and_storyboard_paths(&episode_dir)?;
    let (cancel_flag, _job_guard) = state.start_job();
    let app_handle = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let _ = sidecar::resolve_ffmpeg_binaries(&app_handle)?;
        let tools = sidecar::resolve_tool_paths(&app_handle);

        let storyboard = load_storyboard(&storyboard_path).map_err(format_storyforge_error)?;
        let has_shorts = !storyboard.shorts.is_empty();
        let main_weight: f32 = if has_shorts { 60.0 } else { 100.0 };
        let shorts_weight: f32 = 100.0 - main_weight;

        let main_options = RenderMainOptions {
            use_nvenc,
            no_cache,
            burn_subtitles,
            output_override: None,
        };

        let main_video = core_render_main_video(
            &tools,
            &storyboard_path,
            &main_options,
            &cancel_flag,
            |mut progress| {
                progress.job_type = "render_all".to_string();
                progress.percent = (progress.percent / 100.0 * main_weight).clamp(0.0, main_weight);
                if has_shorts && progress.phase == "done" {
                    progress.phase = "main_done".to_string();
                }
                emit_job_progress(&app_handle, &progress);
            },
        )
        .map_err(|err| {
            error!(error = %err, path = %storyboard_path.display(), "render_all main phase failed");
            format_storyforge_error(err)
        })?;

        if cancel_flag.load(Ordering::SeqCst) {
            return Err(StoryforgeError::Cancelled.to_string());
        }

        let shorts_options = RenderShortsOptions {
            use_nvenc,
            only_name: None,
            out_dir_override: None,
        };

        let shorts = core_render_shorts(
            &tools,
            &storyboard_path,
            &shorts_options,
            &cancel_flag,
            |mut progress| {
                progress.job_type = "render_all".to_string();
                if has_shorts {
                    progress.percent = (main_weight + (progress.percent / 100.0 * shorts_weight))
                        .clamp(main_weight, 100.0);
                } else {
                    progress.percent = 100.0;
                }
                emit_job_progress(&app_handle, &progress);
            },
        )
        .map_err(|err| {
            error!(error = %err, path = %storyboard_path.display(), "render_all shorts phase failed");
            format_storyforge_error(err)
        })?;

        info!(
            main_output = %main_video.output_path.display(),
            shorts_count = shorts.outputs.len(),
            "Completed render_all"
        );

        Ok(RenderAllSummary { main_video, shorts })
    })
    .await
    .map_err(|err| format!("Render-all task failed unexpectedly: {err}"))?
}

/// Signals cooperative cancellation to the currently active background job.
#[tauri::command]
fn cancel_active_job(state: State<'_, AppState>) -> bool {
    let was_active = state.request_cancel();
    info!(was_active, "Cancellation requested for active job");
    was_active
}

/// Opens a folder or reveals a file in the operating system's file explorer.
#[tauri::command]
async fn open_path_in_explorer(app: AppHandle, path: String) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("No valid path was provided.".to_string());
    }

    let target = Path::new(trimmed);
    if target.is_dir() {
        app.opener()
            .open_path(trimmed, None::<&str>)
            .map_err(|err| {
                error!(error = %err, path = %trimmed, "Failed to open directory in explorer");
                format!("Failed to open directory '{}': {err}", target.display())
            })?;
    } else {
        app.opener().reveal_item_in_dir(target).map_err(|err| {
            error!(error = %err, path = %trimmed, "Failed to reveal item in explorer");
            format!("Failed to reveal '{}' in explorer: {err}", target.display())
        })?;
    }

    Ok(())
}

/// Builds an [`AnalysisCacheKey`] from filesystem metadata for cache invalidation.
fn build_analysis_cache_key(path: &Path) -> Result<AnalysisCacheKey, String> {
    let meta = fs::metadata(path)
        .map_err(|err| format!("Failed to read metadata for '{}': {err}", path.display()))?;
    let modified_unix_secs = meta
        .modified()
        .ok()
        .and_then(|ts| ts.duration_since(UNIX_EPOCH).ok())
        .map(|dur| dur.as_secs().min(i64::MAX as u64) as i64)
        .unwrap_or(0);

    Ok(AnalysisCacheKey {
        source_path: path.to_path_buf(),
        file_size: meta.len(),
        modified_unix_secs,
    })
}

/// Sanitizes a relative asset path into a filesystem-safe cache identifier tied to file metadata.
fn sanitize_asset_cache_id(relative_path: &str, key: &AnalysisCacheKey) -> String {
    let safe_base: String = relative_path
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = safe_base.trim_matches('_');
    let prefix = if trimmed.is_empty() { "asset" } else { trimmed };
    format!(
        "{prefix}_{}_{}",
        key.file_size,
        key.modified_unix_secs.max(0)
    )
}

/// Returns cached or freshly computed waveform peaks for an episode audio/video asset.
#[tauri::command]
async fn get_audio_peaks(
    app: AppHandle,
    episode_dir: String,
    relative_path: String,
) -> Result<AudioPeaks, String> {
    let (base_dir, _) = resolve_episode_and_storyboard_paths(&episode_dir)?;
    let trimmed_rel = relative_path.trim().to_string();
    if trimmed_rel.is_empty() {
        return Err("Relative asset path must not be empty.".to_string());
    }

    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let media_path = resolve_storyboard_path(&base_dir, &trimmed_rel);
        if !media_path.is_file() {
            return Err(format!("Media file not found: '{}'.", media_path.display()));
        }

        let cache_key = build_analysis_cache_key(&media_path)?;
        let target_id = sanitize_asset_cache_id(&trimmed_rel, &cache_key);
        let cache_dir = base_dir.join("build").join("cache").join("peaks");
        let tools = sidecar::resolve_tool_paths(&app_handle);
        let cancel = AtomicBool::new(false);

        get_or_compute_audio_peaks_with_tools(
            Some(&cache_dir),
            &target_id,
            &media_path,
            &cache_key,
            &tools,
            &cancel,
        )
        .map_err(|err| {
            warn!(
                path = %media_path.display(),
                error = %err,
                "Failed to compute audio peaks"
            );
            format!("Failed to compute audio peaks for '{trimmed_rel}': {err}")
        })
    })
    .await
    .map_err(|err| format!("Failed to run audio peaks task: {err}"))?
}

/// Returns a cached JPEG thumbnail path for a video clip, or the direct path for still images.
#[tauri::command]
async fn get_asset_thumbnail(
    app: AppHandle,
    episode_dir: String,
    relative_path: String,
) -> Result<String, String> {
    let (base_dir, _) = resolve_episode_and_storyboard_paths(&episode_dir)?;
    let trimmed_rel = relative_path.trim().to_string();
    if trimmed_rel.is_empty() {
        return Err("Relative asset path must not be empty.".to_string());
    }

    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let media_path = resolve_storyboard_path(&base_dir, &trimmed_rel);
        if !media_path.is_file() {
            return Err(format!("Media file not found: '{}'.", media_path.display()));
        }

        if classify_asset_kind(&media_path) == Some(ImportedAssetKind::Image) {
            return Ok(media_path.to_string_lossy().into_owned());
        }

        let cache_key = build_analysis_cache_key(&media_path)?;
        let cache_id = sanitize_asset_cache_id(&trimmed_rel, &cache_key);
        let thumb_dir = base_dir
            .join("build")
            .join("cache")
            .join("thumbs")
            .join(&cache_id);

        if let Some(existing) = find_existing_thumbnails(&thumb_dir, 1) {
            if let Some(first) = existing.first() {
                return Ok(first.to_string_lossy().into_owned());
            }
        }

        let tools = sidecar::resolve_tool_paths(&app_handle);
        let duration_secs = match probe_media_with_tools(&tools, &media_path) {
            Ok(meta) if meta.duration_secs.is_finite() && meta.duration_secs > 0.0 => {
                meta.duration_secs
            }
            Ok(_) => 2.0,
            Err(err) => {
                warn!(
                    path = %media_path.display(),
                    error = %err,
                    "Failed to probe media duration for thumbnail; falling back to 2.0s"
                );
                2.0
            }
        };

        let cancel = AtomicBool::new(false);
        let generated = generate_thumbnails_with_tools(
            &tools,
            &media_path,
            duration_secs,
            &thumb_dir,
            1,
            &cancel,
        )
        .map_err(|err| {
            warn!(
                path = %media_path.display(),
                error = %err,
                "Failed to generate thumbnail"
            );
            format!("Failed to generate thumbnail for '{trimmed_rel}': {err}")
        })?;

        generated
            .first()
            .map(|p| p.to_string_lossy().into_owned())
            .ok_or_else(|| format!("No thumbnail produced for '{trimmed_rel}'."))
    })
    .await
    .map_err(|err| format!("Failed to run thumbnail task: {err}"))?
}

/// Configures and runs the Leonardo StoryForge Tauri 2 desktop application.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::default())
        .setup(|app| {
            let guard = init_logging(app.handle());
            app.manage(LogGuard(guard));
            info!(
                version = %app.package_info().version,
                sidecar_available = sidecar::check_sidecars_available(app.handle()),
                "Leonardo StoryForge backend initialized"
            );
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_app_info,
            get_whisper_status,
            download_whisper_model,
            init_episode,
            load_episode,
            save_storyboard,
            import_media_assets,
            get_audio_peaks,
            get_asset_thumbnail,
            analyze_voiceover,
            validate_storyboard,
            render_main_video,
            render_shorts,
            render_all,
            cancel_active_job,
            open_path_in_explorer,
        ])
        .run(tauri::generate_context!());

    if let Err(err) = result {
        eprintln!("Error while running Leonardo StoryForge: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_test_dir(label: &str) -> PathBuf {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "storyforge_tauri_{label}_{}_{}",
            std::process::id(),
            seq
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn classifies_supported_media_extensions() {
        assert_eq!(
            classify_asset_kind(Path::new("clip.MP4")),
            Some(ImportedAssetKind::Video)
        );
        assert_eq!(
            classify_asset_kind(Path::new("frame.webp")),
            Some(ImportedAssetKind::Image)
        );
        assert_eq!(
            classify_asset_kind(Path::new("voiceover.mp3")),
            Some(ImportedAssetKind::Audio)
        );
        assert_eq!(classify_asset_kind(Path::new("notes.txt")), None);
    }

    #[test]
    fn resolves_episode_dir_and_storyboard_file_paths() {
        let (dir, sb) = resolve_episode_and_storyboard_paths("episodes/rome").expect("dir path");
        assert_eq!(dir, PathBuf::from("episodes/rome"));
        assert_eq!(sb, PathBuf::from("episodes/rome").join("storyboard.json"));

        let (dir2, sb2) =
            resolve_episode_and_storyboard_paths("episodes/rome/storyboard.json").expect("sb path");
        assert_eq!(dir2, PathBuf::from("episodes/rome"));
        assert_eq!(sb2, PathBuf::from("episodes/rome/storyboard.json"));

        assert!(resolve_episode_and_storyboard_paths("   ").is_err());
    }

    #[test]
    fn unique_destination_avoids_collisions() {
        let dir = temp_test_dir("collision");
        let first = unique_destination_path(&dir, "intro.mp4");
        assert_eq!(first, dir.join("intro.mp4"));

        fs::write(&first, b"v1").expect("write first");
        let second = unique_destination_path(&dir, "intro.mp4");
        assert_eq!(second, dir.join("intro_1.mp4"));

        fs::write(&second, b"v2").expect("write second");
        let third = unique_destination_path(&dir, "intro.mp4");
        assert_eq!(third, dir.join("intro_2.mp4"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalizes_relative_asset_paths_with_forward_slashes() {
        let dir = temp_test_dir("rel");
        let assets = dir.join("assets");
        fs::create_dir_all(&assets).expect("create assets");
        let file = assets.join("scene.png");
        fs::write(&file, b"img").expect("write img");

        let rel = normalize_relative_asset_path(&dir, &file);
        assert_eq!(rel, "assets/scene.png");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn builds_cache_key_and_sanitizes_asset_cache_id() {
        let dir = temp_test_dir("cache_key");
        let file = dir.join("intro clip.mp4");
        fs::write(&file, b"0123456789").expect("write sample");

        let key = build_analysis_cache_key(&file).expect("cache key");
        assert_eq!(key.source_path, file);
        assert_eq!(key.file_size, 10);

        let cache_id = sanitize_asset_cache_id("assets/intro clip.mp4", &key);
        assert!(cache_id.starts_with("assets_intro_clip_mp4_10_"));
        assert!(!cache_id.contains('/'));
        assert!(!cache_id.contains(' '));

        let empty_id = sanitize_asset_cache_id("///", &key);
        assert!(empty_id.starts_with("asset_10_"));

        let _ = fs::remove_dir_all(&dir);
    }
}
