//! Episode directory scaffolding (`storyforge init`).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Result, StoryforgeError};
use crate::schema::{
    save_storyboard, DuckingConfig, KenBurnsZoom, MusicConfig, Resolution, Segment, ShortSpec,
    Storyboard, SubtitleConfig, SubtitleStyle, VoiceoverConfig, STORYBOARD_SCHEMA_VERSION,
};

/// Summary returned after initializing a new StoryForge episode directory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InitEpisodeResult {
    /// Root directory of the initialized episode.
    pub episode_dir: PathBuf,
    /// Path to the generated `storyboard.json`.
    pub storyboard_path: PathBuf,
    /// Starter [`Storyboard`] written to disk.
    pub storyboard: Storyboard,
}

/// Initializes a new StoryForge episode directory with `assets/`, `build/`, `output/`,
/// and an atomically written starter `storyboard.json`.
pub fn init_episode(dir: &Path, title: Option<&str>) -> Result<InitEpisodeResult> {
    if dir.as_os_str().is_empty() {
        return Err(StoryforgeError::InvalidInput(
            "Episode directory path must not be empty".to_string(),
        ));
    }

    fs::create_dir_all(dir).map_err(|err| StoryforgeError::io(dir, err))?;
    for sub in ["assets", "build", "output"] {
        let sub_path = dir.join(sub);
        fs::create_dir_all(&sub_path).map_err(|err| StoryforgeError::io(&sub_path, err))?;
    }

    let resolved_title = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            dir.file_name()
                .and_then(|name| name.to_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "Untitled Episode".to_string());

    let storyboard = Storyboard {
        schema_version: STORYBOARD_SCHEMA_VERSION,
        title: resolved_title,
        fps: 30,
        resolution: Resolution {
            width: 1920,
            height: 1080,
        },
        auto_fit_last: false,
        voiceover: VoiceoverConfig {
            path: "assets/voiceover.mp3".to_string(),
            gain_db: 0.0,
            transcript_path: Some("transcript.json".to_string()),
        },
        music: MusicConfig {
            path: "assets/background.mp3".to_string(),
            enabled: false,
            gain_db: -14.0,
            fade_in_sec: 1.5,
            fade_out_sec: 2.5,
            crossfade_sec: 2.0,
            ducking: DuckingConfig::default(),
        },
        subtitles: SubtitleConfig {
            style: SubtitleStyle::Karaoke,
            ..SubtitleConfig::default()
        },
        segments: vec![
            Segment::Clip {
                id: "seg-001".to_string(),
                path: "assets/intro_clip.mp4".to_string(),
                in_sec: 0.0,
                out_sec: Some(5.0),
                duration_sec: Some(10.0),
                speed: 0.5,
                loop_clip: false,
                mute: true,
                audio_gain_db: -12.0,
                label: "Intro Clip".to_string(),
            },
            Segment::Image {
                id: "seg-002".to_string(),
                path: "assets/key_still.png".to_string(),
                duration_sec: 8.0,
                zoom: KenBurnsZoom::In,
                label: "Key Still".to_string(),
            },
        ],
        shorts: vec![ShortSpec {
            name: "short-01-hook".to_string(),
            start_sec: 0.0,
            end_sec: 15.0,
            subtitle_style: None,
        }],
    };

    let storyboard_path = dir.join("storyboard.json");
    save_storyboard(&storyboard_path, &storyboard)?;

    Ok(InitEpisodeResult {
        episode_dir: dir.to_path_buf(),
        storyboard_path,
        storyboard,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::load_storyboard;
    use std::sync::atomic::{AtomicU64, Ordering};

    static INIT_SEQ: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn init_episode_creates_folder_structure_and_valid_storyboard() {
        let seq = INIT_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "storyforge_init_test_{}_{}",
            std::process::id(),
            seq
        ));

        let res = init_episode(&dir, Some("Rom 476 n. Chr.")).expect("init episode");
        assert!(dir.join("assets").is_dir());
        assert!(dir.join("build").is_dir());
        assert!(dir.join("output").is_dir());
        assert!(res.storyboard_path.is_file());

        let loaded = load_storyboard(&res.storyboard_path).expect("reload storyboard");
        assert_eq!(loaded.title, "Rom 476 n. Chr.");
        assert_eq!(loaded.schema_version, 1);
        assert_eq!(loaded.segments.len(), 2);
        assert_eq!(loaded.shorts.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }
}
