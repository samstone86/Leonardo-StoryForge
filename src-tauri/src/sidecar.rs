//! Sidecar binary resolution (`ffmpeg`, `ffprobe`, `whisper-cli`), Whisper model
//! directory management, and FFmpeg LGPL license notice.

use std::env;
use std::path::{Path, PathBuf};

use leonardo_core::models::WhisperModelSize;
use leonardo_core::ToolPaths;
use storyforge_core::default_whisper_model_dirs;
use tauri::{AppHandle, Manager};

const WHISPER_BINARY_NAMES: [&str; 2] = ["whisper-cli", "whisper-main"];

/// User-facing LGPL notice for bundled or system FFmpeg and FFprobe binaries.
pub const FFMPEG_LGPL_NOTICE: &str = "\
Leonardo StoryForge uses FFmpeg and FFprobe (https://ffmpeg.org), licensed under the \
GNU Lesser General Public License (LGPL) version 2.1 or later (without GPL components). \
FFmpeg and FFprobe are invoked as standalone external processes and are not statically \
linked into the application. Source code and license information are available at \
https://ffmpeg.org/download.html.";

/// Returns the platform-specific executable filename for a binary base name.
fn executable_name(base: &str) -> String {
    if cfg!(target_os = "windows") {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

/// Checks whether a candidate path exists and points to a regular file.
fn existing_file(path: PathBuf) -> Option<PathBuf> {
    if path.is_file() {
        Some(path)
    } else {
        None
    }
}

/// Searches the system `PATH` environment variable for `binary_name`.
fn find_in_system_path(binary_name: &str) -> Option<PathBuf> {
    let exe_name = executable_name(binary_name);
    let path_var = env::var_os("PATH")?;

    for dir in env::split_paths(&path_var) {
        if let Some(found) = existing_file(dir.join(&exe_name)) {
            return Some(found);
        }
    }

    None
}

/// Checks bundled Tauri sidecar locations first (executable directory and resource directory).
fn find_bundled_sidecar(app: &AppHandle, binary_name: &str) -> Option<PathBuf> {
    let exe_name = executable_name(binary_name);

    // 1. Tauri places bundled externalBin executables next to the main executable.
    if let Ok(current_exe) = env::current_exe() {
        if let Some(exe_dir) = current_exe.parent() {
            if let Some(found) = existing_file(exe_dir.join(&exe_name)) {
                return Some(found);
            }
            if let Some(found) = find_prefixed_in_dir(&exe_dir.join("binaries"), binary_name) {
                return Some(found);
            }
        }
    }

    // 2. Check Tauri resource directory (packaged installers / dev layouts).
    if let Ok(resource_dir) = app.path().resource_dir() {
        if let Some(found) = existing_file(resource_dir.join(&exe_name)) {
            return Some(found);
        }
        if let Some(found) = existing_file(resource_dir.join("binaries").join(&exe_name)) {
            return Some(found);
        }
        if let Some(found) = find_prefixed_in_dir(&resource_dir.join("binaries"), binary_name) {
            return Some(found);
        }
    }

    None
}

/// Looks for a target-triple-suffixed binary (e.g. `ffmpeg-x86_64-pc-windows-msvc.exe`) in `dir`.
fn find_prefixed_in_dir(dir: &Path, binary_name: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let prefix = format!("{binary_name}-");

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let matches_ext = if cfg!(target_os = "windows") {
            file_name.ends_with(".exe")
        } else {
            true
        };
        if file_name.starts_with(&prefix) && matches_ext {
            return Some(path);
        }
    }

    None
}

/// Resolves a binary by checking bundled sidecars first, then falling back to system `PATH`.
pub fn resolve_binary(app: &AppHandle, binary_name: &str) -> Option<PathBuf> {
    find_bundled_sidecar(app, binary_name).or_else(|| find_in_system_path(binary_name))
}

/// Resolves the `ffmpeg` executable (bundled sidecar first, system `PATH` fallback).
pub fn resolve_ffmpeg(app: &AppHandle) -> Option<PathBuf> {
    resolve_binary(app, "ffmpeg")
}

/// Resolves the `ffprobe` executable (bundled sidecar first, system `PATH` fallback).
pub fn resolve_ffprobe(app: &AppHandle) -> Option<PathBuf> {
    resolve_binary(app, "ffprobe")
}

/// Resolves both `ffmpeg` and `ffprobe` executables, returning a clear error message if missing.
pub fn resolve_ffmpeg_binaries(app: &AppHandle) -> Result<(PathBuf, PathBuf), String> {
    let ffmpeg = resolve_ffmpeg(app);
    let ffprobe = resolve_ffprobe(app);

    match (ffmpeg, ffprobe) {
        (Some(ffmpeg_path), Some(ffprobe_path)) => Ok((ffmpeg_path, ffprobe_path)),
        (None, None) => Err(
            "FFmpeg and FFprobe were not found. Please ensure both binaries are bundled or installed on your system PATH."
                .to_string(),
        ),
        (None, Some(_)) => Err(
            "FFmpeg was not found. Please ensure FFmpeg is bundled or installed on your system PATH."
                .to_string(),
        ),
        (Some(_), None) => Err(
            "FFprobe was not found. Please ensure FFprobe is bundled or installed on your system PATH."
                .to_string(),
        ),
    }
}

/// Returns `true` when both `ffmpeg` and `ffprobe` are available (bundled or on `PATH`).
pub fn check_sidecars_available(app: &AppHandle) -> bool {
    resolve_ffmpeg(app).is_some() && resolve_ffprobe(app).is_some()
}

/// Resolves the `whisper.cpp` CLI executable (`whisper-cli` or `whisper-main`),
/// checking bundled sidecars first, then `<app_data_dir>/bin/<exe>`, and finally system `PATH`.
pub fn resolve_whisper(app: &AppHandle) -> Option<PathBuf> {
    for name in WHISPER_BINARY_NAMES {
        if let Some(found) = find_bundled_sidecar(app, name) {
            return Some(found);
        }
    }

    if let Ok(data_dir) = app.path().app_data_dir() {
        let bin_dir = data_dir.join("bin");
        for name in WHISPER_BINARY_NAMES {
            let candidate = bin_dir.join(executable_name(name));
            if let Some(found) = existing_file(candidate) {
                return Some(found);
            }
        }
    }

    for name in WHISPER_BINARY_NAMES {
        if let Some(found) = find_in_system_path(name) {
            return Some(found);
        }
    }

    None
}

/// Resolves all external media CLI tools (`ffmpeg`, `ffprobe`, `whisper-cli`) into a
/// [`ToolPaths`] struct for `storyforge-core` and `leonardo-core`.
pub fn resolve_tool_paths(app: &AppHandle) -> ToolPaths {
    ToolPaths {
        ffmpeg: resolve_ffmpeg(app),
        ffprobe: resolve_ffprobe(app),
        whisper_cli: resolve_whisper(app),
    }
}

/// Returns `<app_data_dir>/whisper-models`, creating the directory if it does not yet exist.
pub fn whisper_models_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|err| format!("Could not resolve application data directory: {err}"))?;

    let models_dir = data_dir.join("whisper-models");
    std::fs::create_dir_all(&models_dir).map_err(|err| {
        format!(
            "Could not create Whisper models directory '{}': {err}",
            models_dir.display()
        )
    })?;

    Ok(models_dir)
}

