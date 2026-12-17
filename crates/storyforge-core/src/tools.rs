//! External tool and Whisper GGML model resolution helpers.

use std::env;
use std::path::{Path, PathBuf};

use leonardo_core::models::WhisperModelSize;
use leonardo_core::ToolPaths;

use crate::error::{Result, StoryforgeError};

/// Environment variable allowing explicit override of the Whisper GGML model path or size.
pub const STORYFORGE_WHISPER_MODEL_ENV: &str = "STORYFORGE_WHISPER_MODEL";

/// Parses a model size label (`"tiny"`, `"base"`, `"small"`) case-insensitively.
pub fn parse_whisper_model_size(raw: &str) -> Option<WhisperModelSize> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "tiny" | "ggml-tiny.bin" => Some(WhisperModelSize::Tiny),
        "base" | "ggml-base.bin" => Some(WhisperModelSize::Base),
        "small" | "ggml-small.bin" => Some(WhisperModelSize::Small),
        _ => None,
    }
}

/// Returns the canonical lowercase string label for a [`WhisperModelSize`].
pub const fn whisper_model_size_label(size: WhisperModelSize) -> &'static str {
    match size {
        WhisperModelSize::Tiny => "tiny",
        WhisperModelSize::Base => "base",
        WhisperModelSize::Small => "small",
    }
}

/// Returns the default user AppData directories searched for Whisper GGML models.
///
/// Checks `leonardo-storyforge/whisper-models` first and falls back to
/// `leonardo-precut/whisper-models` so users who already downloaded models in PreCut
/// can reuse them seamlessly.
pub fn default_whisper_model_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(base) = local_app_data_dir() {
        dirs.push(base.join("leonardo-storyforge").join("whisper-models"));
        dirs.push(base.join("leonardo-precut").join("whisper-models"));
    }
    dirs
}

/// Returns the preferred local AppData directory for storing downloaded StoryForge Whisper models.
pub fn default_storyforge_models_dir() -> PathBuf {
    local_app_data_dir()
        .unwrap_or_else(env::temp_dir)
        .join("leonardo-storyforge")
        .join("whisper-models")
}

/// Resolves the Whisper GGML model file and inferred [`WhisperModelSize`].
///
/// Resolution order:
/// 1. Explicit `model_arg`:
///    - Existing direct file path on disk
///    - Size alias (`"tiny" | "base" | "small"`) searched across `extra_dirs` and AppData dirs
/// 2. `STORYFORGE_WHISPER_MODEL` environment variable (direct file path or size alias)
/// 3. Default `"base"` (then `"tiny"`, `"small"`) across `extra_dirs` and AppData dirs
pub fn resolve_whisper_model(
    model_arg: Option<&str>,
    extra_dirs: &[PathBuf],
) -> Result<(PathBuf, WhisperModelSize)> {
    let env_val = env::var(STORYFORGE_WHISPER_MODEL_ENV).ok();
    resolve_whisper_model_with_env(model_arg, env_val.as_deref(), extra_dirs)
}

/// Pure, testable helper behind [`resolve_whisper_model`] accepting an explicit env override.
pub fn resolve_whisper_model_with_env(
    model_arg: Option<&str>,
    env_override: Option<&str>,
    extra_dirs: &[PathBuf],
) -> Result<(PathBuf, WhisperModelSize)> {
    let mut search_dirs: Vec<PathBuf> = extra_dirs.to_vec();
    search_dirs.extend(default_whisper_model_dirs());

    let effective_spec = model_arg
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| env_override.map(str::trim).filter(|s| !s.is_empty()));

    if let Some(spec) = effective_spec {
        let direct = Path::new(spec);
        if direct.is_file() {
            let inferred = infer_model_size_from_path(direct).unwrap_or(WhisperModelSize::Base);
            return Ok((direct.to_path_buf(), inferred));
        }

        if let Some(size) = parse_whisper_model_size(spec) {
            if let Some(found) = find_model_in_dirs(size, &search_dirs) {
                return Ok((found, size));
            }
            return Err(StoryforgeError::ModelNotFound(format!(
                "Whisper model '{}' ({}) not found in searched directories: {}",
                spec,
                size.file_name(),
                format_dirs(&search_dirs)
            )));
        }

        return Err(StoryforgeError::ModelNotFound(format!(
            "Whisper model path '{spec}' does not exist and is not a recognized size (tiny|base|small)"
        )));
    }

    for size in [
        WhisperModelSize::Base,
        WhisperModelSize::Small,
        WhisperModelSize::Tiny,
    ] {
        if let Some(found) = find_model_in_dirs(size, &search_dirs) {
            return Ok((found, size));
        }
    }

    Err(StoryforgeError::ModelNotFound(format!(
        "No Whisper GGML model (ggml-base.bin / ggml-tiny.bin / ggml-small.bin) found in: {}",
        format_dirs(&search_dirs)
    )))
}

