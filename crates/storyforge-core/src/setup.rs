//! Environment setup, status inspection, and `curl`-based Whisper model/binary downloads.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use leonardo_core::models::WhisperModelSize;
use leonardo_core::ToolPaths;
use serde::{Deserialize, Serialize};

use crate::error::{Result, StoryforgeError};
use crate::tools::{
    default_storyforge_bin_dir, default_storyforge_models_dir, default_whisper_model_dirs,
    whisper_model_size_label, STORYFORGE_WHISPER_CLI_ENV,
};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Base GitHub Releases URL for prebuilt StoryForge `whisper-cli` binaries.
pub const WHISPER_RELEASE_BASE_URL: &str =
    "https://github.com/samstone86/Leonardo-StoryForge/releases/latest/download";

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
    let installed_models = [
        WhisperModelSize::Tiny,
        WhisperModelSize::Base,
        WhisperModelSize::Small,
    ]
    .into_iter()
    .filter(|size| {
        let file_name = size.file_name();
        model_dirs
            .iter()
            .any(|dir| is_non_empty_file(&dir.join(file_name)))
    })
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

/// Returns the GitHub release asset filename for the current OS and CPU architecture, if
/// a prebuilt `whisper-cli` binary is published for it.
pub fn whisper_release_asset_name() -> Option<&'static str> {
    whisper_release_asset_name_for(std::env::consts::OS, std::env::consts::ARCH)
}

fn whisper_release_asset_name_for(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Some("whisper-cli-windows-x64.exe"),
        ("macos", "aarch64") => Some("whisper-cli-macos-arm64"),
        ("macos", "x86_64") => Some("whisper-cli-macos-x64"),
        _ => None,
    }
}

/// Downloads `url` to `dest_path` using `curl` with atomic temporary-file commit and
/// cooperative cancellation via `cancel`.
pub fn download_file_with_curl(url: &str, dest_path: &Path, cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::SeqCst) {
        return Err(StoryforgeError::Cancelled);
    }

    if let Some(parent) = dest_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|err| StoryforgeError::io(parent, err))?;
        }
    }

    let tmp_path = temp_part_path(dest_path);
    let _ = fs::remove_file(&tmp_path);

    let mut cmd = Command::new("curl");
    cmd.args(["-fL", "--retry", "2", "--silent", "--show-error", "-o"])
        .arg(&tmp_path)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|err| StoryforgeError::io(dest_path, err))?;

    let status = loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(&tmp_path);
            return Err(StoryforgeError::Cancelled);
        }

        match child.try_wait() {
            Ok(Some(exit_status)) => break exit_status,
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_file(&tmp_path);
                return Err(StoryforgeError::io(dest_path, err));
            }
        }
    };

    if !status.success() {
        let mut stderr_buf = String::new();
        if let Some(mut stderr) = child.stderr.take() {
            let _ = stderr.read_to_string(&mut stderr_buf);
        }
        let _ = fs::remove_file(&tmp_path);
        let detail = stderr_buf.trim();
        let message = if detail.is_empty() {
            format!("curl download from '{url}' failed (exit status: {status})")
        } else {
            format!("curl download from '{url}' failed: {detail}")
        };
        return Err(StoryforgeError::io(
            dest_path,
            std::io::Error::other(message),
        ));
    }

    if !is_non_empty_file(&tmp_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(StoryforgeError::io(
            dest_path,
            std::io::Error::other(format!("Downloaded file from '{url}' is empty or missing")),
        ));
    }

    if dest_path.exists() {
        let _ = fs::remove_file(dest_path);
    }
    fs::rename(&tmp_path, dest_path).map_err(|err| {
        let _ = fs::remove_file(&tmp_path);
        StoryforgeError::io(dest_path, err)
    })?;

    Ok(())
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
    fs::create_dir_all(target_dir).map_err(|err| StoryforgeError::io(target_dir, err))?;
    let dest_path = target_dir.join(model.file_name());

    if !force && is_non_empty_file(&dest_path) {
        return Ok(dest_path);
    }

    download_file_with_curl(model.download_url(), &dest_path, cancel)?;
    Ok(dest_path)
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
    let asset = whisper_release_asset_name().ok_or_else(|| {
        StoryforgeError::InvalidInput(format!(
            "No prebuilt whisper-cli binary available for {}/{}. Install whisper.cpp manually and place whisper-cli on PATH or set {STORYFORGE_WHISPER_CLI_ENV}.",
            std::env::consts::OS,
            std::env::consts::ARCH,
        ))
    })?;

    fs::create_dir_all(target_dir).map_err(|err| StoryforgeError::io(target_dir, err))?;
    let bin_name = if cfg!(windows) {
        "whisper-cli.exe"
    } else {
        "whisper-cli"
    };
    let dest_path = target_dir.join(bin_name);

    if !force && is_non_empty_file(&dest_path) {
        return Ok(dest_path);
    }

    let url = format!("{WHISPER_RELEASE_BASE_URL}/{asset}");
    download_file_with_curl(&url, &dest_path, cancel)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::Permissions::from_mode(0o755);
        fs::set_permissions(&dest_path, perms)
            .map_err(|err| StoryforgeError::io(&dest_path, err))?;
    }

    Ok(dest_path)
}

fn temp_part_path(dest_path: &Path) -> PathBuf {
    let mut tmp_os = dest_path.as_os_str().to_os_string();
    tmp_os.push(".part");
    PathBuf::from(tmp_os)
}

fn is_non_empty_file(path: &Path) -> bool {
    fs::metadata(path)
        .map(|meta| meta.is_file() && meta.len() > 0)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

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
    fn whisper_release_asset_name_maps_supported_platforms() {
        assert_eq!(
            whisper_release_asset_name_for("windows", "x86_64"),
            Some("whisper-cli-windows-x64.exe")
        );
        assert_eq!(
            whisper_release_asset_name_for("macos", "aarch64"),
            Some("whisper-cli-macos-arm64")
        );
        assert_eq!(
            whisper_release_asset_name_for("macos", "x86_64"),
            Some("whisper-cli-macos-x64")
        );
        assert_eq!(whisper_release_asset_name_for("linux", "x86_64"), None);
        assert_eq!(whisper_release_asset_name_for("windows", "aarch64"), None);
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
        assert_eq!(status.installed_models, vec!["tiny", "small"]);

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