/// Returns the ordered list of directories searched for installed Whisper GGML models:
/// `<app_data_dir>/whisper-models` first, followed by shared `storyforge-core` AppData
/// directories (`leonardo-storyforge/whisper-models`, `leonardo-precut/whisper-models`).
pub fn whisper_model_search_dirs(app: &AppHandle) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(data_dir) = app.path().app_data_dir() {
        dirs.push(data_dir.join("whisper-models"));
    }
    for dir in default_whisper_model_dirs() {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// Returns the full local target file path for downloading a Whisper GGML model.
pub fn whisper_model_path(app: &AppHandle, model: WhisperModelSize) -> Result<PathBuf, String> {
    Ok(whisper_models_dir(app)?.join(model.file_name()))
}

/// Lists all Whisper GGML models currently installed as non-empty files in any known models dir.
pub fn list_installed_whisper_models(app: &AppHandle) -> Vec<WhisperModelSize> {
    let search_dirs = whisper_model_search_dirs(app);
    let candidates = [
        WhisperModelSize::Tiny,
        WhisperModelSize::Base,
        WhisperModelSize::Small,
    ];

    candidates
        .into_iter()
        .filter(|model| {
            let file_name = model.file_name();
            search_dirs.iter().any(|dir| {
                let path = dir.join(file_name);
                std::fs::metadata(&path)
                    .map(|meta| meta.is_file() && meta.len() > 0)
                    .unwrap_or(false)
            })
        })
        .collect()
}
