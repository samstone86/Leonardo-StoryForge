//! External tool and Whisper GGML model resolution helpers.
//!
//! Whisper CLI and GGML model discovery is delegated to [`leonardo_core::whisper_setup`],
//! preserving StoryForge-specific environment variable overrides (`STORYFORGE_WHISPER_CLI`,
//! `STORYFORGE_WHISPER_MODEL`) alongside the shared `LEONARDO_WHISPER_*` overrides.

use std::env;
use std::path::{Path, PathBuf};

use leonardo_core::models::WhisperModelSize;
use leonardo_core::whisper_setup;
use leonardo_core::{MediaError, ToolPaths};

pub use leonardo_core::whisper_setup::{
    default_whisper_bin_dirs, default_whisper_model_dirs, parse_whisper_model_size,
    whisper_model_size_label, LEONARDO_WHISPER_CLI_ENV, LEONARDO_WHISPER_MODEL_ENV,
};

use crate::error::{Result, StoryforgeError};

/// Environment variable allowing explicit override of the Whisper GGML model path or size.
pub const STORYFORGE_WHISPER_MODEL_ENV: &str = "STORYFORGE_WHISPER_MODEL";

/// Environment variable allowing explicit override of the `whisper-cli` executable path.
pub const STORYFORGE_WHISPER_CLI_ENV: &str = "STORYFORGE_WHISPER_CLI";

/// Returns the preferred local AppData directory for storing downloaded StoryForge Whisper models.
pub fn default_storyforge_models_dir() -> PathBuf {
    local_app_data_dir()
        .unwrap_or_else(env::temp_dir)
        .join("leonardo-storyforge")
        .join("whisper-models")
}

/// Returns the preferred local AppData directory for storing downloaded StoryForge binaries
/// (such as `whisper-cli`).
pub fn default_storyforge_bin_dir() -> PathBuf {
    local_app_data_dir()
        .unwrap_or_else(env::temp_dir)
        .join("leonardo-storyforge")
        .join("bin")
}

/// Resolves the Whisper GGML model file and inferred [`WhisperModelSize`].
///
/// Resolution order (via [`leonardo_core::whisper_setup::resolve_whisper_model`]):
/// 1. Explicit `model_arg` (direct file path or size alias searched across `extra_dirs` and
///    [`default_whisper_model_dirs()`])
/// 2. `STORYFORGE_WHISPER_MODEL`, then `LEONARDO_WHISPER_MODEL` environment variable
/// 3. First available model in `[Base, Small, Tiny]` order across `extra_dirs` and
///    [`default_whisper_model_dirs()`]
pub fn resolve_whisper_model(
    model_arg: Option<&str>,
    extra_dirs: &[PathBuf],
) -> Result<(PathBuf, WhisperModelSize)> {
    whisper_setup::resolve_whisper_model(
        model_arg,
        &[STORYFORGE_WHISPER_MODEL_ENV, LEONARDO_WHISPER_MODEL_ENV],
        extra_dirs,
    )
    .map_err(map_model_resolution_error)
}

/// Pure, testable helper behind [`resolve_whisper_model`] accepting an explicit env override.
pub fn resolve_whisper_model_with_env(
    model_arg: Option<&str>,
    env_override: Option<&str>,
    extra_dirs: &[PathBuf],
) -> Result<(PathBuf, WhisperModelSize)> {
    let mut search_dirs: Vec<PathBuf> = extra_dirs.to_vec();
    for dir in default_whisper_model_dirs() {
        if !search_dirs.contains(&dir) {
            search_dirs.push(dir);
        }
    }
    whisper_setup::resolve_whisper_model_with_env(model_arg, env_override, &search_dirs)
        .map_err(map_model_resolution_error)
}

/// Discovers `ffmpeg`, `ffprobe`, and `whisper-cli` on `PATH`, `STORYFORGE_WHISPER_CLI` /
/// `LEONARDO_WHISPER_CLI`, optional `extra_bin_dirs`, and standard Leonardo / StoryForge / Tauri
/// binary directories.
pub fn discover_tools(extra_bin_dirs: &[PathBuf]) -> ToolPaths {
    let mut tools = ToolPaths::from_system_path();

    if tools.ffmpeg.is_none() {
        tools.ffmpeg = find_binary_in_dirs(extra_bin_dirs, "ffmpeg");
    }
    if tools.ffprobe.is_none() {
        tools.ffprobe = find_binary_in_dirs(extra_bin_dirs, "ffprobe");
    }

    tools.whisper_cli = whisper_setup::resolve_whisper_cli(
        &[STORYFORGE_WHISPER_CLI_ENV, LEONARDO_WHISPER_CLI_ENV],
        extra_bin_dirs,
    )
    .or(tools.whisper_cli);

    tools
}

/// Pure, testable helper behind [`discover_tools`] accepting an explicit
/// `STORYFORGE_WHISPER_CLI` environment override.
pub fn discover_tools_with_env(
    extra_bin_dirs: &[PathBuf],
    whisper_env_override: Option<&str>,
) -> ToolPaths {
    let mut tools = ToolPaths::from_system_path();

    if tools.ffmpeg.is_none() {
        tools.ffmpeg = find_binary_in_dirs(extra_bin_dirs, "ffmpeg");
    }
    if tools.ffprobe.is_none() {
        tools.ffprobe = find_binary_in_dirs(extra_bin_dirs, "ffprobe");
    }

    let fallback_dirs = default_whisper_bin_dirs();
    tools.whisper_cli = whisper_setup::resolve_whisper_cli_with_env(
        &[whisper_env_override],
        extra_bin_dirs,
        &fallback_dirs,
        true,
    )
    .or(tools.whisper_cli);

    tools
}

