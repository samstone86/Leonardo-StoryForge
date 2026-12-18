//! External tool and Whisper GGML model resolution helpers.

use std::env;
use std::path::{Path, PathBuf};

use leonardo_core::models::WhisperModelSize;
use leonardo_core::ToolPaths;

use crate::error::{Result, StoryforgeError};

/// Environment variable allowing explicit override of the Whisper GGML model path or size.
pub const STORYFORGE_WHISPER_MODEL_ENV: &str = "STORYFORGE_WHISPER_MODEL";

/// Environment variable allowing explicit override of the `whisper-cli` executable path.
pub const STORYFORGE_WHISPER_CLI_ENV: &str = "STORYFORGE_WHISPER_CLI";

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
/// Checks StoryForge CLI and Tauri Desktop folders first, then falls back to
/// Leonardo PreCut CLI and Tauri folders so Desktop & CLI share 100% of downloaded
/// models seamlessly.
pub fn default_whisper_model_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(local) = local_app_data_dir() {
        push_unique(
            &mut dirs,
            local.join("leonardo-storyforge").join("whisper-models"),
        );
    }
    if let Some(roaming) = roaming_app_data_dir() {
        push_unique(
            &mut dirs,
            roaming
                .join("de.leonardostoryforge.tool")
                .join("whisper-models"),
        );
    }
    if let Some(local) = local_app_data_dir() {
        push_unique(
            &mut dirs,
            local.join("leonardo-precut").join("whisper-models"),
        );
    }
    if let Some(roaming) = roaming_app_data_dir() {
        push_unique(
            &mut dirs,
            roaming
                .join("de.leonardoprecut.tool")
                .join("whisper-models"),
        );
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

/// Returns the preferred local AppData directory for storing downloaded StoryForge binaries
/// (such as `whisper-cli`).
pub fn default_storyforge_bin_dir() -> PathBuf {
    local_app_data_dir()
        .unwrap_or_else(env::temp_dir)
        .join("leonardo-storyforge")
        .join("bin")
}

/// Returns the ordered list of default binary directories searched for `whisper-cli` /
/// `whisper-main`:
/// 1. Sibling directory of the running executable
/// 2. `<local_app_data>/leonardo-storyforge/bin`
/// 3. `<roaming_app_data>/de.leonardostoryforge.tool/bin` (Tauri AppData on Windows)
/// 4. `<local_app_data>/leonardo-precut/bin`
/// 5. `<roaming_app_data>/de.leonardoprecut.tool/bin`
pub fn default_whisper_bin_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(exe_dir) = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        push_unique(&mut dirs, exe_dir);
    }
    if let Some(local) = local_app_data_dir() {
        push_unique(&mut dirs, local.join("leonardo-storyforge").join("bin"));
    }
    if let Some(roaming) = roaming_app_data_dir() {
        push_unique(
            &mut dirs,
            roaming.join("de.leonardostoryforge.tool").join("bin"),
        );
    }
    if let Some(local) = local_app_data_dir() {
        push_unique(&mut dirs, local.join("leonardo-precut").join("bin"));
    }
    if let Some(roaming) = roaming_app_data_dir() {
        push_unique(
            &mut dirs,
            roaming.join("de.leonardoprecut.tool").join("bin"),
        );
    }
    dirs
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

/// Discovers `ffmpeg`, `ffprobe`, and `whisper-cli` on `PATH`, `STORYFORGE_WHISPER_CLI`,
/// optional `extra_bin_dirs`, and standard StoryForge / Tauri binary directories.
pub fn discover_tools(extra_bin_dirs: &[PathBuf]) -> ToolPaths {
    let env_val = env::var(STORYFORGE_WHISPER_CLI_ENV).ok();
    discover_tools_with_env(extra_bin_dirs, env_val.as_deref())
}

/// Pure, testable helper behind [`discover_tools`] accepting an explicit
/// `STORYFORGE_WHISPER_CLI` environment override.
///
/// Resolution order for `whisper_cli`:
/// 1. `whisper_env_override` (if non-empty and points to an existing file)
/// 2. System `PATH` (`whisper-cli`, then `whisper-main`)
/// 3. `extra_bin_dirs`, then [`default_whisper_bin_dirs()`] (`whisper-cli`, then `whisper-main`,
///    including target-triple suffixed names such as `whisper-cli-x86_64-pc-windows-msvc.exe`)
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

    tools.whisper_cli = resolve_whisper_cli_with_env(
        extra_bin_dirs,
        whisper_env_override,
        tools.whisper_cli.take(),
    );

    tools
}

fn resolve_whisper_cli_with_env(
    extra_bin_dirs: &[PathBuf],
    whisper_env_override: Option<&str>,
    system_path_fallback: Option<PathBuf>,
) -> Option<PathBuf> {
    if let Some(env_path) = whisper_env_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    {
        return Some(env_path);
    }

    if let Some(found) = find_in_system_path("whisper-cli")
        .or_else(|| find_in_system_path("whisper-main"))
        .or(system_path_fallback)
    {
        return Some(found);
    }

    if let Some(found) = find_whisper_in_dirs(extra_bin_dirs) {
        return Some(found);
    }

    let default_dirs = default_whisper_bin_dirs();
    find_whisper_in_dirs(&default_dirs)
}

fn find_whisper_in_dirs(dirs: &[PathBuf]) -> Option<PathBuf> {
    find_binary_in_dirs(dirs, "whisper-cli").or_else(|| find_binary_in_dirs(dirs, "whisper-main"))
}

fn find_in_system_path(base_name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    #[cfg(windows)]
    let candidates = [format!("{base_name}.exe"), base_name.to_string()];
    #[cfg(not(windows))]
    let candidates = [base_name.to_string()];

    for dir in env::split_paths(&path_var) {
        for name in &candidates {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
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

fn push_unique(dirs: &mut Vec<PathBuf>, dir: PathBuf) {
    if !dirs.contains(&dir) {
        dirs.push(dir);
    }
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

fn roaming_app_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        env::var_os("APPDATA")
            .or_else(|| env::var_os("LOCALAPPDATA"))
            .map(PathBuf::from)
    }
    #[cfg(not(target_os = "windows"))]
    {
        local_app_data_dir()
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
    fn find_whisper_in_dirs_supports_cli_main_and_target_triple_suffix() {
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
        assert_eq!(find_whisper_in_dirs(extra), Some(suffixed_path.clone()));

        // 2. Plain whisper-cli takes precedence over suffixed.
        let cli_name = if cfg!(windows) {
            "whisper-cli.exe"
        } else {
            "whisper-cli"
        };
        let cli_path = dir.join(cli_name);
        fs::write(&cli_path, b"bin").expect("write cli");
        assert_eq!(find_whisper_in_dirs(extra), Some(cli_path));

        // 3. Falls back to whisper-main when whisper-cli is absent.
        let main_dir = make_temp_dir("bin_discovery_main");
        let main_name = if cfg!(windows) {
            "whisper-main.exe"
        } else {
            "whisper-main"
        };
        let main_path = main_dir.join(main_name);
        fs::write(&main_path, b"bin").expect("write main");
        assert_eq!(
            find_whisper_in_dirs(std::slice::from_ref(&main_dir)),
            Some(main_path)
        );

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&main_dir);
    }

    #[test]
    fn default_whisper_model_and_bin_dirs_include_storyforge_and_tauri_paths() {
        let model_dirs = default_whisper_model_dirs();
        let has_model_suffix = |app: &str| {
            model_dirs
                .iter()
                .any(|d| d.ends_with(Path::new(app).join("whisper-models")))
        };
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
