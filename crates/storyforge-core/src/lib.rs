//! Core storyboard, transcription, validation, and strictly-LGPL rendering library for
//! Leonardo StoryForge.
//!
//! Shared identically by the headless `storyforge` CLI and the Tauri 2 Studio desktop app.
//! All media primitives (`ToolPaths`, `probe`, `whisper`, `whisper_setup`, `audio_mix`,
//! `encoder`, `render`) are delegated to `leonardo-core` and strictly limited to LGPL FFmpeg
//! encoders (`h264_nvenc`, `h264_mf`, `h264_videotoolbox`, `libopenh264`, `mpeg4`).

pub mod analyze;
pub mod error;
pub mod init;
pub mod render;
pub mod schema;
pub mod setup;
pub mod shorts;
pub mod subtitles;
pub mod tools;
pub mod validate;

pub use analyze::{analyze_voiceover, detect_chapter_pauses};
pub use error::{Result, StoryforgeError};
pub use init::{init_episode, InitEpisodeResult};
pub use render::{render_main_video, RenderMainOptions, SegmentManifest};
pub use schema::{
    load_storyboard, load_transcript_analysis, resolve_storyboard_path, sanitize_filename_part,
    save_storyboard, save_transcript_analysis, slugify, storyboard_base_dir, ChapterPause,
    DuckingConfig, JobProgressUpdate, KenBurnsZoom, MusicConfig, RenderSummary, Resolution,
    Segment, ShortOutput, ShortSpec, ShortsRenderSummary, Storyboard, SubtitleConfig,
    SubtitleStyle, TranscriptAnalysis, ValidationIssue, ValidationReport, VoiceoverConfig,
    STORYBOARD_SCHEMA_VERSION,
};
pub use setup::{
    collect_setup_status, download_file_with_curl, download_whisper_binary_to_dir,
    download_whisper_model_to_dir, whisper_release_asset_name, SetupReport, SetupStatus,
    WHISPER_RELEASE_BASE_URL,
};
pub use shorts::{render_shorts, RenderShortsOptions};
pub use subtitles::{
    format_ass_timestamp, generate_ass_subtitles, hex_to_ass_color, write_ass_subtitles,
};
pub use tools::{
    default_storyforge_bin_dir, default_storyforge_models_dir, default_whisper_bin_dirs,
    default_whisper_model_dirs, discover_tools, discover_tools_with_env, parse_whisper_model_size,
    resolve_whisper_model, resolve_whisper_model_with_env, whisper_model_size_label,
    LEONARDO_WHISPER_CLI_ENV, LEONARDO_WHISPER_MODEL_ENV, STORYFORGE_WHISPER_CLI_ENV,
    STORYFORGE_WHISPER_MODEL_ENV,
};
pub use validate::{
    validate_storyboard, validate_storyboard_loaded, validate_storyboard_with_known_voiceover,
    DURATION_TOLERANCE_SEC,
};