/// Discovers `ffmpeg`, `ffprobe`, and `whisper-cli` on `PATH` and in optional `extra_bin_dirs`.
pub fn discover_tools(extra_bin_dirs: &[PathBuf]) -> ToolPaths {
    let mut tools = ToolPaths::from_system_path();

    if tools.ffmpeg.is_none() {
        tools.ffmpeg = find_binary_in_dirs(extra_bin_dirs, "ffmpeg");
    }
    if tools.ffprobe.is_none() {
        tools.ffprobe = find_binary_in_dirs(extra_bin_dirs, "ffprobe");
    }
    if tools.whisper_cli.is_none() {
        tools.whisper_cli = find_binary_in_dirs(extra_bin_dirs, "whisper-cli");
    }

    tools
}

fn find_model_in_dirs(size: WhisperModelSize, dirs: &[PathBuf]) -> Option<PathBuf> {
    let file_name = size.file_name();
    for dir in dirs {
        let candidate = dir.join(file_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_binary_in_dirs(dirs: &[PathBuf], base_name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    let candidates = [
        format!("{base_name}.exe"),
        format!("{base_name}-x86_64-pc-windows-msvc.exe"),
        base_name.to_string(),
    ];
    #[cfg(not(windows))]
    let candidates = [base_name.to_string()];

    for dir in dirs {
        for name in &candidates {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn infer_model_size_from_path(path: &Path) -> Option<WhisperModelSize> {
    let file_name = path.file_name()?.to_str()?.to_ascii_lowercase();
    if file_name.contains("tiny") {
        Some(WhisperModelSize::Tiny)
    } else if file_name.contains("small") {
        Some(WhisperModelSize::Small)
    } else if file_name.contains("base") {
        Some(WhisperModelSize::Base)
    } else {
        None
    }
}

fn format_dirs(dirs: &[PathBuf]) -> String {
    if dirs.is_empty() {
        return "<none>".to_string();
    }
    dirs.iter()
        .map(|d| d.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

fn local_app_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        env::var_os("LOCALAPPDATA")
            .or_else(|| env::var_os("APPDATA"))
            .map(PathBuf::from)
    }
    #[cfg(target_os = "macos")]
    {
        env::var_os("HOME").map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
        })
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    fn make_temp_dir(label: &str) -> PathBuf {
        let seq = DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!(
            "storyforge_tools_{label}_{}_{}",
            std::process::id(),
            seq
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn resolve_whisper_model_prefers_direct_path_then_env_then_size_in_dirs() {
        let dir = make_temp_dir("resolve");
        let direct_model = dir.join("custom-small.bin");
        let base_model = dir.join("ggml-base.bin");
        fs::write(&direct_model, b"dummy").expect("write direct model");
        fs::write(&base_model, b"dummy").expect("write base model");

        let direct_str = direct_model.to_string_lossy().to_string();
        let (path, size) =
            resolve_whisper_model_with_env(Some(&direct_str), None, &[]).expect("direct path");
        assert_eq!(path, direct_model);
        assert_eq!(size, WhisperModelSize::Small);

        let (env_path, env_size) =
            resolve_whisper_model_with_env(None, Some(&direct_str), &[]).expect("env direct");
        assert_eq!(env_path, direct_model);
        assert_eq!(env_size, WhisperModelSize::Small);

        let (dir_path, dir_size) =
            resolve_whisper_model_with_env(Some("base"), None, std::slice::from_ref(&dir))
                .expect("size lookup");
        assert_eq!(dir_path, base_model);
        assert_eq!(dir_size, WhisperModelSize::Base);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_whisper_model_reports_missing_file() {
        let missing = resolve_whisper_model_with_env(Some("does-not-exist.bin"), None, &[]);
        assert!(matches!(missing, Err(StoryforgeError::ModelNotFound(_))));
    }
}