fn map_model_resolution_error(err: MediaError) -> StoryforgeError {
    match err {
        MediaError::InvalidInput(msg) => StoryforgeError::ModelNotFound(msg),
        other => StoryforgeError::Media(other),
    }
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
        if let Some(prefixed) = find_prefixed_binary_in_dir(dir, base_name) {
            return Some(prefixed);
        }
    }
    None
}

fn find_prefixed_binary_in_dir(dir: &Path, base_name: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let prefix = format!("{base_name}-");
    let mut matches = Vec::new();

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !file_name.starts_with(&prefix) {
            continue;
        }
        let matches_ext = if cfg!(windows) {
            file_name.to_ascii_lowercase().ends_with(".exe")
        } else {
            !file_name.ends_with(".part")
                && !file_name.ends_with(".tmp")
                && !file_name.ends_with(".bak")
        };
        if matches_ext {
            matches.push(path);
        }
    }

    matches.sort();
    matches.into_iter().next()
}

fn local_app_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        env::var_os("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .or_else(|| env::var_os("APPDATA").filter(|v| !v.is_empty()))
            .map(PathBuf::from)
    }
    #[cfg(target_os = "macos")]
    {
        env::var_os("HOME").filter(|v| !v.is_empty()).map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
        })
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|home| PathBuf::from(home).join(".local/share"))
            })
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

    #[test]
    fn discover_tools_with_env_prefers_whisper_cli_env_override() {
        let dir = make_temp_dir("env_override");
        let custom_bin = dir.join(if cfg!(windows) {
            "custom-whisper.exe"
        } else {
            "custom-whisper"
        });
        fs::write(&custom_bin, b"binary").expect("write custom whisper");

        let custom_str = custom_bin.to_string_lossy().to_string();
        let tools = discover_tools_with_env(&[], Some(&custom_str));
        assert_eq!(tools.whisper_cli.as_deref(), Some(custom_bin.as_path()));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_whisper_cli_supports_cli_main_and_target_triple_suffix() {
        let dir = make_temp_dir("bin_discovery");
        let extra = std::slice::from_ref(&dir);

        // 1. Target-triple suffixed binary is discovered.
        let suffixed_name = if cfg!(windows) {
            "whisper-cli-x86_64-pc-windows-msvc.exe"
        } else {
            "whisper-cli-aarch64-apple-darwin"
        };
        let suffixed_path = dir.join(suffixed_name);
        fs::write(&suffixed_path, b"bin").expect("write suffixed");
        let found_suffixed = whisper_setup::resolve_whisper_cli_with_env(&[], extra, &[], false);
        assert_eq!(found_suffixed, Some(suffixed_path));

        // 2. Plain whisper-cli takes precedence over suffixed.
        let cli_name = if cfg!(windows) {
            "whisper-cli.exe"
        } else {
            "whisper-cli"
        };
        let cli_path = dir.join(cli_name);
        fs::write(&cli_path, b"bin").expect("write cli");
        let found_cli = whisper_setup::resolve_whisper_cli_with_env(&[], extra, &[], false);
        assert_eq!(found_cli, Some(cli_path));

        // 3. Falls back to whisper-main when whisper-cli is absent.
        let main_dir = make_temp_dir("bin_discovery_main");
        let main_name = if cfg!(windows) {
            "whisper-main.exe"
        } else {
            "whisper-main"
        };
        let main_path = main_dir.join(main_name);
        fs::write(&main_path, b"bin").expect("write main");
        let found_main = whisper_setup::resolve_whisper_cli_with_env(
            &[],
            std::slice::from_ref(&main_dir),
            &[],
            false,
        );
        assert_eq!(found_main, Some(main_path));

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&main_dir);
    }

    #[test]
    fn default_whisper_model_and_bin_dirs_include_shared_storyforge_and_tauri_paths() {
        let model_dirs = default_whisper_model_dirs();
        let has_model_suffix = |app: &str| {
            model_dirs
                .iter()
                .any(|d| d.ends_with(Path::new(app).join("whisper-models")))
        };
        assert!(has_model_suffix("leonardo"));
        assert!(has_model_suffix("leonardo-storyforge"));
        assert!(has_model_suffix("de.leonardostoryforge.tool"));
        assert!(has_model_suffix("leonardo-precut"));
        assert!(has_model_suffix("de.leonardoprecut.tool"));

        let bin_dirs = default_whisper_bin_dirs();
        let has_bin_suffix = |app: &str| {
            bin_dirs
                .iter()
                .any(|d| d.ends_with(Path::new(app).join("bin")))
        };
        assert!(has_bin_suffix("leonardo"));
        assert!(has_bin_suffix("leonardo-storyforge"));
        assert!(has_bin_suffix("de.leonardostoryforge.tool"));
        assert!(has_bin_suffix("leonardo-precut"));
        assert!(has_bin_suffix("de.leonardoprecut.tool"));

        if let Some(exe_dir) = env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
        {
            assert_eq!(bin_dirs.first(), Some(&exe_dir));
        }

        assert!(
            default_storyforge_bin_dir().ends_with(Path::new("leonardo-storyforge").join("bin"))
        );
    }
}
