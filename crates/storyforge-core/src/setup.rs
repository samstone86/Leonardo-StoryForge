//! Environment setup, status inspection, and `curl`-based Whisper model/binary downloads.
//!
//! All `curl` download and asset resolution primitives are delegated to
//! [`leonardo_core::whisper_setup`].

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use leonardo_core::models::WhisperModelSize;
use leonardo_core::whisper_setup;
use leonardo_core::{MediaError, ToolPaths};
use serde::{Deserialize, Serialize};

pub use leonardo_core::whisper_setup::{
    whisper_release_asset_name, WHISPER_CLI_RELEASE_BASE_URL as WHISPER_RELEASE_BASE_URL,
};

use crate::error::{Result, StoryforgeError};
use crate::tools::{
    default_storyforge_bin_dir, default_storyforge_models_dir, default_whisper_model_dirs,
    whisper_model_size_label,
};

/// Snapshot of external tool availability and installed Whisper GGML models.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupStatus {
    /// Resolved path to `ffmpeg`, if available.
    pub ffmpeg: Option<PathBuf>,
    /// Resolved path to `ffprobe`, if available.
    pub ffprobe: Option<PathBuf>,
    /// Resolved path to `whisper-cli` (or `whisper-main`), if available.
    pub whisper_cli: Option<PathBuf>,
    /// Preferred local AppData directory for StoryForge Whisper GGML models.
    pub models_dir: PathBuf,
    /// Preferred local AppData directory for StoryForge managed binaries (`whisper-cli`).
    pub bin_dir: PathBuf,
    /// Installed Whisper model labels (`"tiny"`, `"base"`, `"small"`) found across model dirs.
    pub installed_models: Vec<String>,
}

/// Result returned by `storyforge setup`, combining refreshed status with any new downloads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupReport {
    /// Refreshed tool and Whisper model availability status.
    pub status: SetupStatus,
    /// Path to the Whisper GGML model downloaded or verified during setup, if requested.
    pub downloaded_model: Option<PathBuf>,
    /// Path to the `whisper-cli` binary downloaded or verified during setup, if requested.
    pub installed_whisper_cli: Option<PathBuf>,
}

/// Collects the current tool and installed Whisper model status across all
/// [`default_whisper_model_dirs()`].
pub fn collect_setup_status(tools: &ToolPaths) -> SetupStatus {
    let model_dirs = default_whisper_model_dirs();
    collect_setup_status_in_dirs(
        tools,
        &model_dirs,
        default_storyforge_models_dir(),
        default_storyforge_bin_dir(),
    )
}

fn collect_setup_status_in_dirs(
    tools: &ToolPaths,
    model_dirs: &[PathBuf],
    models_dir: PathBuf,
    bin_dir: PathBuf,
) -> SetupStatus {
    let installed_models = whisper_setup::list_installed_whisper_models_in_dirs(model_dirs)
        .into_iter()
        .map(|size| whisper_model_size_label(size).to_string())
        .collect();

    SetupStatus {
        ffmpeg: tools.ffmpeg.clone(),
        ffprobe: tools.ffprobe.clone(),
        whisper_cli: tools.whisper_cli.clone(),
        models_dir,
        bin_dir,
        installed_models,
    }
}

/// Downloads `url` to `dest_path` using `curl` with atomic temporary-file commit and
/// cooperative cancellation via `cancel`.
pub fn download_file_with_curl(url: &str, dest_path: &Path, cancel: &AtomicBool) -> Result<()> {
    whisper_setup::download_file_with_curl(url, dest_path, None, cancel, |_| {})
        .map_err(map_setup_error)
}

/// Downloads a Whisper GGML model (`tiny` | `base` | `small`) into `target_dir`.
///
/// Skips downloading when the target file is already present and non-empty unless `force` is `true`.
pub fn download_whisper_model_to_dir(
    model: WhisperModelSize,
    target_dir: &Path,
    force: bool,
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    whisper_setup::download_whisper_model_with_progress(model, target_dir, force, cancel, |_| {})
        .map_err(map_setup_error)
}

/// Downloads the prebuilt `whisper-cli` binary for the current platform into `target_dir`.
///
/// Sets executable permissions (`0o755`) on Unix systems and skips downloading when the target
/// binary is already present and non-empty unless `force` is `true`.
pub fn download_whisper_binary_to_dir(
    target_dir: &Path,
    force: bool,
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    whisper_setup::download_whisper_binary_with_progress(target_dir, force, cancel, |_| {})
        .map_err(map_setup_error)
}

fn map_setup_error(err: MediaError) -> StoryforgeError {
    match err {
        MediaError::Cancelled => StoryforgeError::Cancelled,
        MediaError::InvalidInput(msg) => StoryforgeError::InvalidInput(msg),
        other => StoryforgeError::Media(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SETUP_SEQ: AtomicU64 = AtomicU64::new(0);

    fn make_temp_dir(label: &str) -> PathBuf {
        let seq = SETUP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "storyforge_setup_{label}_{}_{}",
            std::process::id(),
            seq
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn whisper_release_asset_name_and_base_url_delegate_to_leonardo_core() {
        assert_eq!(
            WHISPER_RELEASE_BASE_URL,
            whisper_setup::WHISPER_CLI_RELEASE_BASE_URL
        );
        assert_eq!(
            whisper_setup::whisper_release_asset_name_for("windows", "x86_64"),
            Some("whisper-cli-windows-x64.exe")
        );
        assert_eq!(
            whisper_setup::whisper_release_asset_name_for("macos", "aarch64"),
            Some("whisper-cli-macos-arm64")
        );
        assert_eq!(
            whisper_setup::whisper_release_asset_name_for("macos", "x86_64"),
            Some("whisper-cli-macos-x64")
        );
        assert_eq!(
            whisper_setup::whisper_release_asset_name_for("linux", "x86_64"),
            None
        );
        assert_eq!(
            whisper_setup::whisper_release_asset_name_for("windows", "aarch64"),
            None
        );
    }

    #[test]
    fn collect_setup_status_detects_non_empty_models_across_dirs() {
        let dir_a = make_temp_dir("status_a");
        let dir_b = make_temp_dir("status_b");

        fs::write(dir_a.join("ggml-tiny.bin"), b"tiny-bytes").expect("write tiny");
        // Empty file must be ignored.
        fs::write(dir_a.join("ggml-base.bin"), b"").expect("write empty base");
        fs::write(dir_b.join("ggml-small.bin"), b"small-bytes").expect("write small");

        let tools = ToolPaths {
            ffmpeg: Some(PathBuf::from("/usr/bin/ffmpeg")),
            ffprobe: None,
            whisper_cli: Some(PathBuf::from("/usr/bin/whisper-cli")),
        };

        let status = collect_setup_status_in_dirs(
            &tools,
            &[dir_a.clone(), dir_b.clone()],
            dir_a.clone(),
            dir_b.clone(),
        );

        assert_eq!(status.ffmpeg, Some(PathBuf::from("/usr/bin/ffmpeg")));
        assert_eq!(status.ffprobe, None);
        assert_eq!(
            status.whisper_cli,
            Some(PathBuf::from("/usr/bin/whisper-cli"))
        );
        assert_eq!(status.models_dir, dir_a);
        assert_eq!(status.bin_dir, dir_b);
        assert_eq!(status.installed_models, ["tiny", "small"]);

        let _ = fs::remove_dir_all(&dir_a);
        let _ = fs::remove_dir_all(&dir_b);
    }

    #[test]
    fn download_helpers_skip_existing_non_empty_files_when_not_forced() {
        let dir = make_temp_dir("skip_existing");
        let cancel = AtomicBool::new(false);

        let model_path = dir.join(WhisperModelSize::Base.file_name());
        fs::write(&model_path, b"existing-model").expect("write model");
        let returned_model =
            download_whisper_model_to_dir(WhisperModelSize::Base, &dir, false, &cancel)
                .expect("skip existing model");
        assert_eq!(returned_model, model_path);

        if whisper_release_asset_name().is_some() {
            let bin_name = if cfg!(windows) {
                "whisper-cli.exe"
            } else {
                "whisper-cli"
            };
            let bin_path = dir.join(bin_name);
            fs::write(&bin_path, b"existing-bin").expect("write bin");
            let returned_bin =
                download_whisper_binary_to_dir(&dir, false, &cancel).expect("skip existing bin");
            assert_eq!(returned_bin, bin_path);
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_file_with_curl_respects_pre_set_cancel_flag() {
        let dir = make_temp_dir("cancelled");
        let dest = dir.join("out.bin");
        let cancel = AtomicBool::new(true);

        let err = download_file_with_curl("https://example.invalid/file", &dest, &cancel)
            .expect_err("should cancel");
        assert!(err.is_cancelled());
        assert!(!dest.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
